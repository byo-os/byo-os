//! One connection with each device that we know. Both sides try to make it, which opens the firewalls of both. If that gives
//! two, the one that the lower key has made stays.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use byo_link::TransportId;
use bytes::Bytes;
use iroh::endpoint::{ConnectError, ConnectingError, Connection, ConnectionError};
use iroh::{EndpointAddr, EndpointId, RelayUrl};
use tokio::sync::{Notify, mpsc, watch};
use tokio::task::AbortHandle;
use tokio::time::timeout;

use super::{Event, Inner, KNOWN, Places, code, incoming, lock, real};

const DIAL: Duration = Duration::from_secs(20);
/// Two connections that were made within this time are from both sides at once. Otherwise the older one is dead, and we
/// just haven't noticed yet.
const AT_ONCE: Duration = Duration::from_secs(10);

/// How long to wait before each attempt, in seconds. Something that has changed ends the wait.
const PAUSES: [u64; 8] = [0, 1, 2, 5, 15, 60, 300, 900];
/// From where on it isn't likely that the device comes back soon
const ASLEEP: usize = 5;
const STRANGER: usize = 7;
/// How long the other side may take to hear that we know each other now. It refuses us until then.
const YOUNG: Duration = Duration::from_secs(60);
const SOON: usize = 2;

/// A connection where both have shown who they are
pub(super) struct Link {
    pub connection: Connection,
    /// Only this connection has it.
    pub binding: [u8; 32],
    pub number: u64,
    /// Whether we have made it
    is_ours: bool,
    since: Instant,
    /// Where datagrams go, by the ID of the stream that they belong to
    pub flows: Mutex<HashMap<u64, mpsc::Sender<Bytes>>>,
    /// How many streams there are in it, see [`Busy`]
    streams: watch::Sender<usize>,
}

/// A connection that another one has replaced isn't closed for as long as one of its streams has this.
pub(super) struct Busy(Arc<Link>);

impl Busy {
    pub fn new(link: &Arc<Link>) -> Self {
        link.streams.send_modify(|n| *n += 1);
        Self(link.clone())
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.streams.send_modify(|n| *n -= 1);
    }
}

pub(crate) struct Slot {
    key: TransportId,
    since: Instant,
    places: Mutex<Places>,
    /// Where it is in the local network, as it says itself
    near: Mutex<Vec<SocketAddr>>,
    link: watch::Sender<Option<Arc<Link>>>,
    /// Those that another one has replaced, but that still have streams
    replaced: Mutex<Vec<Arc<Link>>>,
    kick: Notify,
    /// It is there now, so an attempt somewhere else isn't worth waiting for.
    appeared: Notify,
    is_asleep: AtomicBool,
    /// Nobody wants to be connected with it any more. It only changes while `link` can't, and never back.
    is_gone: AtomicBool,
    task: Mutex<Option<AbortHandle>>,
}

impl Slot {
    /// How many attempts it counts as that someone has ended a connection like this
    fn tries_after(&self, why: &ConnectionError) -> usize {
        match tries_after(why) {
            STRANGER if self.since.elapsed() < YOUNG => SOON,
            tries => tries,
        }
    }

    /// Everywhere that it may be
    fn places(&self) -> Places {
        let mut places = lock(&self.places).clone();
        let near = lock(&self.near).clone();
        places.addresses.retain(|a| !near.contains(a));
        places.addresses.splice(0..0, near);
        places
    }

    pub fn is_asleep(&self) -> bool {
        self.is_asleep.load(Ordering::Relaxed)
    }

    /// Wait for a connection, but not longer than this. It isn't the one with the number `replaced`.
    pub async fn wait(&self, longest: Duration, replaced: Option<u64>) -> Option<Arc<Link>> {
        let mut links = self.link.subscribe();
        if links.borrow().is_none() {
            self.kick.notify_one();
        }
        let is_there =
            |link: &Option<Arc<Link>>| link.as_ref().is_some_and(|l| Some(l.number) != replaced);
        let there = timeout(longest, links.wait_for(is_there)).await;
        there.ok()?.ok()?.clone()
    }

    pub fn link(&self) -> Option<Arc<Link>> {
        self.link.borrow().clone()
    }

    fn close_replaced(&self, code: u32) {
        for link in lock(&self.replaced).drain(..) {
            link.connection.close(code.into(), b"");
        }
    }

    /// Close a connection once all streams in it have ended.
    fn close_later(self: &Arc<Self>, link: Arc<Link>) {
        lock(&self.replaced).push(link.clone());
        if self.is_gone.load(Ordering::Relaxed) {
            return self.close_replaced(code::STRANGER);
        }
        let slot = self.clone();
        tokio::spawn(async move {
            let mut streams = link.streams.subscribe();
            tokio::select! {
                _ = streams.wait_for(|n| *n == 0) => {}
                _ = link.connection.closed() => {}
            }
            link.connection.close(code::REPLACED.into(), b"");
            lock(&slot.replaced).retain(|l| l.number != link.number);
        });
    }
}

pub(super) fn address(key: &TransportId, places: &Places) -> Option<EndpointAddr> {
    let id = EndpointId::from_bytes(&key.0).ok()?;
    let mut address = EndpointAddr::new(id);
    let relay = places.relay.as_deref().map(|r| real(r).parse::<RelayUrl>());
    if let Some(Ok(relay)) = relay {
        address = address.with_relay_url(relay);
    }
    for ip in &places.addresses {
        address = address.with_ip_addr(*ip);
    }
    Some(address)
}

pub(super) fn find(inner: &Inner, key: &TransportId) -> Option<Arc<Slot>> {
    lock(&inner.slots).get(key).cloned()
}

/// A device that we know is in the local network now.
pub(super) fn appeared(inner: &Inner, key: &TransportId, addresses: Vec<SocketAddr>) {
    let Some(slot) = find(inner, key) else {
        return;
    };
    *lock(&slot.near) = addresses;
    if slot.link().is_none() {
        slot.appeared.notify_one();
    }
}

/// Has to be called within the runtime.
pub(super) fn set(
    inner: &Arc<Inner>,
    devices: BTreeMap<TransportId, Places>,
    quiet: &BTreeSet<TransportId>,
) {
    let mut slots = lock(&inner.slots);
    slots.retain(|key, slot| {
        let stays = devices.contains_key(key);
        if !stays {
            if let Some(task) = lock(&slot.task).take() {
                task.abort();
            }
            let mut old = None;
            slot.link.send_if_modified(|now| {
                // A connection that is ready only now may still have this slot, see `settle`.
                slot.is_gone.store(true, Ordering::Relaxed);
                old = now.take();
                if old.is_some() {
                    inner.tell(Event::Down {
                        peer: *key,
                        is_asleep: false,
                    });
                }
                old.is_some()
            });
            if let Some(link) = old {
                tracing::debug!(peer = %key, "not known any more");
                link.connection.close(code::STRANGER.into(), b"");
            }
            slot.close_replaced(code::STRANGER);
        }
        stays
    });
    for (key, places) in devices {
        if let Some(slot) = slots.get(&key) {
            if quiet.contains(&key) {
                lock(&slot.near).clear();
            }
            let is_new = {
                let mut old = lock(&slot.places);
                let is_new = places.addresses.iter().any(|a| !old.addresses.contains(a))
                    || places.relay != old.relay;
                *old = places;
                is_new
            };
            if is_new {
                slot.kick.notify_one();
            }
            continue;
        }
        let slot = Arc::new(Slot {
            key,
            since: Instant::now(),
            places: Mutex::new(places),
            near: Mutex::default(),
            link: watch::Sender::new(None),
            replaced: Mutex::default(),
            kick: Notify::new(),
            appeared: Notify::new(),
            is_asleep: AtomicBool::new(false),
            is_gone: AtomicBool::new(false),
            task: Mutex::new(None),
        });
        let task = tokio::spawn(keep(inner.clone(), slot.clone()));
        *lock(&slot.task) = Some(task.abort_handle());
        slots.insert(key, slot);
    }
}

pub(super) fn kick_all(inner: &Inner) {
    for slot in lock(&inner.slots).values() {
        slot.kick.notify_one();
    }
}

pub(super) fn close_all(inner: &Inner, code: u32) {
    let slots: Vec<_> = lock(&inner.slots).values().cloned().collect();
    for slot in slots {
        slot.close_replaced(code);
        if let Some(link) = slot.link() {
            link.connection.close(code.into(), b"");
        }
    }
}

pub(super) fn is_anyone_there(inner: &Inner) -> bool {
    lock(&inner.slots).values().any(|s| s.link().is_some())
}

/// Whether there is somewhere to try at all
pub(super) fn is_anyone_known(inner: &Inner) -> bool {
    lock(&inner.slots)
        .values()
        .any(|s| !lock(&s.places).is_empty())
}

/// A bit longer or shorter, so that two devices don't always try at the same time
fn pause(tries: usize) -> Duration {
    let seconds = PAUSES[tries.min(PAUSES.len() - 1)];
    let mut byte = [128u8];
    let _ = getrandom::fill(&mut byte);
    Duration::from_millis(seconds * (800 + u64::from(byte[0]) * 400 / 255))
}

/// How many attempts it counts as that a connection has ended like this
fn tries_after(why: &ConnectionError) -> usize {
    let ConnectionError::ApplicationClosed(close) = why else {
        return 0;
    };
    let is = |code: u32| close.error_code == code.into();
    match () {
        () if is(code::SLEEP) => ASLEEP,
        () if is(code::STRANGER) => STRANGER,
        // The other one is about to be ready.
        () if is(code::REPLACED) => SOON,
        () if is(code::BUSY) => 4,
        () => 0,
    }
}

/// Right after the handshake, the other side can refuse us before we are done.
pub(super) fn refusal(error: &ConnectError) -> Option<&ConnectionError> {
    match error {
        ConnectError::Connection { source, .. } => Some(source),
        ConnectError::Connecting {
            source: ConnectingError::ConnectionError { source, .. },
            ..
        } => Some(source),
        _ => None,
    }
}

/// Have a connection with a device for as long as we know it.
async fn keep(inner: Arc<Inner>, slot: Arc<Slot>) {
    let mut endpoints = inner.endpoint.subscribe();
    let mut links = slot.link.subscribe();
    let mut tries = 0;
    loop {
        let link = links.borrow_and_update().clone();
        if let Some(link) = link {
            tokio::select! {
                _ = links.changed() => {}
                why = link.connection.closed() => {
                    tracing::debug!(peer = %slot.key, %why, "ended");
                    tries = slot.tries_after(&why);
                    lost(&inner, &slot, &link, &why);
                }
            }
            continue;
        }
        let endpoint = endpoints.borrow_and_update().clone();
        let places = slot.places();
        let (Some(endpoint), false) = (endpoint, places.is_empty()) else {
            tokio::select! {
                _ = links.changed() => {}
                _ = endpoints.changed() => tries = 0,
                () = slot.kick.notified() => tries = 0,
                () = slot.appeared.notified() => tries = 0,
            }
            continue;
        };
        tokio::select! {
            _ = links.changed() => continue,
            _ = endpoints.changed() => {
                tries = 0;
                continue;
            }
            () = slot.kick.notified() => tries = 0,
            () = slot.appeared.notified() => tries = 0,
            () = tokio::time::sleep(pause(tries)) => {}
        }
        // They may have changed while we waited.
        let places = slot.places();
        if places.is_empty() {
            continue;
        }
        let Some(address) = address(&slot.key, &places) else {
            return tracing::warn!("a device has a key that can't be used");
        };
        tries += 1;
        tracing::debug!(peer = %slot.key, tries, ?places, "dialing");
        let dialed = tokio::select! {
            dialed = timeout(DIAL, endpoint.connect(address, KNOWN)) => dialed,
            () = slot.appeared.notified() => {
                tries = 0;
                continue;
            }
        };
        let connection = match dialed {
            Ok(Ok(connection)) => connection,
            Ok(Err(e)) => {
                tracing::debug!(peer = %slot.key, "can't be reached: {e}");
                tries = after_refusal(&slot, tries, refusal(&e));
                continue;
            }
            Err(_) => {
                tracing::debug!(peer = %slot.key, "doesn't answer");
                continue;
            }
        };
        match incoming::prove(&inner, &connection, true, false).await {
            // If the other side was faster, that decides which one stays.
            Some(_) => {
                let own = TransportId(*endpoint.id().as_bytes());
                settle(&inner, &slot, connection, own, true);
            }
            None => {
                let why = connection.close_reason();
                tracing::debug!(peer = %slot.key, ?why, "refused");
                tries = after_refusal(&slot, tries, why.as_ref());
                connection.close(code::STRANGER.into(), b"");
            }
        }
    }
}

/// How many attempts there were, if someone has ended the last one. One that has just got to know us is tried again soon,
/// however often that was.
fn after_refusal(slot: &Slot, tries: usize, why: Option<&ConnectionError>) -> usize {
    let Some(ConnectionError::ApplicationClosed(_)) = why else {
        return tries;
    };
    let after = why.map_or(0, |w| slot.tries_after(w));
    match after {
        SOON => tries.min(SOON),
        _ => tries.max(after),
    }
}

fn lost(inner: &Inner, slot: &Slot, link: &Link, why: &ConnectionError) {
    slot.link.send_if_modified(|now| {
        if now.as_ref().is_none_or(|n| n.number != link.number) {
            return false;
        }
        *now = None;
        let is_asleep = tries_after(why) == ASLEEP;
        slot.is_asleep.store(is_asleep, Ordering::Relaxed);
        // While nobody can change it, so that these events are in the order in which it happened.
        inner.tell(Event::Down {
            peer: slot.key,
            is_asleep,
        });
        true
    });
}

/// Whether another connection has taken the place of this one, or is about to
pub(super) fn is_replaced(inner: &Inner, peer: &TransportId, link: &Link) -> bool {
    let now = find(inner, peer).and_then(|s| s.link());
    let Some(why) = link.connection.close_reason() else {
        return false;
    };
    let is_by_other = matches!(&why, ConnectionError::ApplicationClosed(c) if c.error_code == code::REPLACED.into());
    is_by_other || now.is_some_and(|n| n.number != link.number)
}

/// Use a connection, unless there is a better one. Both have to have shown who they are.
pub(super) fn settle(
    inner: &Arc<Inner>,
    slot: &Arc<Slot>,
    connection: Connection,
    own: TransportId,
    is_ours: bool,
) {
    let Some(binding) = incoming::binding(&connection) else {
        return connection.close(code::BYE.into(), b"");
    };
    let link = Arc::new(Link {
        connection,
        binding,
        number: inner.number(),
        is_ours,
        since: Instant::now(),
        flows: Mutex::default(),
        streams: watch::Sender::new(0),
    });
    let mut worse = None;
    let mut is_late = false;
    slot.link.send_if_modified(|now| {
        // Nobody would ever hear that it has ended.
        if slot.is_gone.load(Ordering::Relaxed) {
            is_late = true;
            return false;
        }
        if let Some(there) = now.as_ref()
            && !is_better(&link, there, own < slot.key)
        {
            worse = Some(link.clone());
            return false;
        }
        worse = now.replace(link.clone());
        slot.is_asleep.store(false, Ordering::Relaxed);
        // See `lost`.
        inner.tell(Event::Up {
            peer: slot.key,
            binding,
        });
        true
    });
    if is_late {
        return link.connection.close(code::STRANGER.into(), b"");
    }
    let is_used = worse.as_ref().is_none_or(|w| w.number != link.number);
    match worse {
        // Both were made at once, and someone may have used this one already.
        Some(worse) if is_used && !is_over(&worse) => slot.close_later(worse),
        Some(worse) => worse.connection.close(code::REPLACED.into(), b""),
        None => {}
    }
    tracing::debug!(peer = %slot.key, is_ours, is_used, "connected");
    if is_used {
        incoming::serve(inner, slot.key, link);
    }
}

fn is_over(old: &Link) -> bool {
    old.connection.close_reason().is_some() || old.since.elapsed() > AT_ONCE
}

fn is_better(new: &Link, old: &Link, we_are_lower: bool) -> bool {
    is_over(old) || new.is_ours == old.is_ours || new.is_ours == we_are_lower
}

/// Only those that can be reached from elsewhere: nobody should have us connect to this computer.
pub(super) fn is_usable(address: &SocketAddr) -> bool {
    let ip = address.ip().to_canonical();
    address.port() != 0 && !ip.is_unspecified() && !ip.is_multicast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_get_longer() {
        assert_eq!(pause(0), Duration::ZERO);
        for tries in 1..20 {
            let seconds = PAUSES[tries.min(PAUSES.len() - 1)] as f64;
            let now = pause(tries).as_secs_f64();
            assert!(
                now >= seconds * 0.79 && now <= seconds * 1.21,
                "{tries}: {now}"
            );
        }
    }

    #[test]
    fn addresses() {
        assert!(is_usable(&"192.168.1.2:4".parse().unwrap()));
        assert!(!is_usable(&"0.0.0.0:4".parse().unwrap()));
        assert!(!is_usable(&"224.0.0.1:4".parse().unwrap()));
        assert!(!is_usable(&"10.0.0.1:0".parse().unwrap()));
    }
}

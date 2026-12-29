//! Finding those that we know in the local network, while nobody else there learns who we are. Each says a tag that only somebody who knows
//! its key already can compute, and that changes every 15 minutes. It only says where to call: who it is shows in the handshake.

use std::collections::{BTreeMap, BTreeSet};
use std::mem;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use byo_link::nearby::{self, LASTS};
use byo_link::{DeviceId, TransportId};
use iroh::Endpoint;
use swarm_discovery::{Discoverer, DropGuard, IpClass, Peer, SpawnError};
use tokio::sync::mpsc;
use tokio::time::MissedTickBehavior;

use super::{Inner, lock, pump, slots};
use crate::clock;

const SERVICE: &str = "byo-devices-known";
/// How often to look whether something has changed here
const TICK: Duration = Duration::from_secs(2);
/// How often someone in the network asks who is there, and how many answer each second at most
const CADENCE: Duration = if cfg!(test) {
    Duration::from_millis(500)
} else {
    Duration::from_secs(5)
};
const RATE: f32 = if cfg!(test) { 4.0 } else { 1.0 };
/// After it couldn't begin
const AGAIN: Duration = Duration::from_secs(30);
const WAITING: usize = 64;
const MOST_ADDRESSES: usize = 16;
/// Anybody in the network can repeat the tag of someone with other addresses, so they aren't all called at once.
const SOON: Duration = Duration::from_secs(5);
/// If it is there all the time, but there is no connection
const LATER: Duration = Duration::from_secs(300);

fn tag(device: &TransportId, now: u64) -> String {
    // The key is only a secret to those that have never been connected with it, which is all that this needs.
    let tag = nearby::tag(&device.0, &DeviceId(device.0), now);
    tag.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The tags of those that we know. Clocks can be a bit wrong.
#[derive(Default)]
struct Tags {
    turn: u64,
    devices: BTreeSet<TransportId>,
    /// With the turn that it is for
    all: BTreeMap<String, (TransportId, u64)>,
}

impl Tags {
    fn follow(&mut self, devices: &BTreeSet<TransportId>, now: u64) {
        let turn = now / LASTS;
        if turn == self.turn && *devices == self.devices {
            return;
        }
        self.turn = turn;
        self.devices.clone_from(devices);
        self.all.clear();
        for turn in turn.saturating_sub(1)..=turn.saturating_add(1) {
            let time = turn.saturating_mul(LASTS);
            self.all.extend(
                devices
                    .iter()
                    .map(|device| (tag(device, time), (*device, turn))),
            );
        }
    }

    fn find(&self, name: &str) -> Option<(TransportId, u64)> {
        // Names in DNS can be in capitals.
        self.all.get(&name.to_ascii_lowercase()).copied()
    }
}

/// Someone that we know. Without addresses, it isn't there any more.
#[derive(Debug, PartialEq)]
struct Sighting {
    device: TransportId,
    turn: u64,
    addresses: Vec<SocketAddr>,
}

struct There {
    turn: u64,
    addresses: Vec<SocketAddr>,
    called: Instant,
}

/// Who is there now
#[derive(Default)]
struct Sightings(BTreeMap<TransportId, There>);

impl Sightings {
    /// Where to call it, if it is time for that
    fn see(&mut self, sighting: Sighting, now: Instant) -> Option<Vec<SocketAddr>> {
        let Sighting {
            device,
            turn,
            mut addresses,
        } = sighting;
        let Some(there) = self.0.get_mut(&device) else {
            // It has just come.
            let there = There {
                turn,
                addresses: addresses.clone(),
                called: now,
            };
            self.0.insert(device, there);
            return Some(addresses);
        };
        there.turn = there.turn.max(turn);
        let is_new = addresses.iter().any(|a| !there.addresses.contains(a));
        let pause = if is_new { SOON } else { LATER };
        if now.saturating_duration_since(there.called) < pause {
            return None;
        }
        // The older ones may be the right ones.
        for old in mem::take(&mut there.addresses) {
            if !addresses.contains(&old) {
                addresses.push(old);
            }
        }
        addresses.truncate(MOST_ADDRESSES);
        there.addresses.clone_from(&addresses);
        there.called = now;
        Some(addresses)
    }

    /// An old tag also ends if there is a new one.
    fn lose(&mut self, device: &TransportId, turn: u64) {
        if self.0.get(device).is_some_and(|there| there.turn <= turn) {
            self.0.remove(device);
        }
    }
}

/// Only what is in the local network. This computer itself is only one of those in tests, where there is nothing else.
fn fits(address: &SocketAddr, is_alone: bool) -> bool {
    slots::is_usable(address)
        && pump::is_local(address)
        && address.ip().to_canonical().is_loopback() == is_alone
}

/// What a discoverer has found, if it is one of those that we know
fn sighting(
    tags: &Tags,
    name: &str,
    addresses: &[(IpAddr, u16)],
    is_alone: bool,
) -> Option<Sighting> {
    let (device, turn) = tags.find(name)?;
    let all = addresses
        .iter()
        .map(|(ip, port)| SocketAddr::new(*ip, *port));
    let fine: Vec<SocketAddr> = all
        .filter(|a| fits(a, is_alone))
        .take(MOST_ADDRESSES)
        .collect();
    // With only bad ones, it isn't gone.
    (addresses.is_empty() || !fine.is_empty()).then_some(Sighting {
        device,
        turn,
        addresses: fine,
    })
}

/// What we say in the network
#[derive(PartialEq)]
struct Said {
    tag: String,
    addresses: Vec<SocketAddr>,
}

fn say(
    said: &Said,
    tags: Arc<Mutex<Tags>>,
    found: mpsc::Sender<Sighting>,
    is_alone: bool,
) -> Result<DropGuard, SpawnError> {
    let heard = move |name: &str, peer: &Peer| {
        let sighting = sighting(&lock(&tags), name, peer.addrs(), is_alone);
        if let Some(sighting) = sighting {
            // If it is too much, there is another one soon.
            let _ = found.try_send(sighting);
        }
    };
    let mut interfaces: Vec<_> = said
        .addresses
        .iter()
        .filter_map(|a| match a.ip() {
            IpAddr::V4(ip) => Some(ip),
            IpAddr::V6(_) => None,
        })
        .collect();
    interfaces.dedup();
    let mut discoverer = Discoverer::new(SERVICE.into(), said.tag.clone())
        .with_cadence(CADENCE)
        .with_response_rate(RATE)
        .with_ip_class(IpClass::Auto)
        .with_multicast_interfaces_v4(interfaces)
        .with_callback(heard);
    for address in &said.addresses {
        discoverer = discoverer.with_addrs(address.port(), [address.ip()]);
    }
    discoverer.spawn(&tokio::runtime::Handle::current())
}

/// Say where we are for as long as there is somebody that we know, and call those that appear.
pub(super) async fn look(inner: Arc<Inner>, endpoint: Endpoint, is_alone: bool) {
    let own = TransportId(*endpoint.id().as_bytes());
    let tags = Arc::<Mutex<Tags>>::default();
    let mut sightings = Sightings::default();
    let (sender, mut found) = mpsc::channel(WAITING);
    let mut wanted = inner.wanted.subscribe();
    let mut running: Option<(Said, DropGuard)> = None;
    let mut failed: Option<(Said, Instant)> = None;
    let mut look = tokio::time::interval(TICK);
    look.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        let devices = wanted.borrow_and_update().clone();
        let now = clock::wall() / 1000;
        lock(&tags).follow(&devices, now);
        sightings.0.retain(|device, _| devices.contains(device));
        let new = (!devices.is_empty()).then(|| {
            let address = endpoint.addr();
            let here: BTreeSet<SocketAddr> = address
                .ip_addrs()
                .filter(|a| fits(a, is_alone))
                .copied()
                .collect();
            Said {
                tag: tag(&own, now),
                addresses: here.into_iter().take(MOST_ADDRESSES).collect(),
            }
        });
        let is_same = running.as_ref().map(|(said, _)| said) == new.as_ref();
        let has_failed = failed
            .as_ref()
            .is_some_and(|(said, at)| Some(said) == new.as_ref() && at.elapsed() < AGAIN);
        if !is_same && !has_failed {
            // The old one ends first. The new one hears of everyone again.
            running = None;
            sightings = Sightings::default();
            if let Some(said) = new {
                match say(&said, tags.clone(), sender.clone(), is_alone) {
                    Ok(guard) => running = Some((said, guard)),
                    Err(e) => {
                        tracing::info!("known devices in the local network can't be found: {e}");
                        failed = Some((said, Instant::now()));
                    }
                }
            }
        }
        tokio::select! {
            _ = look.tick() => {}
            result = wanted.changed() => if result.is_err() {
                return;
            },
            Some(sighting) = found.recv() => {
                let device = sighting.device;
                if sighting.addresses.is_empty() {
                    sightings.lose(&device, sighting.turn);
                } else if let Some(addresses) = sightings.see(sighting, Instant::now()) {
                    tracing::debug!(peer = %device, ?addresses, "is in the local network");
                    slots::appeared(&inner, &device, addresses);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    fn id(byte: u8) -> TransportId {
        TransportId([byte; 32])
    }

    fn address(text: &str) -> SocketAddr {
        text.parse().unwrap()
    }

    fn tags_of(devices: &[u8], now: u64) -> Tags {
        let mut tags = Tags::default();
        tags.follow(&devices.iter().map(|d| id(*d)).collect(), now);
        tags
    }

    #[test]
    fn only_those_who_know_us() {
        let said = tag(&id(1), NOW);
        assert_eq!(said.len(), 16);
        // Nothing in it is from the key itself, and it doesn't stay.
        assert!(!said.starts_with("0101"));
        assert_ne!(said, tag(&id(1), NOW + LASTS));
        let turn = NOW / LASTS;
        assert_eq!(tags_of(&[1, 2], NOW).find(&said), Some((id(1), turn)));
        assert_eq!(
            tags_of(&[1, 2], NOW).find(&said.to_uppercase()),
            Some((id(1), turn))
        );
        assert_eq!(tags_of(&[2, 3], NOW).find(&said), None);
        for name in ["", "x", "ü", &said[1..]] {
            assert_eq!(tags_of(&[1], NOW).find(name), None);
        }
    }

    #[test]
    fn clocks_that_are_wrong() {
        let said = tag(&id(1), NOW);
        for now in [NOW - LASTS, NOW, NOW + LASTS] {
            assert!(tags_of(&[1], now).find(&said).is_some());
        }
        for now in [0, NOW - 2 * LASTS, NOW + 2 * LASTS, u64::MAX] {
            assert!(tags_of(&[1], now).find(&said).is_none());
        }
        // They are made anew if the time or the devices change.
        let mut tags = tags_of(&[1], NOW);
        tags.follow(&[id(1)].into(), NOW + 2 * LASTS);
        assert!(tags.find(&said).is_none());
        tags.follow(&[id(2)].into(), NOW);
        assert!(tags.find(&said).is_none());
        tags.follow(&[id(1)].into(), NOW);
        assert!(tags.find(&said).is_some());
    }

    #[test]
    fn only_addresses_in_the_network() {
        let (tags, said) = (tags_of(&[1], NOW), tag(&id(1), NOW));
        let ip = |text: &str| text.parse::<IpAddr>().unwrap();
        let mixed = [
            (ip("192.168.1.2"), 4000),
            (ip("8.8.8.8"), 4000),
            (ip("127.0.0.1"), 4000),
            (ip("10.0.0.1"), 0),
        ];
        let found = sighting(&tags, &said, &mixed, false).unwrap();
        assert_eq!(
            (found.device, found.addresses),
            (id(1), vec![address("192.168.1.2:4000")])
        );
        assert_eq!(sighting(&tags, &said, &mixed[1..], false), None);
        let found = sighting(&tags, &said, &mixed, true).unwrap();
        assert_eq!(found.addresses, [address("127.0.0.1:4000")]);
        // That is how the end is said.
        assert!(
            sighting(&tags, &said, &[], false)
                .unwrap()
                .addresses
                .is_empty()
        );
        let many: Vec<_> = (1..100).map(|port| (ip("10.0.0.1"), port)).collect();
        assert_eq!(
            sighting(&tags, &said, &many, false)
                .unwrap()
                .addresses
                .len(),
            MOST_ADDRESSES
        );
        assert_eq!(sighting(&tags, "other", &many, false), None);
    }

    #[test]
    fn who_comes_is_called_at_once() {
        let mut all = Sightings::default();
        let start = Instant::now();
        let (one, two) = (address("10.0.0.1:1"), address("10.0.0.2:2"));
        let at = |addresses: &[SocketAddr]| Sighting {
            device: id(1),
            turn: 5,
            addresses: addresses.to_vec(),
        };
        assert_eq!(all.see(at(&[one]), start), Some(vec![one]));
        // It says that every few seconds.
        assert_eq!(all.see(at(&[one]), start + SOON), None);
        // A new address is tried soon, but nobody can have us call all the time.
        assert_eq!(all.see(at(&[two]), start + SOON / 2), None);
        assert_eq!(all.see(at(&[two]), start + SOON), Some(vec![two, one]));
        assert_eq!(all.see(at(&[one]), start + SOON * 3), None);
        assert_eq!(
            all.see(at(&[one]), start + SOON + LATER),
            Some(vec![one, two])
        );

        // It was off, and is back. The end of an older tag doesn't mean that.
        let later = start + SOON + LATER;
        all.lose(&id(1), 4);
        assert_eq!(all.see(at(&[one]), later), None);
        all.lose(&id(1), 5);
        assert_eq!(all.see(at(&[one]), later), Some(vec![one]));
        all.lose(&id(2), 5);
    }
}

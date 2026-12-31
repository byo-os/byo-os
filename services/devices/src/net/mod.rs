//! The network. This only knows keys and streams. Who may do what is decided by the thread that gets the [`Event`]s, and
//! each connection and stream waits for that.

mod door;
mod endpoint;
mod incoming;
mod mail;
mod near;
mod outgoing;
mod proxy;
mod pump;
mod slots;
mod tags;

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::Duration;

use byo_link::TransportId;
use byo_link::frame::{Header, Refusal};
use byo_peers::wire::{Hello, Peer};
use iroh::Endpoint;
use tokio::runtime::Runtime;
use tokio::sync::{Semaphore, mpsc, watch};
use zeroize::Zeroizing;

use self::door::Door;
pub use self::door::Expected;
pub use self::mail::api;
use self::slots::Slot;

/// The protocol between devices that know each other, and the one for those that don't yet
pub(crate) const KNOWN: &[u8] = b"byo-devices/1";
pub(crate) const PAIRING: &[u8] = b"byo-pair/1";
/// For someone in the same network who sends something once
pub(crate) const NEAR: &[u8] = b"byo-near/1";

/// Why we close connections
pub(crate) mod code {
    pub const BYE: u32 = 0;
    /// There is another one between the same two devices.
    pub const REPLACED: u32 = 1;
    pub const SLEEP: u32 = 2;
    /// We don't know that device, not any more, or it couldn't show who it is.
    pub const STRANGER: u32 = 3;
    pub const BUSY: u32 = 4;
}

pub enum Event {
    /// Where others can reach us now
    Addresses {
        relay: Option<String>,
        addresses: Vec<SocketAddr>,
    },
    /// The one that we have now, so that others find us there next time
    Port(u16),
    /// How it is with our server
    Relay {
        is_there: bool,
        is_denied: bool,
    },
    /// There is no network that can be used.
    Trouble(String),
    /// A new connection. Until [`Verdict::Proven`], only this stream exists in it, for showing who both are.
    Channel(Channel),
    /// A device has a new connection with us, and has shown who it is. It replaces the one before.
    Up {
        peer: TransportId,
        binding: [u8; 32],
    },
    Down {
        peer: TransportId,
        is_asleep: bool,
    },
    Route {
        peer: TransportId,
        route: Route,
    },
    /// A device in the local network, with what it says about itself
    Near {
        peer: TransportId,
        addresses: Vec<SocketAddr>,
        about: Option<String>,
    },
    Far(TransportId),
    /// A stream from another device waits for an answer.
    Asked(Asked),
    /// One of our own was taken.
    Started(u64),
    /// A frame of a stream that we handle ourselves
    Said {
        stream: u64,
        data: Vec<u8>,
    },
    Ended {
        stream: u64,
        why: Option<Refusal>,
    },
    /// A program at the socket
    Knock(Knock),
    Serving {
        service: String,
        is_there: bool,
    },
    /// Of a server
    Answered {
        tag: u64,
        answer: Result<api::Reply, api::Trouble>,
    },
}

/// Both sides have to sign `binding`, which only this one connection has.
pub struct Channel {
    pub stream: u64,
    /// The key that the handshake was made with
    pub peer: TransportId,
    pub binding: [u8; 32],
    /// Whether we have made the connection
    pub is_ours: bool,
    /// Before that, nobody knows each other.
    pub is_pairing: bool,
    pub held: Held,
}

/// The way to a device
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Route {
    pub way: Way,
    /// There and back, in milliseconds
    pub rtt: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Local,
    Direct,
    Relayed,
}

/// A stream that someone else has opened. It ends if `held` is dropped.
pub struct Asked {
    pub stream: u64,
    /// From the handshake, so nobody can say that they are someone else
    pub peer: TransportId,
    pub header: Header,
    /// The channel that it is in, if it is for pairing
    pub pairing: Option<u64>,
    /// From someone whom we may not know: a guest, or anyone in the same network
    pub is_visit: bool,
    /// Whether they are in the same network
    pub is_local: bool,
    /// The [`Event::Up`] that its connection had, if it is one that stays
    pub binding: Option<[u8; 32]>,
    pub held: Held,
}

pub enum Verdict {
    /// The other side has shown who it is, so the connection can be used. Only for a [`Channel`].
    Proven,
    /// Someone is asked.
    Asking,
    No(Refusal),
    /// Whoever has this service gets it.
    Give {
        service: String,
        peer: Peer,
    },
    /// A program that was started for it
    Pipe(Expected),
    /// We handle it ourselves.
    Talk,
    /// One frame, if we handle it. This is JSON without the length.
    Frame(Vec<u8>),
}

/// Holds a stream open.
pub struct Held(mpsc::UnboundedSender<Verdict>);

impl Held {
    pub fn say(&self, verdict: Verdict) {
        let _ = self.0.send(verdict);
    }

    /// The stream has ended by itself.
    pub fn is_over(&self) -> bool {
        self.0.is_closed()
    }
}

/// Holds a stream of a program, which goes in [`Open`]. If it is dropped, the stream ends, also while it only waits.
pub fn hold() -> (Held, mpsc::UnboundedReceiver<Verdict>) {
    let (sender, verdicts) = mpsc::unbounded_channel();
    (Held(sender), verdicts)
}

/// Which program it is, as the system says. It has the same user as we, or is the administrator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct From {
    pub user: u32,
    pub process: Option<i32>,
}

/// A program that wants something
pub struct Knock {
    pub hello: Hello,
    pub from: From,
    pub answer: mpsc::UnboundedSender<Knocked>,
}

pub enum Knocked {
    Asking,
    No(byo_peers::Error),
    Open(Box<Open>),
    Serve(String),
    /// There is nothing more to say.
    Done,
    /// What came of a task, and the word for what went wrong
    Said {
        text: String,
        error: Option<String>,
    },
}

/// A stream that a program wants to another device
pub struct Open {
    pub to: TransportId,
    /// Where it is, if we don't know the device. It gets a connection for this one stream. Without a relay, it has to be in our network.
    pub near: Option<Places>,
    pub header: Header,
    pub has_datagrams: bool,
    /// How long to wait for the device
    pub wait: Duration,
    /// What the program hears about it
    pub peer: Peer,
    /// From [`hold`]. Without it, only the program and the other side can end the stream.
    pub held: Option<mpsc::UnboundedReceiver<Verdict>>,
}

/// Where a device may be. Hints only: it always has to have the right key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Places {
    pub relay: Option<String>,
    pub addresses: Vec<SocketAddr>,
}

impl Places {
    pub fn is_empty(&self) -> bool {
        self.relay.is_none() && self.addresses.is_empty()
    }
}

/// Which devices are looked for in the local network
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Near {
    #[default]
    Off,
    /// Look for others, but don't say that we are there.
    Look,
    /// Others can see us, with this text about us.
    Show(String),
}

#[derive(Clone, PartialEq)]
pub struct Setup {
    pub transport: Zeroizing<[u8; 32]>,
    /// The relay of our server
    pub relay: Option<String>,
    pub near: Near,
    /// Whether those that we know can find us in the local network, see `tags.rs`
    pub is_findable: bool,
    /// The port from last time. If it isn't free, there is another one.
    pub port: Option<u16>,
    /// Only this address, for tests
    pub bind: Option<SocketAddr>,
}

impl Setup {
    fn is_same_but_near(&self, other: &Self) -> bool {
        let (near, port) = (other.near.clone(), other.port);
        Self {
            near,
            port,
            ..self.clone()
        } == *other
    }
}

/// Whom to let in
#[derive(Debug, Default)]
pub(crate) struct Known {
    devices: BTreeSet<TransportId>,
    /// Whether strangers may connect, for pairing
    is_pairing: bool,
    /// Whether strangers in the same network may send something
    is_receiving: bool,
    /// Whether strangers may come from anywhere, to show a guest pass
    has_guests: bool,
}

type Tell = Box<dyn Fn(Event) + Send + Sync>;

pub(crate) struct Inner {
    tell: Tell,
    next: AtomicU64,
    known: Arc<RwLock<Known>>,
    setup: watch::Sender<Option<Setup>>,
    endpoint: watch::Sender<Option<Endpoint>>,
    orders: mpsc::UnboundedSender<endpoint::Order>,
    slots: Mutex<BTreeMap<TransportId, Arc<Slot>>>,
    /// Those of them that we call
    wanted: watch::Sender<BTreeSet<TransportId>>,
    door: Door,
    servers: mail::Servers,
    pairings: Arc<Semaphore>,
    strangers: Arc<Semaphore>,
}

impl Inner {
    fn tell(&self, event: Event) {
        (self.tell)(event);
    }

    fn number(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    fn held(&self) -> (u64, Held, mpsc::UnboundedReceiver<Verdict>) {
        let (sender, verdicts) = mpsc::unbounded_channel();
        (self.number(), Held(sender), verdicts)
    }
}

/// The address of a relay as it is. In tests, it is on this computer and has no certificate, but everywhere else only `https`
/// is taken.
fn real(relay: &str) -> String {
    match cfg!(test) {
        true => relay.replacen("https://127.0.0.1:", "http://127.0.0.1:", 1),
        false => relay.to_owned(),
    }
}

/// The opposite of [`real`]
fn shown(relay: &str) -> String {
    match cfg!(test) {
        true => relay.replacen("http://127.0.0.1:", "https://127.0.0.1:", 1),
        false => relay.to_owned(),
    }
}

/// Nothing here leaves something half done, so a thread that has failed doesn't matter for the others.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// All of it. It ends when this is dropped.
pub struct Net {
    inner: Arc<Inner>,
    runtime: Option<Runtime>,
}

impl Net {
    /// `folder` is where the socket goes, see `folder.rs`.
    pub fn start(folder: &Path, tell: impl Fn(Event) + Send + Sync + 'static) -> io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("network")
            .build()?;
        let (orders, ordered) = mpsc::unbounded_channel();
        let inner = Arc::new(Inner {
            tell: Box::new(tell),
            next: AtomicU64::new(1),
            known: Arc::default(),
            setup: watch::Sender::new(None),
            endpoint: watch::Sender::new(None),
            orders,
            slots: Mutex::default(),
            wanted: watch::Sender::default(),
            door: Door::new(folder),
            servers: mail::Servers::default(),
            pairings: Arc::new(Semaphore::new(incoming::PAIRINGS)),
            strangers: Arc::new(Semaphore::new(near::MOST)),
        });
        {
            let _inside = runtime.enter();
            let listener = door::listen(&inner.door)?;
            tokio::spawn(door::run(inner.clone(), listener));
            tokio::spawn(endpoint::manage(inner.clone(), ordered));
        }
        Ok(Self {
            inner,
            runtime: Some(runtime),
        })
    }

    /// Without one, nobody is connected.
    pub fn set_up(&self, setup: Option<Setup>) {
        let is_same = match (&*self.inner.setup.borrow(), &setup) {
            (Some(old), Some(new)) => old.is_same_but_near(new),
            (old, new) => old.is_none() && new.is_none(),
        };
        if !is_same {
            // Whoever wants one now has to wait for the new one.
            self.inner.endpoint.send_replace(None);
        }
        self.inner.setup.send_if_modified(|now| {
            let is_new = *now != setup;
            *now = setup;
            is_new
        });
    }

    /// Which devices we want to be connected with. Those that are `quiet` can come, but nobody goes looking for them. All others are
    /// thrown out.
    pub fn set_known(
        &self,
        mut devices: BTreeMap<TransportId, Places>,
        quiet: &BTreeSet<TransportId>,
    ) {
        let wanted: BTreeSet<_> = devices
            .keys()
            .filter(|d| !quiet.contains(d))
            .copied()
            .collect();
        for device in quiet {
            devices.insert(*device, Places::default());
        }
        self.inner.wanted.send_if_modified(|now| {
            let is_new = *now != wanted;
            *now = wanted;
            is_new
        });
        self.change_known(|known| known.devices = devices.keys().copied().collect());
        let _inside = self.runtime.as_ref().map(Runtime::enter);
        slots::set(&self.inner, devices, quiet);
    }

    pub fn set_pairing(&self, is_on: bool) {
        self.change_known(|known| known.is_pairing = is_on);
    }

    pub fn set_receiving(&self, is_on: bool) {
        self.change_known(|known| known.is_receiving = is_on);
    }

    pub fn set_guests(&self, is_on: bool) {
        self.change_known(|known| known.has_guests = is_on);
    }

    fn change_known(&self, change: impl FnOnce(&mut Known)) {
        let known = self.inner.known.write();
        change(&mut known.unwrap_or_else(PoisonError::into_inner));
    }

    /// Something has changed, so everyone is tried again at once.
    pub fn network_changed(&self) {
        let _ = self.inner.orders.send(endpoint::Order::Changed);
        slots::kick_all(&self.inner);
    }

    /// Tell all others, and wait for that, but not for long.
    pub fn sleep(&self) {
        let (done, is_done) = std::sync::mpsc::channel();
        if self.inner.orders.send(endpoint::Order::Sleep(done)).is_ok() {
            let _ = is_done.recv_timeout(Duration::from_secs(2));
        }
    }

    pub fn wake(&self) {
        let _ = self.inner.orders.send(endpoint::Order::Wake);
    }

    /// End a connection as if there was a better one.
    #[cfg(test)]
    pub fn replace(&self, peer: &TransportId) {
        let link = slots::find(&self.inner, peer).and_then(|s| s.link());
        let link = link.expect("a connection");
        link.connection.close(code::REPLACED.into(), b"");
    }

    /// Returns what a connection does that is ready only after this was called, and whether it was used.
    #[cfg(test)]
    pub fn late(&self, peer: &TransportId) -> impl FnOnce(&Self) -> bool + use<> {
        let slot = slots::find(&self.inner, peer).expect("a device");
        let connection = slot.link().expect("a connection").connection.clone();
        let peer = *peer;
        move |net| {
            assert!(incoming::binding(&connection).is_some());
            let _inside = net.runtime.as_ref().map(Runtime::enter);
            slots::settle(&net.inner, &slot, connection, peer, false);
            slot.link().is_some()
        }
    }

    /// As if the power was gone: nobody hears anything of it.
    #[cfg(test)]
    pub fn vanish(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }

    pub fn socket(&self) -> &Path {
        self.inner.door.path()
    }

    /// A program will come to the socket with this token, for [`Verdict::Pipe`].
    pub fn expect(&self) -> Option<Expected> {
        self.inner.door.expect()
    }

    /// Open a stream that we handle ourselves to a device that is connected, but only in the connection with this binding, as there
    /// can already be another one.
    pub fn talk(&self, to: TransportId, binding: [u8; 32], header: Header) -> (u64, Held) {
        let (stream, held, verdicts) = self.inner.held();
        let inner = self.inner.clone();
        self.spawn(outgoing::talk(inner, stream, to, binding, header, verdicts));
        (stream, held)
    }

    /// The same for pairing with a device that may not know us. Before the stream begins, there is a [`Channel`].
    pub fn pair(&self, to: TransportId, places: Places, header: Header) -> (u64, Held) {
        let (stream, held, verdicts) = self.inner.held();
        let inner = self.inner.clone();
        self.spawn(outgoing::pair(
            inner, stream, to, places, PAIRING, header, verdicts,
        ));
        (stream, held)
    }

    /// The same for showing a guest pass
    pub fn visit(&self, to: TransportId, places: Places, header: Header) -> (u64, Held) {
        let (stream, held, verdicts) = self.inner.held();
        let inner = self.inner.clone();
        self.spawn(outgoing::pair(
            inner, stream, to, places, NEAR, header, verdicts,
        ));
        (stream, held)
    }

    /// Ask a server something. The answer comes with the `tag`.
    pub fn ask_server(&self, server: api::Address, tag: u64, request: api::Request) {
        self.spawn(mail::ask(self.inner.clone(), server, tag, request));
    }

    fn spawn(&self, task: impl Future<Output = ()> + Send + 'static) {
        if let Some(runtime) = &self.runtime {
            runtime.spawn(task);
        }
    }
}

impl Drop for Net {
    fn drop(&mut self) {
        // Others needn't wait until they notice that we are gone.
        let (done, is_done) = std::sync::mpsc::channel();
        if self.inner.orders.send(endpoint::Order::End(done)).is_ok() {
            let _ = is_done.recv_timeout(Duration::from_secs(1));
        }
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
        let _ = std::fs::remove_file(self.inner.door.path());
    }
}

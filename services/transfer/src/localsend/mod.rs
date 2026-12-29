//! LocalSend, an app for phones and all other systems that sends files in the local network. We say what it does, so
//! devices without BYO/OS can get files, and send some here if that is turned on. See “LocalSend” in `TRANSFER.md`.

use std::collections::BTreeMap;
use std::io::{self, Read};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use byo_drops::http::{self, Answer, Head, Listening, whole};
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use socket2::{Domain, Protocol, Socket, Type};

use crate::door::lock;
use crate::links::own_address;
use receive::{Inbox, answer};
use send::{Outgoing, Peer};
use tls::Identity;
use wire::{About, BASE, GROUP, LONGEST_ABOUT, PORT, VERSION};

pub mod desk;
pub mod receive;
pub mod send;
mod tls;
pub mod wire;

/// How long others are looked for after someone wanted to see them
const LOOK: Duration = Duration::from_secs(120);
/// How long one is shown that says nothing more
const SEEN: Duration = Duration::from_secs(180);
/// When to say that we are there, as some of it can get lost
const CALLS: [Duration; 3] = [
    Duration::ZERO,
    Duration::from_millis(700),
    Duration::from_millis(2500),
];
/// How long to wait before trying again to use the port
const AGAIN: Duration = Duration::from_secs(15);
const MOST_PEERS: usize = 50;
const CONNECTIONS: usize = 16;
/// Answers to those who look for us at once
const ANSWERS: usize = 6;
/// Those that are over and still remembered
const KEPT: usize = 30;

/// Someone nearby who has LocalSend
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Near {
    /// A part of the hash that says who it is
    pub id: String,
    pub name: String,
    /// `mobile`, `desktop` and so on
    pub kind: String,
    pub is_encrypted: bool,
}

struct Net {
    listening: Listening,
    socket: UdpSocket,
    is_over: Arc<AtomicBool>,
}

impl Drop for Net {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct State {
    /// What this computer is called
    name: String,
    is_receiving: bool,
    looks_until: Option<Instant>,
    peers: BTreeMap<String, (Peer, Instant)>,
    outgoing: Vec<Arc<Outgoing>>,
    tried: Option<Instant>,
}

pub struct Local {
    identity: Identity,
    server: Arc<ServerConfig>,
    pub inbox: Inbox,
    state: Mutex<State>,
    net: Mutex<Option<Net>>,
    answering: AtomicUsize,
    tell: Arc<dyn Fn() + Send + Sync>,
}

/// LocalSend is only for the local network, so nobody else is listened to, even if a router lets them in.
fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private() || ip.is_link_local() || ip.is_loopback(),
        IpAddr::V6(_) => false,
    }
}

fn id_of(fingerprint: &str) -> String {
    let hash = blake3::hash(fingerprint.to_ascii_lowercase().as_bytes());
    hash.to_hex()[..16].to_owned()
}

/// Hear what everyone in the network says who has LocalSend, also if the app itself runs here.
fn group() -> io::Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    #[cfg(target_os = "macos")]
    socket.set_reuse_port(true)?;
    socket.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, PORT).into())?;
    let own = own_address().unwrap_or(Ipv4Addr::UNSPECIFIED);
    socket.join_multicast_v4(&GROUP.into(), &own)?;
    socket.set_multicast_if_v4(&own)?;
    let socket = UdpSocket::from(socket);
    socket.set_read_timeout(Some(Duration::from_secs(1)))?;
    Ok(socket)
}

impl Local {
    pub fn new(
        folder: &Path,
        room: Box<dyn Fn(&Path) -> Option<u64> + Send + Sync>,
        tell: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<Arc<Self>> {
        byo_kit::folders::make_private(folder)?;
        let identity = Identity::open(folder)?;
        let changed = tell.clone();
        Ok(Arc::new(Self {
            server: identity.server()?,
            identity,
            inbox: Inbox::new(room, Box::new(move || changed())),
            state: Mutex::default(),
            net: Mutex::default(),
            answering: AtomicUsize::new(0),
            tell,
        }))
    }

    pub fn set_name(&self, name: &str) {
        name.clone_into(&mut lock(&self.state).name);
    }

    pub fn set_receiving(self: &Arc<Self>, is_receiving: bool) {
        let was = std::mem::replace(&mut lock(&self.state).is_receiving, is_receiving);
        if was && !is_receiving {
            self.inbox.stop();
        }
        if was != is_receiving {
            lock(&self.state).tried = None;
            self.tick();
            self.call();
        }
    }

    /// Someone wants to see who is there.
    pub fn look(self: &Arc<Self>) {
        let had = lock(&self.state).looks_until.replace(Instant::now() + LOOK);
        self.tick();
        // Those that look at it all the time don't need more calls.
        if had.is_none_or(|h| {
            h.saturating_duration_since(Instant::now()) < LOOK - Duration::from_secs(5)
        }) {
            self.call();
        }
    }

    /// Open the port, or close it again. This has to be called often.
    pub fn tick(self: &Arc<Self>) {
        self.inbox.tidy();
        let now = Instant::now();
        let mut state = lock(&self.state);
        state.looks_until = state.looks_until.filter(|l| *l > now);
        state.peers.retain(|_, (_, seen)| seen.elapsed() < SEEN);
        let is_wanted = state.is_receiving || state.looks_until.is_some();
        let is_due = state.tried.is_none_or(|t| t.elapsed() > AGAIN);
        let mut net = lock(&self.net);
        if !is_wanted {
            state.tried = None;
            drop(state);
            *net = None;
            return;
        }
        if net.is_some() || !is_due {
            return;
        }
        state.tried = Some(now);
        drop(state);
        match self.open() {
            Ok(new) => *net = Some(new),
            Err(e) => tracing::warn!("LocalSend can't be used: {e}"),
        }
    }

    fn open(self: &Arc<Self>) -> io::Result<Net> {
        let socket = group()?;
        let any = |port| TcpListener::bind((Ipv4Addr::UNSPECIFIED, port));
        // The app itself may run here. Others are told which port it is.
        let listener = any(PORT).or_else(|_| any(0))?;
        let listening = self.listen(listener)?;
        let is_over = Arc::new(AtomicBool::new(false));
        let (local, ends, heard) = (Arc::downgrade(self), is_over.clone(), socket.try_clone()?);
        thread::spawn(move || {
            let mut data = vec![0; LONGEST_ABOUT + 1];
            while !ends.load(Ordering::SeqCst) {
                let (length, from) = match heard.recv_from(&mut data) {
                    Ok(got) => got,
                    Err(e) => {
                        let is_quiet = matches!(
                            e.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                        );
                        if !is_quiet {
                            thread::sleep(Duration::from_secs(1));
                        }
                        continue;
                    }
                };
                let Some(local) = local.upgrade() else {
                    return;
                };
                if let Some(about) = About::read(data.get(..length).unwrap_or_default()) {
                    local.heard(from.ip(), about);
                }
            }
        });
        Ok(Net {
            listening,
            socket,
            is_over,
        })
    }

    fn listen(self: &Arc<Self>, listener: TcpListener) -> io::Result<Listening> {
        let local = Arc::downgrade(self);
        Listening::new(listener, CONNECTIONS, move |stream, from| {
            if let Some(local) = local.upgrade().filter(|_| is_local(from.ip()))
                && let Err(e) = local.serve(stream, from.ip())
            {
                tracing::debug!("LocalSend with {from}: {e}");
            }
        })
    }

    // -- What others say -------------------------------------------------------------------------------

    fn serve(self: &Arc<Self>, stream: TcpStream, ip: IpAddr) -> io::Result<()> {
        let tls = ServerConnection::new(self.server.clone()).map_err(io::Error::other)?;
        let stream = StreamOwned::new(tls, stream);
        http::serve(stream, &mut |head, body| self.reply(head, body, ip))
    }

    fn reply(&self, head: &Head, body: &mut dyn Read, ip: IpAddr) -> Answer {
        let is_receiving = lock(&self.state).is_receiving;
        let about = || serde_json::to_vec(&self.about(None)).unwrap_or_default();
        match (head.method(), head.path().strip_prefix(BASE)) {
            ("POST", Some("register")) => {
                if let Some(theirs) = whole(body, LONGEST_ABOUT)
                    .ok()
                    .and_then(|b| About::read(&b))
                {
                    self.met(ip, theirs);
                }
                answer(200, about())
            }
            ("GET", Some("info")) if is_receiving => answer(200, about()),
            (_, Some(_)) if is_receiving => {
                let answered = self.inbox.answer(head, body, ip);
                answered.unwrap_or_else(|| answer(404, Vec::new()))
            }
            (_, Some(_)) => answer(403, Vec::new()),
            _ => answer(404, Vec::new()),
        }
    }

    fn heard(self: &Arc<Self>, ip: IpAddr, about: About) {
        let asks = about.announce == Some(true);
        let Some(peer) = self.met(ip, about) else {
            return;
        };
        if !asks || !lock(&self.state).is_receiving {
            return;
        }
        // Anyone could have us connect to many others.
        if self.answering.fetch_add(1, Ordering::SeqCst) >= ANSWERS {
            self.answering.fetch_sub(1, Ordering::SeqCst);
            return;
        }
        let local = self.clone();
        thread::spawn(move || {
            if let Err(e) = send::register(&peer, &local.about(None)) {
                tracing::debug!("LocalSend with {}: {e}", peer.address);
                local.say(Some(false));
            }
            local.answering.fetch_sub(1, Ordering::SeqCst);
        });
    }

    /// Remember who is there.
    fn met(&self, ip: IpAddr, about: About) -> Option<Peer> {
        let is_own = about
            .fingerprint
            .eq_ignore_ascii_case(&self.identity.fingerprint);
        if is_own || about.port == 0 || !is_local(ip) {
            return None;
        }
        let peer = Peer {
            address: SocketAddr::new(ip, about.port),
            about,
        };
        let id = id_of(&peer.about.fingerprint);
        let mut state = lock(&self.state);
        if state.peers.len() >= MOST_PEERS && !state.peers.contains_key(&id) {
            return None;
        }
        let before = state.peers.insert(id, (peer.clone(), Instant::now()));
        drop(state);
        if before.is_none_or(|(b, _)| b != peer) {
            (self.tell)();
        }
        Some(peer)
    }

    // -- What we say -----------------------------------------------------------------------------------

    /// While nothing is received, others don't need to know what this computer is called.
    fn about(&self, announce: Option<bool>) -> About {
        let state = lock(&self.state);
        let is_named = state.is_receiving && !state.name.is_empty();
        let alias = if is_named {
            state.name.clone()
        } else {
            "BYO/OS".into()
        };
        drop(state);
        About {
            alias,
            version: VERSION.into(),
            device_model: Some("BYO/OS".into()),
            device_type: Some("desktop".into()),
            fingerprint: self.identity.fingerprint.clone(),
            port: lock(&self.net).as_ref().map_or(PORT, |n| n.listening.port),
            protocol: "https".into(),
            download: false,
            announce,
        }
    }

    fn say(&self, announce: Option<bool>) {
        let text = serde_json::to_vec(&self.about(announce)).unwrap_or_default();
        if let Some(net) = &*lock(&self.net) {
            let to = SocketAddrV4::new(GROUP.into(), PORT);
            if let Err(e) = net.socket.send_to(&text, to) {
                tracing::debug!("LocalSend: {e}");
            }
        }
    }

    fn call(self: &Arc<Self>) {
        let local = Arc::downgrade(self);
        thread::spawn(move || {
            for pause in CALLS {
                thread::sleep(pause);
                match local.upgrade() {
                    Some(local) => local.say(Some(true)),
                    None => return,
                }
            }
        });
    }

    /// Those that can be shown now
    pub fn near(&self) -> Vec<Near> {
        let state = lock(&self.state);
        if state.looks_until.is_none() {
            return Vec::new();
        }
        let near = |(id, (peer, _)): (&String, &(Peer, Instant))| Near {
            id: id.clone(),
            name: peer.about.alias.clone(),
            kind: peer.about.device_type.clone().unwrap_or_default(),
            is_encrypted: peer.about.is_encrypted(),
        };
        state.peers.iter().map(near).collect()
    }

    // -- Sending ---------------------------------------------------------------------------------------

    /// Returns the ID, or nothing if that device isn't there any more.
    pub fn send(
        self: &Arc<Self>,
        to: &str,
        paths: Vec<PathBuf>,
        text: Option<String>,
    ) -> Option<String> {
        let mut state = lock(&self.state);
        let peer = state.peers.get(to)?.0.clone();
        let outgoing = Arc::new(Outgoing::new(peer, paths, text));
        if state.outgoing.len() >= KEPT {
            let old = state
                .outgoing
                .iter()
                .position(|o| o.view().phase.is_over())?;
            state.outgoing.remove(old);
        }
        state.outgoing.push(outgoing.clone());
        drop(state);
        let id = outgoing.id.clone();
        self.run(outgoing, String::new());
        Some(id)
    }

    fn run(self: &Arc<Self>, outgoing: Arc<Outgoing>, pin: String) {
        let local = self.clone();
        thread::spawn(move || {
            let name = lock(&local.state).name.clone();
            let mut own = local.about(None);
            // Whoever gets something should know from whom.
            if !name.is_empty() {
                own.alias = name;
            }
            outgoing.run(&own, &pin, &*local.tell);
        });
    }

    fn find(&self, id: &str) -> Option<Arc<Outgoing>> {
        lock(&self.state)
            .outgoing
            .iter()
            .find(|o| o.id == id)
            .cloned()
    }

    pub fn cancel(&self, id: &str) {
        if self.find(id).is_some_and(|o| o.cancel()) {
            (self.tell)();
        }
    }

    /// Try again with a PIN.
    pub fn unlock(self: &Arc<Self>, id: &str, pin: &str) {
        let outgoing = self.find(id).filter(|o| o.view().phase == send::Phase::Pin);
        if let Some(outgoing) = outgoing {
            self.run(outgoing, pin.chars().take(100).collect());
        }
    }

    pub fn sending(&self) -> Vec<send::View> {
        let all = lock(&self.state).outgoing.clone();
        all.iter().map(|o| o.view()).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::send::tests::Folder;

    fn local(folder: &Folder, name: &str) -> Arc<Local> {
        let folder = folder.at(&format!("{name}/x")).with_file_name("state");
        let local = Local::new(&folder, Box::new(|_| None), Arc::new(|| ())).unwrap();
        local.set_name(name);
        local
    }

    fn until(what: &str, mut is_so: impl FnMut() -> bool) {
        let begin = Instant::now();
        while !is_so() {
            assert!(
                begin.elapsed() < Duration::from_secs(20),
                "it was never {what}"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Both sides are ours, over a real connection, but without looking for each other in the network.
    #[test]
    fn both_sides() {
        let folder = Folder::new("localsend");
        let (here, there) = (local(&folder, "Here"), local(&folder, "There"));
        // Nothing is opened for that.
        lock(&there.state).is_receiving = true;
        folder.at("got/x");
        there.inbox.set_folder(folder.0.join("got"));
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let listening = there.listen(listener).unwrap();
        let mut about = there.about(None);
        about.port = listening.port;
        let peer = here.met(Ipv4Addr::LOCALHOST.into(), about.clone()).unwrap();
        let to = id_of(&about.fingerprint);
        let big = vec![7; 5_000_000];
        fs::write(folder.at("from/big"), &big).unwrap();
        fs::write(folder.at("from/in/b.txt"), "b").unwrap();
        let view = |id: &str| here.sending().into_iter().find(|v| v.id == id).unwrap();
        let asked = || {
            until("asked", || {
                there
                    .inbox
                    .views()
                    .last()
                    .is_some_and(|v| !v.phase.is_over())
            });
            there.inbox.views().pop().unwrap()
        };

        let id = here.send(&to, vec![folder.0.join("from")], None).unwrap();
        let question = asked();
        assert_eq!(
            (&*question.from, question.items, question.total),
            ("Here", 2, 5_000_001)
        );
        assert_eq!(question.names, ["from"]);
        there.inbox.accept(&question.id);
        until("over", || view(&id).phase.is_over());
        assert_eq!(view(&id).phase, send::Phase::Done, "{:?}", view(&id));
        assert_eq!(view(&id).done, 5_000_001);
        assert!(fs::read(folder.0.join("got/from/big")).unwrap() == big);
        assert_eq!(fs::read(folder.0.join("got/from/in/b.txt")).unwrap(), b"b");

        let id = here.send(&to, Vec::new(), Some("Hello".into())).unwrap();
        let question = asked();
        assert_eq!(question.text.as_deref(), Some("Hello"));
        there.inbox.accept(&question.id);
        until("over", || view(&id).phase.is_over());
        assert_eq!(view(&id).phase, send::Phase::Done);

        // Cancelled while someone there is asked
        let id = here.send(&to, Vec::new(), Some("Hello".into())).unwrap();
        asked();
        here.cancel(&id);
        until("cancelled", || {
            there.inbox.views().pop().unwrap().phase == receive::Phase::Cancelled
        });
        assert_eq!(view(&id).phase, send::Phase::Cancelled);

        // Someone else at the same address
        let other = local(&folder, "Other");
        about.fingerprint = other.identity.fingerprint.clone();
        here.met(peer.address.ip(), about.clone()).unwrap();
        let count = there.inbox.views().len();
        let id = here
            .send(
                &id_of(&about.fingerprint),
                Vec::new(),
                Some("Secret".into()),
            )
            .unwrap();
        until("over", || view(&id).phase.is_over());
        assert_eq!(view(&id).phase, send::Phase::Failed);
        assert_eq!(there.inbox.views().len(), count);

        // Nobody is asked if it is off.
        lock(&there.state).is_receiving = false;
        let id = here.send(&to, Vec::new(), Some("Hello".into())).unwrap();
        until("over", || view(&id).phase.is_over());
        assert_eq!(view(&id).phase, send::Phase::Refused);
        assert_eq!(there.inbox.views().len(), count);
    }

    #[test]
    fn who_is_there() {
        let folder = Folder::new("localsend-near");
        let here = local(&folder, "Here");
        let about = |print: &str| About {
            alias: "Nice Orange".into(),
            fingerprint: print.into(),
            port: 53317,
            protocol: "http".into(),
            ..About::default()
        };
        let ip = |text: &str| text.parse::<IpAddr>().unwrap();
        assert!(here.met(ip("8.8.8.8"), about("a")).is_none());
        assert!(
            here.met(ip("192.168.1.2"), about(&here.identity.fingerprint))
                .is_none()
        );
        assert!(here.met(ip("192.168.1.2"), about("a")).is_some());
        // Only while someone looks
        assert!(here.near().is_empty());
        lock(&here.state).looks_until = Some(Instant::now() + LOOK);
        let near = here.near();
        assert_eq!(
            (near.len(), &*near[0].name, near[0].is_encrypted),
            (1, "Nice Orange", false)
        );
        for i in 0..2 * MOST_PEERS {
            here.met(ip("192.168.1.3"), about(&format!("b{i}")));
        }
        assert_eq!(here.near().len(), MOST_PEERS);
        // The name isn't for everyone.
        assert_eq!(here.about(None).alias, "BYO/OS");
        lock(&here.state).is_receiving = true;
        assert_eq!(here.about(None).alias, "Here");
        // The certificate stays the same.
        let again = local(&folder, "Here");
        assert_eq!(again.identity.fingerprint, here.identity.fingerprint);
    }
}

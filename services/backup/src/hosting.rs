//! Storing the backups of others. Each offer has a `byo-store` of its own, which only knows its folder. Here, streams are checked,
//! and given to the right one.

use std::collections::BTreeMap;
use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use std::{fs, thread};

use byo_kit::folders;
use byo_kit::out::clean;
use byo_peers::{Error, Incoming, Peer};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::Offer;
use crate::store::shelf::{self, Report, Who};

/// Who an offer is for if it is for one's own devices
pub const OWN: &str = "own";

/// The group of a device that has got our account back, and that nobody here has confirmed. It can only read, and `byo-devices` has
/// checked that it may do that by now.
const RECOVERED: &str = "recovered";

/// What `byo-store` is told
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "order", rename_all = "lowercase")]
pub enum Order {
    Quota {
        bytes: u64,
    },
    /// Bring back what was deleted since this day of the store.
    Undo {
        device: String,
        day: u32,
    },
    /// Delete all of a device, for good.
    Forget {
        device: String,
    },
}

/// What it tells
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "said", rename_all = "lowercase")]
pub enum Said {
    Status {
        used: u64,
        quota: u64,
        devices: Vec<Report>,
    },
    Failed {
        message: String,
    },
}

/// What a stream is for. The other side says it, so it can be anything.
#[derive(Debug, Clone, PartialEq)]
pub enum Want {
    /// How much space there is, and what is stored
    Info,
    /// The files of a repository, as restic wants them. Those of another device can only be read.
    Files(String),
    /// Take the sealed password of this device.
    Keep,
    /// The sealed password of a device
    Sealed(String),
    /// One's own devices can have space without anyone having offered it.
    Space,
}

impl Want {
    pub fn args(&self) -> Value {
        match self {
            Self::Info => serde_json::json!({ "want": "info" }),
            Self::Files(of) => serde_json::json!({ "want": "files", "of": of }),
            Self::Keep => serde_json::json!({ "want": "keep" }),
            Self::Sealed(of) => serde_json::json!({ "want": "sealed", "of": of }),
            Self::Space => serde_json::json!({ "want": "space" }),
        }
    }

    fn read(args: &Value) -> Option<Self> {
        let of = clean(args["of"].as_str().unwrap_or_default(), 64);
        Some(match args["want"].as_str()? {
            "info" => Self::Info,
            "files" => Self::Files(of),
            "keep" => Self::Keep,
            "sealed" => Self::Sealed(of),
            "space" => Self::Space,
            _ => return None,
        })
    }
}

/// Whether someone may have this at all, if there is an offer for them
fn may(want: &Want, peer: &Peer) -> bool {
    match want {
        Want::Info => true,
        Want::Files(of) => !is_recovered(peer) || (!of.is_empty() && *of != peer.device),
        Want::Sealed(_) => true,
        Want::Keep => !is_recovered(peer),
        // The answer `ask` means that nobody has decided about it yet.
        Want::Space => peer.own && !peer.ask,
    }
}

/// What a device gets to know about its space at another one
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Info {
    /// Nothing if there is no offer yet, but one of our own devices could have one
    pub quota: u64,
    pub used: u64,
    /// How much more fits in. Older versions don't say it.
    pub free: Option<u64>,
    /// All devices of the same person with something there
    pub stores: Vec<Stored>,
    /// Files of this device that have changed by themselves, such as `data/0a…`
    pub damaged: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stored {
    pub device: String,
    pub name: String,
    pub bytes: u64,
    pub seen: u64,
    pub is_sealed: bool,
}

/// No answer is longer than that, and no sealed password.
const LONGEST: u64 = 256 * 1024;
pub const LONGEST_SEALED: usize = 64 * 1024;

/// Less space than that is of no use to anybody.
pub const SMALLEST_OFFER: u64 = 1_000_000_000;

/// Of so many devices, sealed passwords are kept.
pub const MOST_SEALED: usize = 200;

/// Those who say nothing for so long have gone.
const SILENCE: Duration = Duration::from_secs(60);

/// A new store is there within a moment.
const START: Duration = Duration::from_secs(15);

/// How often a store is started again if it ends by itself
const AGAIN: Duration = Duration::from_secs(60);

struct Running {
    offer: Offer,
    socket: PathBuf,
    child: Child,
    input: Option<ChildStdin>,
    used: u64,
    devices: Vec<Report>,
}

impl Drop for Running {
    fn drop(&mut self) {
        // It ends when nobody can tell it anything any more.
        drop(self.input.take());
        let end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < end {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Default)]
struct State {
    running: BTreeMap<String, Running>,
    tried: BTreeMap<String, Instant>,
    /// The same as in [`crate::config::State`]
    names: BTreeMap<String, String>,
    sealed: BTreeMap<String, String>,
}

pub type Tell = Arc<dyn Fn(News) + Send + Sync>;

/// What the main loop hears
#[derive(Debug, Clone, PartialEq)]
pub enum News {
    /// About an offer
    Said(String, Said),
    /// A device has connected: its ID and name
    Came(String, String),
    /// A device has sent its sealed password.
    Sealed(String, String),
    /// One of our own devices wants to store something here, and there is no offer for them.
    Wanted,
}

#[derive(Clone)]
pub struct Hosting {
    program: PathBuf,
    /// Where the stores are if nobody has chosen another folder
    data: PathBuf,
    sockets: PathBuf,
    state: Arc<Mutex<State>>,
    tell: Tell,
}

/// The program next to ours
pub fn program() -> PathBuf {
    const NAME: &str = "byo-store";
    let own = std::env::current_exe().ok();
    let next = own.map(|own| own.with_file_name(NAME));
    let next = next.filter(|p| byo_kit::component::is_program(p));
    next.or_else(|| byo_kit::component::program(NAME))
        .unwrap_or_else(|| NAME.into())
}

/// It was one of ours once, or someone says so. See `CONNECTED.md`, “Reading backups”.
fn is_recovered(peer: &Peer) -> bool {
    !peer.own && peer.person.is_empty() && peer.group == RECOVERED
}

/// Whether an offer is for someone. Who that is comes from `byo-devices`, never from the other side.
fn is_for(offer: &Offer, peer: &Peer) -> bool {
    match peer.own || is_recovered(peer) {
        true => offer.to == OWN,
        false => !peer.person.is_empty() && offer.to != OWN && offer.to == peer.person,
    }
}

impl Hosting {
    pub fn new(program: PathBuf, data: PathBuf, sockets: PathBuf, tell: Tell) -> Self {
        Self {
            program,
            data,
            sockets,
            state: Arc::default(),
            tell,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn folder(&self, offer: &Offer) -> PathBuf {
        match offer.folder.as_str() {
            "" => self.data.join(&offer.id),
            folder => Path::new(folder).join(format!("byo-store-{}", offer.id)),
        }
    }

    pub fn know(&self, names: &BTreeMap<String, String>, sealed: &BTreeMap<String, String>) {
        let mut state = self.lock();
        state.names.clone_from(names);
        state.sealed.clone_from(sealed);
    }

    /// Start what isn't running, and end what isn't offered any more. Returns the IDs of those whose folder isn't there.
    pub fn update(&self, offers: &[Offer], now: Instant) -> Vec<String> {
        let mut state = self.lock();
        for running in state.running.values_mut() {
            if !matches!(running.child.try_wait(), Ok(None)) {
                tracing::warn!("the store {} has ended", running.offer.id);
                running.input = None;
            }
        }
        state.running.retain(|_, r| r.input.is_some());
        let gone = state
            .running
            .keys()
            .filter(|id| !offers.iter().any(|o| o.id == **id));
        let gone: Vec<String> = gone.cloned().collect();
        let ended: Vec<Running> = gone
            .iter()
            .filter_map(|id| state.running.remove(id))
            .collect();
        let mut away = Vec::new();
        for offer in offers {
            if let Some(running) = state.running.get_mut(&offer.id) {
                let is_new = running.offer.bytes != offer.bytes;
                running.offer = offer.clone();
                if is_new {
                    order(running, &Order::Quota { bytes: offer.bytes });
                }
                continue;
            }
            let folder = self.folder(offer);
            let is_there = match offer.folder.as_str() {
                "" => true,
                above => Path::new(above).is_dir() && (!offer.is_made || folder.is_dir()),
            };
            if !is_there {
                away.push(offer.id.clone());
                continue;
            }
            let last = state.tried.get(&offer.id);
            if last.is_some_and(|t| now.saturating_duration_since(*t) < AGAIN) {
                continue;
            }
            state.tried.insert(offer.id.clone(), now);
            match self.start(offer, &folder) {
                Ok(running) => drop(state.running.insert(offer.id.clone(), running)),
                Err(e) => tracing::error!("can't start {}: {e}", self.program.display()),
            }
        }
        drop(state);
        // This can take a moment, and nobody has to wait for it.
        if !ended.is_empty() {
            thread::spawn(move || drop(ended));
        }
        away
    }

    fn start(&self, offer: &Offer, folder: &Path) -> io::Result<Running> {
        folders::keep_private(folder)?;
        let socket = self.sockets.join(format!("s-{}", offer.id));
        let mut child = Command::new(&self.program)
            .arg(folder)
            .arg(&socket)
            .arg(offer.bytes.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let (input, output) = (child.stdin.take(), child.stdout.take());
        if let Some(output) = output {
            let (this, id) = (self.clone(), offer.id.clone());
            thread::spawn(move || {
                for line in BufReader::new(output).lines().map_while(Result::ok) {
                    let Ok(said) = serde_json::from_str::<Said>(&line) else {
                        continue;
                    };
                    if let Said::Status { used, devices, .. } = &said
                        && let Some(running) = this.lock().running.get_mut(&id)
                    {
                        running.used = *used;
                        running.devices.clone_from(devices);
                    }
                    (this.tell)(News::Said(id.clone(), said));
                }
            });
        }
        Ok(Running {
            offer: offer.clone(),
            socket,
            child,
            input,
            used: 0,
            devices: Vec::new(),
        })
    }

    /// Returns whether the store is there to hear it.
    pub fn order(&self, id: &str, what: &Order) -> bool {
        let mut state = self.lock();
        state.running.get_mut(id).is_some_and(|r| order(r, what))
    }

    /// Delete everything of an offer that is over. This can take long, so it is in a thread.
    pub fn delete(&self, offer: &Offer) {
        let ended = self.lock().running.remove(&offer.id);
        let folder = self.folder(offer);
        thread::spawn(move || {
            drop(ended);
            if let Err(e) = fs::remove_dir_all(&folder)
                && e.kind() != io::ErrorKind::NotFound
            {
                tracing::error!("can't delete {}: {e}", folder.display());
            }
        });
    }

    /// How much stores can still take where they are
    fn free(&self, offer: Option<&Offer>) -> u64 {
        let folder = offer.map(|o| self.folder(o));
        // It isn't there before the first one.
        let folders = folder.iter().map(PathBuf::as_path);
        let mut folders = folders.chain(self.data.ancestors());
        let space = folders.find_map(shelf::space);
        space.map_or(0, shelf::usable)
    }

    /// As much as one's own devices get here without anyone having decided about it
    pub fn usual(&self) -> u64 {
        self.free(None) / 2
    }

    fn found(&self, peer: &Peer) -> Option<(PathBuf, Info)> {
        let state = self.lock();
        let found = state.running.values().find(|r| is_for(&r.offer, peer))?;
        let mut info = info(&state, found, &peer.device);
        let (socket, offer) = (found.socket.clone(), found.offer.clone());
        drop(state);
        let left = info.quota.saturating_sub(info.used);
        info.free = Some(left.min(self.free(Some(&offer))));
        Some((socket, info))
    }

    /// Wait until there is something for one of our own devices.
    fn make_space(&self, peer: &Peer) -> bool {
        let end = Instant::now() + START;
        if self.found(peer).is_none() {
            (self.tell)(News::Wanted);
        }
        while self.found(peer).is_none() {
            if Instant::now() > end {
                return false;
            }
            thread::sleep(Duration::from_millis(50));
        }
        true
    }

    /// A stream of another device, until it ends. Each has a thread.
    pub fn take(&self, incoming: Incoming) {
        let peer = incoming.peer().clone();
        let Some(want) = Want::read(incoming.args()) else {
            return incoming.refuse(Error::Unknown);
        };
        if peer.feature != "store" || !may(&want, &peer) {
            return incoming.refuse(Error::Denied);
        }
        let (socket, info) = match self.found(&peer) {
            Some(found) => found,
            // Our own devices hear how much they could have.
            None if matches!(want, Want::Info | Want::Space) && may(&Want::Space, &peer) => {
                let free = Some(self.usual());
                (
                    PathBuf::new(),
                    Info {
                        free,
                        ..Info::default()
                    },
                )
            }
            // Nobody has offered this device anything.
            None => return incoming.refuse(Error::Denied),
        };
        // Only devices of the same person are in this store.
        let is_known = |device: &str| info.stores.iter().any(|s| s.device == device);
        let sealed = match &want {
            Want::Sealed(of) if is_known(of) => self.lock().sealed.get(of).cloned(),
            _ => None,
        };
        if !is_recovered(&peer) {
            (self.tell)(News::Came(peer.device.clone(), one_line(&peer.name)));
        }
        let result = incoming.accept().and_then(|far| {
            let mut far = far.into_socket();
            match want {
                Want::Info => far.write_all(&serde_json::to_vec(&info)?),
                Want::Sealed(_) => far.write_all(sealed.unwrap_or_default().as_bytes()),
                Want::Keep => {
                    if let Some(text) = read_sealed(&far)? {
                        (self.tell)(News::Sealed(peer.device, text));
                        far.write_all(b"ok")?;
                    }
                    Ok(())
                }
                Want::Space => {
                    let answer: &[u8] = match self.make_space(&peer) {
                        true => b"ok",
                        false if self.usual() < SMALLEST_OFFER => b"full",
                        false => b"busy",
                    };
                    far.write_all(answer)
                }
                Want::Files(of) => {
                    let is_own = of.is_empty() || of == peer.device;
                    let who = Who {
                        // What others have there can only be read.
                        write: is_own && peer.group != RECOVERED,
                        device: if is_own { peer.device } else { of },
                    };
                    connect(&far, &socket, &who)
                }
            }
        });
        if let Err(e) = result {
            tracing::debug!("a stream to a store has ended: {e}");
        }
    }
}

fn one_line(name: &str) -> String {
    clean(&name.replace('\n', " "), 64)
}

fn info(state: &State, running: &Running, device: &str) -> Info {
    let of = |r: &Report| Stored {
        device: r.device.clone(),
        name: state.names.get(&r.device).cloned().unwrap_or_default(),
        bytes: r.kept,
        seen: r.seen,
        is_sealed: state.sealed.contains_key(&r.device),
    };
    let own = running.devices.iter().find(|r| r.device == device);
    let damaged = own.map(|r| r.damaged.iter().take(1000).cloned().collect());
    Info {
        quota: running.offer.bytes,
        used: running.used,
        stores: running.devices.iter().map(of).collect(),
        damaged: damaged.unwrap_or_default(),
        ..Info::default()
    }
}

fn order(running: &mut Running, what: &Order) -> bool {
    let Ok(mut text) = serde_json::to_string(what) else {
        return false;
    };
    text.push('\n');
    let input = running.input.as_mut();
    input.is_some_and(|i| {
        i.write_all(text.as_bytes())
            .and_then(|()| i.flush())
            .is_ok()
    })
}

/// Connect a stream to a store, and say who it is from.
pub fn connect(far: &UnixStream, socket: &Path, who: &Who) -> io::Result<()> {
    let mut store = UnixStream::connect(socket)?;
    let mut line = serde_json::to_vec(who)?;
    line.push(b'\n');
    store.write_all(&line)?;
    let store = &store;
    thread::scope(|scope| {
        scope.spawn(move || {
            let _ = io::copy(&mut &*store, &mut &*far);
            // Nothing else is answered, so nobody has to send anything any more.
            let _ = far.shutdown(Shutdown::Both);
        });
        let _ = io::copy(&mut &*far, &mut &*store);
        let _ = store.shutdown(Shutdown::Write);
    });
    Ok(())
}

fn prepare_reply(stream: &UnixStream) -> io::Result<()> {
    let timeout = stream.set_read_timeout(Some(SILENCE));
    // Darwin rejects SO_RCVTIMEO after the sender has already disconnected.
    // Drain only buffered bytes in this case, without risking an unbounded wait.
    #[cfg(target_vendor = "apple")]
    if matches!(&timeout, Err(e) if e.kind() == io::ErrorKind::InvalidInput) {
        return stream.set_nonblocking(true);
    }
    timeout
}

/// Read the answer to [`Want::Info`]. It is from another device, so all in it is checked.
pub fn read_info(stream: &UnixStream) -> Option<Info> {
    prepare_reply(stream).ok()?;
    let mut text = Vec::new();
    stream.take(LONGEST).read_to_end(&mut text).ok()?;
    let mut info: Info = serde_json::from_slice(&text).ok()?;
    info.stores.retain(|s| crate::link::is_device(&s.device));
    info.stores.truncate(32);
    for stored in &mut info.stores {
        stored.name = one_line(&stored.name);
    }
    Some(info)
}

/// A sealed password. It is base64, and nobody here can open it.
pub fn read_sealed(stream: &UnixStream) -> io::Result<Option<String>> {
    prepare_reply(stream)?;
    let mut text = String::new();
    stream
        .take(LONGEST_SEALED as u64 + 1)
        .read_to_string(&mut text)?;
    Ok(Some(text).filter(|t| is_sealed(t)))
}

pub fn is_sealed(text: &str) -> bool {
    let is_fine = |b: u8| b.is_ascii_alphanumeric() || b"+/=-_".contains(&b);
    (1..=LONGEST_SEALED).contains(&text.len()) && text.bytes().all(is_fine)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_an_offer_is_for() {
        let offer = |to: &str| Offer {
            to: to.into(),
            ..Offer::default()
        };
        let peer = |person: &str, own| Peer {
            person: person.into(),
            own,
            ..Peer::default()
        };
        assert!(is_for(&offer(OWN), &peer("", true)));
        assert!(is_for(&offer("ben"), &peer("ben", false)));
        assert!(!is_for(&offer("ben"), &peer("eve", false)));
        assert!(!is_for(&offer(""), &peer("", false)));
        assert!(!is_for(&offer(OWN), &peer(OWN, false)));
        assert!(!is_for(&offer("ben"), &peer("ben", true)));
    }

    #[test]
    fn a_recovered_device_only_reads() {
        let recovered = Peer {
            device: "new".into(),
            group: RECOVERED.into(),
            ..Peer::default()
        };
        let offer = |to: &str| Offer {
            to: to.into(),
            ..Offer::default()
        };
        assert!(is_for(&offer(OWN), &recovered) && !is_for(&offer(""), &recovered));
        assert!(!is_for(&offer("ben"), &recovered));
        for want in [
            Want::Info,
            Want::Files("old".into()),
            Want::Sealed("old".into()),
        ] {
            assert!(may(&want, &recovered), "{want:?}");
        }
        for want in [
            Want::Keep,
            Want::Space,
            Want::Files(String::new()),
            Want::Files("new".into()),
        ] {
            assert!(!may(&want, &recovered), "{want:?}");
        }
        // Friends can call a group whatever they like.
        let friend = Peer {
            person: "ben".into(),
            ..recovered
        };
        assert!(!is_for(&offer(OWN), &friend) && is_for(&offer("ben"), &friend));
        assert!(!may(&Want::Space, &friend));
        let own = Peer {
            own: true,
            ..Peer::default()
        };
        assert!(may(&Want::Space, &own));
        assert!(!may(&Want::Space, &Peer { ask: true, ..own }));
    }

    /// Hosting that has nothing yet, with a program that stands for a store, and a daemon that streams come through
    fn hosting(name: &str) -> (crate::testing::Folder, Hosting, Arc<Mutex<Vec<News>>>) {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = crate::testing::Folder::new(name);
        let program = folder.path().join("store");
        // It ends with its input, like the real one.
        fs::write(&program, "#!/bin/sh\nexec cat\n").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        let news: Arc<Mutex<Vec<News>>> = Arc::default();
        let heard = news.clone();
        let hosting = Hosting::new(
            program,
            folder.path().join("stores"),
            folder.path().to_owned(),
            Arc::new(move |new| heard.lock().unwrap().push(new)),
        );
        (folder, hosting, news)
    }

    #[test]
    fn space_that_nobody_has_offered() {
        use byo_peers::testing::{Daemon, own_peer};
        let (_folder, hosting, news) = hosting("space");
        let daemon = Arc::new(Daemon::new());
        let peer = |own: bool, group: &str| Peer {
            own,
            group: group.into(),
            feature: "store".into(),
            ..own_peer("Laptop")
        };
        let ask = |peer: Peer, want: &Want| {
            let end = Instant::now() + Duration::from_secs(10);
            loop {
                let pass = daemon.asker(peer.clone()).pass("abc", "store", "store");
                match pass.and_then(|p| p.args(want.args()).open()) {
                    // The service has only just begun.
                    Err(Error::Unknown) if Instant::now() < end => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    other => return other.map(byo_peers::Stream::into_socket),
                }
            }
        };
        let limits = byo_peers::Limits { each: 8, all: 32 };
        let taker = hosting.clone();
        let server = daemon.asker(own_peer("Laptop"));
        server.serve("store", &["store"], limits, move |i| taker.take(i));

        let own = peer(true, "own");
        let info = read_info(&ask(own.clone(), &Want::Info).unwrap()).unwrap();
        assert_eq!(info.quota, 0);
        // Nothing, if the disk of whoever runs this is nearly full
        assert!(info.free.is_some());
        for (peer, want) in [
            (peer(false, RECOVERED), Want::Info),
            (peer(false, RECOVERED), Want::Space),
            (peer(false, "friends"), Want::Info),
            (own.clone(), Want::Files(String::new())),
        ] {
            assert_eq!(ask(peer, &want).unwrap_err(), Error::Denied, "{want:?}");
        }
        // The main loop makes an offer once it hears about it.
        let mut stream = ask(own, &Want::Space).unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        while !news.lock().unwrap().contains(&News::Wanted) {
            assert!(Instant::now() < end, "nobody has asked for space");
            thread::sleep(Duration::from_millis(5));
        }
        let offer = Offer {
            id: "own".into(),
            to: OWN.into(),
            bytes: 5,
            ..Offer::default()
        };
        // Writing the program can fail for a moment while another test starts one.
        let mut now = Instant::now();
        while hosting.found(&peer(true, "own")).is_none() {
            assert!(Instant::now() < end, "the store doesn't start");
            now += AGAIN;
            hosting.update(std::slice::from_ref(&offer), now);
            thread::sleep(Duration::from_millis(5));
        }
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        assert_eq!(answer, "ok");
        // The recovered one sees the same store, but can't put anything into it.
        let info = ask(peer(false, RECOVERED), &Want::Info).unwrap();
        assert_eq!(read_info(&info).unwrap().quota, 5);
        for want in [Want::Keep, Want::Space, Want::Files(String::new())] {
            let refused = ask(peer(false, RECOVERED), &want);
            assert_eq!(refused.unwrap_err(), Error::Denied, "{want:?}");
        }
        hosting.update(&[], now);
    }

    #[test]
    fn lines_of_a_store() {
        let order = Order::Undo {
            device: "a\nb".into(),
            day: 3,
        };
        let text = serde_json::to_string(&order).unwrap();
        assert!(!text.contains('\n'));
        assert_eq!(serde_json::from_str::<Order>(&text).unwrap(), order);
        assert!(serde_json::from_str::<Order>(r#"{"order":"quota"}"#).is_err());
    }

    #[test]
    fn what_streams_are_for() {
        for want in [
            Want::Info,
            Want::Files("a".into()),
            Want::Keep,
            Want::Sealed("b".into()),
            Want::Space,
        ] {
            assert_eq!(Want::read(&want.args()), Some(want));
        }
        assert_eq!(Want::read(&serde_json::json!({ "want": 1 })), None);
        assert_eq!(Want::read(&Value::Null), None);
    }

    /// What comes over a stream that says this and then ends
    fn stream(text: &str) -> UnixStream {
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        // The oversized reply may exceed the kernel's socket buffer.
        if text.len() > LONGEST_SEALED {
            let bytes = text.as_bytes().to_vec();
            thread::spawn(move || theirs.write_all(&bytes).unwrap());
        } else {
            theirs.write_all(text.as_bytes()).unwrap();
        }
        ours
    }

    #[test]
    fn what_others_say() {
        let text = r#"{"quota":5,"stores":[{"device":"../a"},{"device":"b","name":"x\ny"}],"x":1}"#;
        let info = read_info(&stream(text)).unwrap();
        assert_eq!(
            (info.quota, info.stores.len(), &*info.stores[0].name),
            (5, 1, "x y")
        );
        assert_eq!(read_info(&stream("{")), None);
        assert_eq!(read_info(&stream("")), None);
        assert_eq!(
            read_sealed(&stream("ab+/=")).unwrap().as_deref(),
            Some("ab+/=")
        );
        assert_eq!(read_sealed(&stream("a b")).unwrap(), None);
        assert_eq!(
            read_sealed(&stream(&"a".repeat(LONGEST_SEALED + 1))).unwrap(),
            None
        );
    }
}

//! The connections to other devices, which `byo-devices` has. All that we need of `byo-peers` is here.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use byo::Prop;
use byo_kit::out::SharedOut;
use byo_peers::{Backoff, Class, Pass, Server, pass_props, serve_props};
use serde::Serialize;
use serde::de::DeserializeOwned;

pub use byo_peers::{Error, LINK, Peer};

/// Longer messages aren't read. Lists come in parts, so none of ours is longer.
pub const LONGEST: usize = 4 * 1024 * 1024;

/// How long our own daemons may take to answer
const PATIENCE: Duration = Duration::from_secs(20);

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().expect("nobody panics with it")
}

/// What a stream is for. Each belongs to one feature, so nothing gets more than was allowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// Offers of files, and what is said about them
    Offers,
    /// The files themselves
    Files,
    /// Folders that others share
    Shares,
    /// Which synchronized folders there are, and Syncthing
    Sync,
    /// The same for encrypted copies
    Store,
}

impl What {
    fn names(self) -> (&'static str, &'static str, Class) {
        match self {
            Self::Offers => ("send", "send", Class::Normal),
            Self::Files => ("send", "send", Class::Bulk),
            Self::Shares => ("shares", "folder", Class::Normal),
            Self::Sync => ("sync", "sync", Class::Bulk),
            Self::Store => ("store", "sync-store", Class::Bulk),
        }
    }
}

/// Opens streams to other devices. This can take long.
pub trait Dial: Send + Sync {
    fn open(&self, device: &str, what: What) -> Result<UnixStream, Error>;
}

/// What is asked of our own daemons by threads that wait for the answer
pub struct Doors {
    out: SharedOut,
    next: AtomicU64,
    waiting: Mutex<HashMap<u64, Sender<Vec<Prop>>>>,
}

impl Doors {
    pub fn new(out: SharedOut) -> Self {
        Self {
            out,
            next: AtomicU64::new(1),
            waiting: Mutex::default(),
        }
    }

    /// Ask, and wait for the answer. Never call this from the main loop, which has to pass it on.
    pub fn ask(&self, kind: &str, to: &str, props: &[Prop]) -> Result<Vec<Prop>, Error> {
        let seq = self.next.fetch_add(1, Ordering::Relaxed);
        let (sender, answer) = channel();
        lock(&self.waiting).insert(seq, sender);
        self.out.batch(|em| em.request(kind, seq, to, props));
        let answer = answer.recv_timeout(PATIENCE);
        lock(&self.waiting).remove(&seq);
        answer.map_err(|_| Error::NotReady)
    }

    /// Ask for something without caring for the answer.
    pub fn say(&self, kind: &str, to: &str, props: &[Prop]) {
        let seq = self.next.fetch_add(1, Ordering::Relaxed);
        self.out.batch(|em| em.request(kind, seq, to, props));
    }

    /// An answer has come, in the main loop.
    pub fn answer(&self, seq: u64, props: Vec<Prop>) {
        if let Some(sender) = lock(&self.waiting).remove(&seq) {
            let _ = sender.send(props);
        }
    }
}

impl Dial for Doors {
    fn open(&self, device: &str, what: What) -> Result<UnixStream, Error> {
        let (feature, service, class) = what.names();
        let props = self.ask("pass", LINK, &pass_props(device, feature, service))?;
        let stream = Pass::parse(&props)?.class(class).open()?;
        Ok(stream.into_socket())
    }
}

/// Take the streams of others of this kind, for as long as we run. Each has a thread.
pub fn serve(
    doors: Arc<Doors>,
    what: What,
    handle: impl Fn(Peer, UnixStream) + Send + Sync + 'static,
) {
    let handle = Arc::new(handle);
    let (feature, service, _) = what.names();
    thread::spawn(move || {
        let mut backoff = Backoff::new();
        loop {
            let props = doors.ask("serve", LINK, &serve_props(service, &[feature]));
            match props.and_then(|p| Server::parse(&p)) {
                Ok(mut server) => {
                    backoff.connected();
                    while let Some(incoming) = server.next_stream() {
                        let peer = incoming.peer().clone();
                        // This is what was allowed, whatever the service is called.
                        if peer.feature != feature {
                            incoming.refuse(Error::Denied);
                            continue;
                        }
                        let Ok(stream) = incoming.accept() else {
                            continue;
                        };
                        let handle = handle.clone();
                        thread::spawn(move || handle(peer, stream.into_socket()));
                    }
                }
                Err(e) => tracing::debug!("no streams for {service}: {e}"),
            }
            // It has to try again also if nobody has set up devices yet.
            thread::sleep(backoff.next_pause().max(Duration::from_secs(1)));
        }
    });
}

pub fn write<T: Serialize>(to: &mut impl Write, value: &T) -> io::Result<()> {
    byo_peers::write_message(to, value)
}

/// The end is an error, too.
pub fn read<T: DeserializeOwned>(from: &mut impl Read) -> io::Result<T> {
    let message = byo_peers::read_message(from, LONGEST)?;
    message.ok_or_else(|| io::ErrorKind::UnexpectedEof.into())
}

/// A name that nobody else has made, of small letters and digits, which begins with a letter
pub fn new_id() -> String {
    const LETTERS: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut bytes = [0; 24];
    getrandom::fill(&mut bytes).expect("the system has random numbers");
    let letters = bytes
        .iter()
        .map(|b| char::from(LETTERS[usize::from(b & 31)]));
    std::iter::once('k').chain(letters).collect()
}

/// Whether something from another device can be an ID of [`new_id`]
pub fn is_id(text: &str) -> bool {
    let is_fine = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    (16..=40).contains(&text.len()) && text.starts_with('k') && text.bytes().all(is_fine)
}

/// A name for files and objects of ours that stands for something of another device, whatever that is called
pub fn key_of(parts: &[&str]) -> String {
    let mut hasher = blake3::Hasher::new();
    for part in parts {
        hasher.update(&(part.len() as u64).to_be_bytes());
        hasher.update(part.as_bytes());
    }
    hasher.finalize().to_hex()[..20].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        let id = new_id();
        assert!(is_id(&id) && id != new_id(), "{id}");
        for wrong in [
            "",
            "k",
            "../../aaaaaaaaaaaaaaaaaaa",
            "kAAAAAAAAAAAAAAAAAAAA",
        ] {
            assert!(!is_id(wrong), "{wrong}");
        }
        assert_ne!(key_of(&["ab", "c"]), key_of(&["a", "bc"]));
    }

    #[test]
    fn answers_find_who_asked() {
        let (out, take) = byo_kit::out::test_out();
        let doors = Arc::new(Doors::new(out));
        let asking = {
            let doors = doors.clone();
            thread::spawn(move || doors.ask("pass", LINK, &[]))
        };
        while !take().contains("?pass 1 devices:link") {
            thread::sleep(Duration::from_millis(5));
        }
        doors.answer(7, Vec::new());
        doors.answer(1, vec![Prop::val("error", "offline")]);
        let props = asking.join().unwrap().unwrap();
        assert_eq!(Pass::parse(&props).unwrap_err(), Error::Offline);
    }
}

//! The connections to other devices, which `byo-devices` has. All that we need of `byo-peers` is here.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::{Mutex, MutexGuard};

use byo_kit::out::SharedOut;
use byo_peers::{Class, Limits};
use serde::Serialize;
use serde::de::DeserializeOwned;

pub use byo_peers::{Asker, Error, LINK, Peer};

/// Longer messages aren't read. Lists come in parts, so none of ours is longer.
pub const LONGEST: usize = 4 * 1024 * 1024;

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

    /// How many streams of it others can have here
    fn limits(self) -> Limits {
        let (each, all) = match self {
            // One for each offer, also while it waits, and up to four for its files
            Self::Offers | Self::Files => (48, 192),
            // Two for as long as a device is connected. Those that were cut off may still be there for a while.
            Self::Shares => (16, 256),
            Self::Sync => (16, 256),
            Self::Store => (16, 128),
        };
        Limits { each, all }
    }
}

/// Opens streams to other devices. This can take long.
pub trait Dial: Send + Sync {
    fn open(&self, device: &str, what: What) -> Result<UnixStream, Error>;
}

/// Asks our own daemons, in threads.
pub fn asker(out: SharedOut) -> Asker {
    Asker::new(move |kind, seq, to, props| out.batch(|em| em.request(kind, seq, to, props)))
}

impl Dial for Asker {
    fn open(&self, device: &str, what: What) -> Result<UnixStream, Error> {
        let (feature, service, class) = what.names();
        let stream = self.pass(device, feature, service)?.class(class).open()?;
        Ok(stream.into_socket())
    }
}

/// Take the streams of others of this kind, for as long as we run. Each has a thread, which `handle` has to use until its stream
/// is over.
pub fn serve(asker: &Asker, what: What, handle: impl Fn(Peer, UnixStream) + Send + Sync + 'static) {
    let (feature, service, _) = what.names();
    asker.serve(service, &[feature], what.limits(), move |incoming| {
        let peer = incoming.peer().clone();
        match incoming.accept() {
            Ok(stream) => handle(peer, stream.into_socket()),
            Err(e) => tracing::debug!("{} is gone already: {e}", peer.device),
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
    use std::sync::Arc;
    use std::thread;
    use std::time::{Duration, Instant};

    use byo_peers::testing::{Daemon, own_peer};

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
    fn a_stream_only_gets_to_what_it_is_for() {
        let daemon = Arc::new(Daemon::new());
        let asker = daemon.asker(own_peer("Laptop"));
        for what in [What::Offers, What::Shares, What::Sync, What::Store] {
            serve(&asker, what, move |peer, mut stream| {
                write(&mut stream, &(peer.name, peer.feature)).unwrap();
            });
        }
        for (what, feature) in [
            (What::Offers, "send"),
            (What::Files, "send"),
            (What::Shares, "shares"),
            (What::Sync, "sync"),
            (What::Store, "store"),
        ] {
            let end = Instant::now() + Duration::from_secs(10);
            // Nobody may be there yet.
            let mut stream = loop {
                match Dial::open(&asker, "abc", what) {
                    Ok(stream) => break stream,
                    Err(e) => assert!(e == Error::Unknown && Instant::now() < end, "{e}"),
                }
                thread::sleep(Duration::from_millis(10));
            };
            let said: (String, String) = read(&mut stream).unwrap();
            assert_eq!(said, ("Laptop".into(), feature.into()));
        }
        let wrong = asker.pass("abc", "send", "folder").unwrap().open();
        assert_eq!(wrong.unwrap_err(), Error::Denied);
    }
}

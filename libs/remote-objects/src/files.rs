//! Files that the compositor needs, such as fonts and the images of a theme. Commands only have what is in them as a hash, and
//! whoever hasn't seen that yet asks for it. So each is only sent once, also in later sessions.
//!
//! Nothing here ever opens a path that the other side has said.

use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use sha2::{Digest as _, Sha256};

use crate::wire::{Hash, PART};

/// Larger files aren't sent. The compositor doesn't show larger fonts either.
pub const MOST_FILE: u64 = 64 << 20;

/// All that is kept for later
const MOST_KEPT: u64 = 512 << 20;

/// So many can be on their way at once.
const MOST_ARRIVING: usize = 64;

/// What the value of a prop is instead of a path
const MARK: &str = "sha256:";

pub fn hash_of(data: &[u8]) -> Hash {
    Sha256::digest(data).into()
}

pub fn value(hash: &Hash) -> String {
    format!("{MARK}{}", byo_kit::random::hex(hash))
}

/// The hash that a value has, if it is one
pub fn parse(value: &str) -> Option<Hash> {
    let hex = value.strip_prefix(MARK).filter(|h| h.len() == 64)?;
    let mut hash = [0; 32];
    for (byte, pair) in hash.iter_mut().zip(hex.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(hash)
}

/// The parts that something is sent in. There is always at least one.
pub fn parts(data: &[u8]) -> impl Iterator<Item = (bool, Vec<u8>)> {
    let count = data.len().div_ceil(PART).max(1);
    let part = move |i: usize| {
        let end = data.len().min((i + 1) * PART);
        (i + 1 == count, data[i * PART..end].to_vec())
    };
    (0..count).map(part)
}

/// Those that come in parts
#[derive(Default)]
pub struct Arriving(HashMap<Hash, Vec<u8>>);

impl Arriving {
    /// Returns all of it with the last part, if it is what it should be.
    pub fn add(&mut self, hash: Hash, is_last: bool, data: &[u8], most: u64) -> Option<Vec<u8>> {
        if !self.0.contains_key(&hash) && self.0.len() >= MOST_ARRIVING {
            return None;
        }
        let all = self.0.entry(hash).or_default();
        if (all.len() + data.len()) as u64 <= most {
            all.extend(data);
        } else {
            // Something is missing from now on, so the hash is wrong.
            all.clear();
        }
        if !is_last {
            return None;
        }
        self.0.remove(&hash).filter(|all| hash_of(all) == hash)
    }
}

/// Those that were here before, in a folder
pub struct Store(PathBuf);

impl Store {
    pub fn open(folder: &Path) -> io::Result<Self> {
        byo_kit::folders::make_private(folder)?;
        let store = Self(folder.to_owned());
        store.tidy();
        Ok(store)
    }

    /// Without those that nobody has needed for the longest time
    fn tidy(&self) {
        let Ok(entries) = std::fs::read_dir(&self.0) else {
            return;
        };
        let mut all: Vec<_> = entries
            .flatten()
            .filter_map(|e| {
                let data = e.metadata().ok()?;
                Some((data.modified().ok()?, data.len(), e.path()))
            })
            .collect();
        all.sort();
        let mut size: u64 = all.iter().map(|(_, size, _)| size).sum();
        for (_, own, path) in all {
            if size <= MOST_KEPT {
                break;
            }
            let _ = std::fs::remove_file(path);
            size -= own;
        }
    }

    fn path(&self, hash: &Hash) -> PathBuf {
        self.0.join(byo_kit::random::hex(hash))
    }

    pub fn find(&self, hash: &Hash) -> Option<PathBuf> {
        let path = self.path(hash);
        let file = File::options().append(true).open(&path).ok()?;
        // So it is one of those that were needed last.
        let _ = file.set_modified(std::time::SystemTime::now());
        Some(path)
    }

    pub fn put(&self, hash: &Hash, data: &[u8]) -> io::Result<PathBuf> {
        let path = self.path(hash);
        byo_kit::files::store(&path, data)?;
        Ok(path)
    }
}

/// Files here that the other side may ask for
#[derive(Default)]
pub struct Offers {
    paths: HashMap<Hash, String>,
    /// What was read before, with its size and time, as each new compositor gets everything again
    known: HashMap<String, (u64, Option<std::time::SystemTime>, Hash)>,
}

impl Offers {
    /// `None` if there is no such file, or it is too large.
    pub fn add(&mut self, path: &str) -> Option<Hash> {
        let about = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
        let (size, time) = (about.len(), about.modified().ok());
        let known = self.known.get(path);
        let known = known.filter(|(s, t, _)| (*s, *t) == (size, time));
        let hash = match known {
            Some((.., hash)) => *hash,
            None => {
                let data = byo::memory::read(path, MOST_FILE);
                let data = data.inspect_err(|e| tracing::warn!("can't read {path}: {e}"));
                let hash = hash_of(&data.ok()?);
                self.known.insert(path.to_owned(), (size, time, hash));
                hash
            }
        };
        self.paths.insert(hash, path.to_owned());
        Some(hash)
    }

    /// Only what was offered. If it is another one by now, there is nothing.
    pub fn read(&self, hash: &Hash) -> Option<Vec<u8>> {
        let data = byo::memory::read(self.paths.get(hash)?, MOST_FILE).ok()?;
        (hash_of(&data) == *hash).then_some(data)
    }
}

/// Data of the other side that programs here read. They have a moment for it.
#[derive(Default)]
pub struct Shown(VecDeque<(Hash, File)>);

impl Shown {
    const MOST: usize = 8;

    pub fn put(&mut self, hash: Hash, data: &[u8]) -> io::Result<()> {
        let mut stash = byo::memory::Stash::new()?;
        io::Write::write_all(&mut stash, data)?;
        self.0.push_back((hash, stash.into_file()?));
        if self.0.len() > Self::MOST {
            self.0.pop_front();
        }
        Ok(())
    }

    pub fn path(&self, hash: &Hash) -> Option<String> {
        let (_, file) = self.0.iter().rev().find(|(h, _)| h == hash)?;
        Some(byo::memory::path_of(file).to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values() {
        let hash = hash_of(b"abc");
        assert_eq!(parse(&value(&hash)), Some(hash));
        for wrong in ["/etc/passwd", "sha256:", "sha256:zz", &"a".repeat(64)] {
            assert_eq!(parse(wrong), None);
        }
        let wrong = format!("sha256:{}ä", "a".repeat(62));
        assert_eq!(parse(&wrong), None);
    }

    #[test]
    fn in_parts() {
        let data: Vec<u8> = (0..100_000_u32).map(|n| n as u8).collect();
        let hash = hash_of(&data);
        let mut arriving = Arriving::default();
        let mut all = None;
        for (is_last, part) in parts(&data) {
            assert!(all.is_none());
            all = arriving.add(hash, is_last, &part, 1 << 20);
        }
        assert_eq!(all, Some(data.clone()));
        // Something else, or too much
        assert_eq!(arriving.add(hash, true, b"no", 1 << 20), None);
        assert_eq!(arriving.add(hash, true, &data, 1000), None);
        assert_eq!(parts(&[]).count(), 1);
    }

    #[test]
    fn kept_for_later() {
        let folder = byo_kit::folders::temporary("remote-objects").unwrap();
        let path = folder.join("a");
        std::fs::write(&path, "one").unwrap();
        let mut offers = Offers::default();
        let hash = offers.add(path.to_str().unwrap()).unwrap();
        assert_eq!(offers.read(&hash).as_deref(), Some(&b"one"[..]));
        assert_eq!(offers.read(&[0; 32]), None);
        let store = Store::open(&folder.join("store")).unwrap();
        assert_eq!(store.find(&hash), None);
        let kept = store.put(&hash, b"one").unwrap();
        assert_eq!(store.find(&hash), Some(kept));
        std::fs::write(&path, "two!").unwrap();
        assert_eq!(offers.read(&hash), None);
        assert_ne!(offers.add(path.to_str().unwrap()), Some(hash));
    }
}

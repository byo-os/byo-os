//! Where drops are kept: a folder for each, with a file for each part. The time is always given, in seconds since 1970.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::{fs, io};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use ring::digest::{SHA256, digest};
use serde::{Deserialize, Serialize};

use crate::cipher::random;
use crate::{MOST_PARTS, SEALED};

const DAY: u64 = 86400;
/// How many people can be sending something to the same link at once
const MOST_OPEN: usize = 5;
/// How many drops one account can have
const MOST_DROPS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// There is no such drop, or not any more. It says the same for one that someone may not have.
    Gone,
    Full,
    /// What it was made from is another file now.
    Changed,
    Invalid,
    Failed,
}

impl Refusal {
    pub fn word(self) -> &'static str {
        match self {
            Self::Gone => "gone",
            Self::Full => "full",
            Self::Changed => "changed",
            Self::Invalid => "invalid",
            Self::Failed => "failed",
        }
    }
}

type Result<T> = std::result::Result<T, Refusal>;

/// What someone wants a new drop to be
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Wish {
    /// Others put files into it, and nobody else gets them.
    pub ask: bool,
    /// How much there can be in it, sealed
    pub bytes: u64,
    pub until: u64,
    /// How often it can be used
    pub uses: u32,
}

/// Limits of a store
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// How much one account can have
    pub bytes: u64,
    /// How much all can have together
    pub total: u64,
    /// How long a drop can stay at most, in seconds
    pub longest: u64,
}

/// Reads and seals a part when someone wants it, so that nothing is on the disk twice
pub type Live = Arc<dyn Fn(u32) -> Result<Vec<u8>> + Send + Sync>;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct About {
    /// The hash of what whoever made it has to show
    key: String,
    account: String,
    ask: bool,
    bytes: u64,
    used: u64,
    until: u64,
    left: u32,
    /// How many parts it has, once it is complete
    parts: Option<u32>,
    /// The drop with the question that this is an answer to
    to: Option<String>,
    /// Hashes, and until when they are good
    tickets: Vec<(String, u64)>,
}

/// What everyone who knows the ID can see
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shown {
    pub ask: bool,
    pub until: u64,
    pub left: u32,
}

pub struct Store {
    folder: PathBuf,
    limits: Limits,
    all: Mutex<BTreeMap<String, About>>,
    live: Mutex<BTreeMap<String, Live>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// It is as good as the ID that `byo-transfer` makes.
fn new_id() -> String {
    const LETTERS: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let letters = random::<24>().map(|b| char::from(LETTERS[usize::from(b % 32)]));
    format!("k{}", letters.iter().collect::<String>())
}

pub fn is_id(text: &str) -> bool {
    let is_fine = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    (16..=40).contains(&text.len()) && text.starts_with('k') && text.bytes().all(is_fine)
}

pub fn new_key() -> String {
    URL_SAFE_NO_PAD.encode(random::<24>())
}

/// Only this is kept, so nobody can do anything with a stolen disk.
fn hash(key: &str) -> String {
    URL_SAFE_NO_PAD.encode(digest(&SHA256, key.as_bytes()))
}

fn failed(e: impl std::fmt::Display) -> Refusal {
    tracing::warn!("can't keep a drop: {e}");
    Refusal::Failed
}

fn write(path: &Path, data: &[u8]) -> io::Result<()> {
    let new = path.with_extension("new");
    fs::write(&new, data)?;
    fs::rename(new, path)
}

impl About {
    fn is_there(&self, now: u64) -> bool {
        now < self.until
    }

    fn has_ticket(&self, key: &str, now: u64) -> bool {
        let hash = hash(key);
        self.tickets
            .iter()
            .any(|(h, until)| *h == hash && now < *until)
    }
}

impl Store {
    /// The folder has to be one that only this program can read.
    pub fn open(folder: PathBuf, limits: Limits) -> io::Result<Self> {
        let mut all = BTreeMap::new();
        for entry in fs::read_dir(&folder)?.flatten() {
            let id = entry.file_name().to_string_lossy().into_owned();
            let text = fs::read(entry.path().join("about")).unwrap_or_default();
            match serde_json::from_slice::<About>(&text) {
                Ok(mut about) if is_id(&id) => {
                    // What came last wasn't written down, as that would be after each part.
                    let parts = fs::read_dir(entry.path())?.flatten();
                    let parts = parts.filter(|p| p.file_name() != "about");
                    about.used = parts
                        .filter_map(|p| p.metadata().ok())
                        .map(|m| m.len())
                        .sum();
                    all.insert(id, about);
                }
                _ if is_id(&id) => drop(fs::remove_dir_all(entry.path())),
                _ => {}
            }
        }
        Ok(Self {
            folder,
            limits,
            all: Mutex::new(all),
            live: Mutex::default(),
        })
    }

    fn part(&self, id: &str, number: u32) -> PathBuf {
        self.folder.join(id).join(number.to_string())
    }

    fn save(&self, id: &str, about: &About) -> Result<()> {
        let text = serde_json::to_vec(about).map_err(failed)?;
        write(&self.folder.join(id).join("about"), &text).map_err(failed)
    }

    fn add(&self, all: &mut BTreeMap<String, About>, about: About) -> Result<String> {
        let id = new_id();
        fs::create_dir(self.folder.join(&id)).map_err(failed)?;
        self.save(&id, &about)?;
        all.insert(id.clone(), about);
        Ok(id)
    }

    // -- For whoever has it ---------------------------------------------------------------------------

    /// Make a new one. Returns its ID, and the key that changes it.
    pub fn create(&self, account: &str, wish: &Wish, now: u64) -> Result<(String, String)> {
        let longest = now.saturating_add(self.limits.longest);
        if wish.uses == 0 || wish.until <= now {
            return Err(Refusal::Invalid);
        }
        let mut all = lock(&self.all);
        let theirs = all
            .values()
            .filter(|a| a.account == account && a.is_there(now) && a.to.is_none());
        let (count, bytes) = theirs.fold((0, 0_u64), |(n, sum), a| {
            (n + 1, sum.saturating_add(a.bytes))
        });
        let all_bytes = all.values().filter(|a| a.is_there(now) && a.to.is_none());
        let all_bytes = all_bytes.fold(0_u64, |sum, a| sum.saturating_add(a.bytes));
        if all_bytes.saturating_add(wish.bytes) > self.limits.total {
            return Err(Refusal::Full);
        }
        if count >= MOST_DROPS || bytes.saturating_add(wish.bytes) > self.limits.bytes {
            return Err(Refusal::Full);
        }
        let key = new_key();
        let about = About {
            key: hash(&key),
            account: account.to_owned(),
            ask: wish.ask,
            bytes: wish.bytes,
            until: wish.until.min(longest),
            left: wish.uses,
            ..About::default()
        };
        let id = self.add(&mut all, about)?;
        Ok((id, key))
    }

    /// The parts of this one are made when someone wants them. That has to be said again after a restart.
    pub fn set_live(&self, id: &str, parts: u32, live: Live) -> Result<()> {
        let mut all = lock(&self.all);
        let about = all.get_mut(id).ok_or(Refusal::Gone)?;
        about.parts = Some(parts);
        let about = about.clone();
        self.save(id, &about)?;
        lock(&self.live).insert(id.to_owned(), live);
        Ok(())
    }

    /// What was sent to a question: the IDs of all that is complete
    pub fn answers(&self, id: &str, key: &str, now: u64) -> Result<Vec<(String, u32)>> {
        let all = lock(&self.all);
        let about = all
            .get(id)
            .filter(|a| a.is_there(now) && a.key == hash(key));
        about.ok_or(Refusal::Gone)?;
        let its = all.iter().filter(|(_, a)| a.to.as_deref() == Some(id));
        Ok(its
            .filter_map(|(i, a)| Some((i.clone(), a.parts?)))
            .collect())
    }

    /// Delete it, and all answers to it.
    pub fn delete(&self, id: &str, key: &str) -> Result<()> {
        let mut all = lock(&self.all);
        if !self.is_owner(&all, id, key) {
            return Err(Refusal::Gone);
        }
        self.remove(&mut all, id);
        Ok(())
    }

    fn remove(&self, all: &mut BTreeMap<String, About>, id: &str) {
        let answers = all.iter().filter(|(_, a)| a.to.as_deref() == Some(id));
        let mut gone: Vec<String> = answers.map(|(i, _)| i.clone()).collect();
        gone.push(id.to_owned());
        for id in gone {
            all.remove(&id);
            lock(&self.live).remove(&id);
            if let Err(e) = fs::remove_dir_all(self.folder.join(&id)) {
                tracing::warn!("can't delete a drop: {e}");
            }
        }
    }

    /// The key of a question is also good for its answers.
    fn is_owner(&self, all: &BTreeMap<String, About>, id: &str, key: &str) -> bool {
        let hash = hash(key);
        let Some(about) = all.get(id) else {
            return false;
        };
        let asked = about.to.as_ref().and_then(|to| all.get(to));
        about.key == hash || asked.is_some_and(|a| a.key == hash)
    }

    // -- For those with the link ----------------------------------------------------------------------

    pub fn about(&self, id: &str, now: u64) -> Result<Shown> {
        let all = lock(&self.all);
        let is_open = |a: &&About| {
            let is_ready = a.parts.is_some() || a.ask;
            a.is_there(now)
                && a.to.is_none()
                && is_ready
                && (a.left > 0 || a.tickets.iter().any(|t| now < t.1))
        };
        let about = all.get(id).filter(is_open).ok_or(Refusal::Gone)?;
        Ok(Shown {
            ask: about.ask,
            until: about.until,
            left: about.left,
        })
    }

    /// Use it once. Whoever has the ticket can get all parts for a day, as often as they need.
    pub fn take(&self, id: &str, now: u64) -> Result<String> {
        let mut all = lock(&self.all);
        let is_open = |a: &&mut About| {
            a.is_there(now) && a.to.is_none() && !a.ask && a.parts.is_some() && a.left > 0
        };
        let about = all.get_mut(id).filter(is_open).ok_or(Refusal::Gone)?;
        let ticket = new_key();
        about.left -= 1;
        about.tickets.retain(|(_, until)| now < *until);
        about
            .tickets
            .push((hash(&ticket), about.until.min(now + DAY)));
        let about = about.clone();
        self.save(id, &about)?;
        Ok(ticket)
    }

    /// Get a part. That needs a ticket or the key, except for the question itself.
    pub fn get(&self, id: &str, number: u32, key: &str, now: u64) -> Result<Vec<u8>> {
        {
            let all = lock(&self.all);
            let about = all
                .get(id)
                .filter(|a| a.is_there(now))
                .ok_or(Refusal::Gone)?;
            let is_question = about.ask && number == 0;
            if !is_question && !about.has_ticket(key, now) && !self.is_owner(&all, id, key) {
                return Err(Refusal::Gone);
            }
            if !is_question && about.parts.is_none_or(|p| number >= p) {
                return Err(Refusal::Gone);
            }
        }
        let live = lock(&self.live).get(id).cloned();
        match live {
            Some(live) => live(number),
            None => fs::read(self.part(id, number)).map_err(|_| Refusal::Gone),
        }
    }

    /// Begin to send something to a question. Returns its ID, and the key that fills it.
    pub fn begin(&self, to: &str, now: u64) -> Result<(String, String)> {
        let mut all = lock(&self.all);
        let asked = all
            .get(to)
            .filter(|a| a.ask && a.is_there(now) && a.left > 0);
        let asked = asked.ok_or(Refusal::Gone)?.clone();
        let its = || all.values().filter(|a| a.to.as_deref() == Some(to));
        let open = its()
            .filter(|a| a.parts.is_none() && a.is_there(now))
            .count();
        let used = its().fold(0_u64, |sum, a| sum.saturating_add(a.used));
        if open >= MOST_OPEN || used >= asked.bytes {
            return Err(Refusal::Full);
        }
        let key = new_key();
        let about = About {
            key: hash(&key),
            account: asked.account,
            bytes: asked.bytes,
            // Nobody waits longer than that for the rest.
            until: asked.until.min(now + DAY),
            to: Some(to.to_owned()),
            ..About::default()
        };
        let id = self.add(&mut all, about)?;
        Ok((id, key))
    }

    /// Put a part into one that isn't complete, or the question into its drop.
    pub fn put(&self, id: &str, number: u32, key: &str, data: &[u8], now: u64) -> Result<()> {
        let mut all = lock(&self.all);
        let hash = hash(key);
        let about = all
            .get(id)
            .filter(|a| a.is_there(now) && a.key == hash && a.parts.is_none());
        let about = about.ok_or(Refusal::Gone)?;
        if number >= MOST_PARTS
            || data.len() > SEALED
            || data.is_empty()
            || (about.ask && number > 0)
        {
            return Err(Refusal::Invalid);
        }
        let path = self.part(id, number);
        let before = fs::metadata(&path).map_or(0, |m| m.len());
        let used = about.used.saturating_sub(before) + data.len() as u64;
        // All answers to a question share its space.
        let to = about.to.as_deref();
        let others = all
            .iter()
            .filter(|(i, a)| to.is_some() && a.to.as_deref() == to && *i != id);
        let others = others.fold(0_u64, |sum, (_, a)| sum.saturating_add(a.used));
        if used.saturating_add(others) > about.bytes {
            return Err(Refusal::Full);
        }
        // Counted before it is written, so that several at once can't get more than there is
        if let Some(about) = all.get_mut(id) {
            about.used = used;
        }
        drop(all);
        write(&path, data).map_err(failed)
    }

    /// All parts are there.
    pub fn end(&self, id: &str, parts: u32, key: &str, now: u64) -> Result<()> {
        let mut all = lock(&self.all);
        let hash = hash(key);
        let is_right = |a: &&mut About| a.is_there(now) && a.key == hash && !a.ask;
        let about = all.get_mut(id).filter(is_right).ok_or(Refusal::Gone)?;
        if about.parts == Some(parts) {
            // The answer to the first time was lost.
            return Ok(());
        }
        let is_whole =
            (1..=MOST_PARTS).contains(&parts) && (0..parts).all(|n| self.part(id, n).exists());
        if about.parts.is_some() || !is_whole {
            return Err(Refusal::Invalid);
        }
        about.parts = Some(parts);
        let about = about.clone();
        self.save(id, &about)?;
        let Some(to) = about.to else {
            return Ok(());
        };
        // It stays as long as the question, until whoever asked has it.
        if let Some(asked) = all.get_mut(&to) {
            asked.left = asked.left.saturating_sub(1);
            let asked = asked.clone();
            self.save(&to, &asked)?;
            if let Some(about) = all.get_mut(id) {
                about.until = asked.until;
                let about = about.clone();
                self.save(id, &about)?;
            }
        }
        Ok(())
    }

    /// Delete what is over.
    pub fn tidy(&self, now: u64) {
        let mut all = lock(&self.all);
        let is_over = |a: &About| {
            let is_used =
                !a.ask && a.to.is_none() && a.left == 0 && a.tickets.iter().all(|t| t.1 <= now);
            !a.is_there(now) || is_used
        };
        let over: Vec<String> = all
            .iter()
            .filter(|(_, a)| is_over(a))
            .map(|(i, _)| i.clone())
            .collect();
        for id in over {
            if all.contains_key(&id) {
                self.remove(&mut all, &id);
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A store in a folder that is gone after the test
    pub struct Temporary(pub Store, PathBuf);

    impl Drop for Temporary {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.1);
        }
    }

    pub fn store() -> Temporary {
        let folder = std::env::temp_dir().join(format!("byo-drops-{}", new_id()));
        fs::create_dir_all(&folder).unwrap();
        let limits = Limits {
            bytes: 1000,
            total: 2000,
            longest: 100_000,
        };
        Temporary(Store::open(folder.clone(), limits).unwrap(), folder)
    }

    fn wish(ask: bool, bytes: u64, uses: u32) -> Wish {
        Wish {
            ask,
            bytes,
            until: 50_000,
            uses,
        }
    }

    #[test]
    fn sending() {
        let it = store();
        let store = &it.0;
        let (id, key) = store.create("ana", &wish(false, 10, 1), 0).unwrap();
        // Nobody gets anything before it is complete.
        assert_eq!(store.about(&id, 0), Err(Refusal::Gone));
        assert_eq!(store.put(&id, 0, "other", b"list", 0), Err(Refusal::Gone));
        store.put(&id, 0, &key, b"list", 0).unwrap();
        assert_eq!(store.end(&id, 2, &key, 0), Err(Refusal::Invalid));
        store.put(&id, 1, &key, b"part", 0).unwrap();
        assert_eq!(store.put(&id, 2, &key, b"abc", 0), Err(Refusal::Full));
        store.put(&id, 1, &key, b"other", 0).unwrap();
        store.end(&id, 2, &key, 0).unwrap();
        store.end(&id, 2, &key, 0).unwrap();
        assert_eq!(store.put(&id, 1, &key, b"late", 0), Err(Refusal::Gone));
        // Once, but as often as it has to be with that ticket
        assert_eq!(store.get(&id, 0, "", 0), Err(Refusal::Gone));
        assert_eq!(store.about(&id, 0).unwrap().left, 1);
        let ticket = store.take(&id, 0).unwrap();
        assert_eq!(store.take(&id, 0), Err(Refusal::Gone));
        for _ in 0..2 {
            assert_eq!(store.get(&id, 1, &ticket, 5).unwrap(), b"other");
        }
        assert_eq!(store.get(&id, 2, &ticket, 5), Err(Refusal::Gone));
        store.tidy(5);
        // It is still there after a restart, and gone once nobody can use it any more.
        let again = Store::open(it.1.clone(), store.limits).unwrap();
        assert_eq!(again.get(&id, 1, &ticket, 5).unwrap(), b"other");
        assert_eq!(again.get(&id, 1, &ticket, 50_000), Err(Refusal::Gone));
        store.tidy(50_000);
        assert_eq!(fs::read_dir(&it.1).unwrap().count(), 0);
    }

    #[test]
    fn asking() {
        let it = store();
        let store = &it.0;
        let (id, key) = store.create("ana", &wish(true, 20, 1), 0).unwrap();
        store.put(&id, 0, &key, b"question", 0).unwrap();
        assert_eq!(store.get(&id, 0, "", 0).unwrap(), b"question");
        assert_eq!(store.take(&id, 0), Err(Refusal::Gone));
        let (first, its) = store.begin(&id, 0).unwrap();
        let (second, other) = store.begin(&id, 0).unwrap();
        store.put(&first, 0, &its, b"0123456789", 0).unwrap();
        // Both together have as much space as one.
        assert_eq!(
            store.put(&second, 0, &other, b"0123456789a", 0),
            Err(Refusal::Full)
        );
        store.end(&first, 1, &its, 0).unwrap();
        // Only whoever has asked gets it, and others can't even know that it is there.
        assert_eq!(store.about(&first, 0), Err(Refusal::Gone));
        assert_eq!(store.get(&first, 0, &other, 0), Err(Refusal::Gone));
        assert_eq!(store.answers(&id, &other, 0), Err(Refusal::Gone));
        assert_eq!(store.answers(&id, &key, 0).unwrap(), [(first.clone(), 1)]);
        assert_eq!(store.get(&first, 0, &key, 40_000).unwrap(), b"0123456789");
        assert_eq!(store.begin(&id, 0), Err(Refusal::Gone));
        store.delete(&first, &key).unwrap();
        assert_eq!(store.delete(&id, &its), Err(Refusal::Gone));
        store.delete(&id, &key).unwrap();
        assert_eq!(store.get(&second, 0, &other, 0), Err(Refusal::Gone));
    }

    #[test]
    fn limits() {
        let it = store();
        let store = &it.0;
        store.create("ana", &wish(false, 900, 1), 0).unwrap();
        assert_eq!(
            store.create("ana", &wish(false, 101, 1), 0),
            Err(Refusal::Full)
        );
        store.create("ben", &wish(false, 900, 1), 0).unwrap();
        assert_eq!(
            store.create("ben", &wish(false, 1, 0), 0),
            Err(Refusal::Invalid)
        );
        let (id, key) = store.create("ben", &wish(false, 100, 1), 0).unwrap();
        assert_eq!(
            store.put(&id, MOST_PARTS, &key, b"a", 0),
            Err(Refusal::Invalid)
        );
        assert_eq!(
            store.create("eve", &wish(false, 101, 1), 0),
            Err(Refusal::Full)
        );
        let live: Live = Arc::new(|n| Ok(vec![n as u8]));
        store.set_live(&id, 3, live).unwrap();
        assert_eq!(store.get(&id, 2, &key, 0).unwrap(), [2]);
        assert_eq!(store.get(&id, 3, &key, 0), Err(Refusal::Gone));
    }
}

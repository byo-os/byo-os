//! The files that are stored for one person, with a folder for each of their devices, and one limit for all of it.
//!
//! What a device deletes stays in the trash for 30 days, whatever the device says. So whoever has taken it over can't destroy
//! what was there before. Files are never written over, as each is named after its content.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::hex;
use super::names::{Kind, Name, Place};

/// How many days something is in the trash
pub const DAYS: u32 = 30;

const DAY: u64 = 86400;
const BLOCK: u64 = 4096;

/// No file of restic is larger.
const LARGEST: u64 = 256 << 20;
const LARGEST_CONFIG: u64 = 64 << 10;
const LARGEST_LOCK: u64 = 4 << 10;
const MOST_LOCKS: u64 = 1000;
const MOST_DEVICES: usize = 32;

/// What there has to be for index files and so on if the rest is full, or nobody could free any space
const LEAST_EXTRA: u64 = 256 << 20;

/// There is one file for so many bytes at most.
const SMALL: u64 = 256 << 10;
const LEAST_FILES: u64 = 4096;

/// What always stays free on the disk: a tenth of it, but no more than that
const MOST_FREE: u64 = 20_000_000_000;

const PART: usize = 1 << 20;

/// Why something isn't done
#[derive(Debug)]
pub enum No {
    Missing,
    Denied,
    TooLarge,
    /// What came isn't what its name says.
    Wrong,
    Full,
    Failed(io::Error),
}

impl No {
    pub fn status(&self) -> u16 {
        match self {
            Self::Missing => 404,
            Self::Denied => 403,
            Self::TooLarge => 413,
            Self::Wrong => 400,
            Self::Full => 507,
            Self::Failed(_) => 500,
        }
    }
}

impl From<io::Error> for No {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::NotFound => Self::Missing,
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Self::Full,
            _ => Self::Failed(e),
        }
    }
}

/// Which device a stream is from, and whether it may change anything. Whoever opens it has checked that.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Who {
    pub device: String,
    #[serde(default)]
    pub write: bool,
}

/// Counts the days that this runs, at most one for each look at the clock. So nothing is deleted early because the clock was
/// wrong, or because the computer was off for a month.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Days {
    pub day: u32,
    pub since: u64,
}

impl Days {
    /// Returns whether another day has begun.
    pub fn look(&mut self, now: u64) -> bool {
        if now < self.since {
            // The clock was ahead, or is wrong now.
            self.since = now;
            return false;
        }
        let is_over = now - self.since >= DAY;
        if is_over {
            self.day = self.day.saturating_add(1);
            self.since = now;
        }
        is_over
    }
}

/// What is known about a device, besides its files
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Card {
    device: String,
    /// When it was here last
    seen: u64,
    /// Files whose content isn't what their name says, as `data/…`
    damaged: BTreeSet<String>,
}

#[derive(Debug, Default)]
struct Owner {
    card: Card,
    kept: u64,
    trash: u64,
    snapshots: u64,
    locks: u64,
}

struct State {
    quota: u64,
    owners: BTreeMap<String, Owner>,
    days: Days,
    now: u64,
    /// In blocks of the disk, with the trash and what is just coming
    used: u64,
    files: u64,
    next: u64,
}

/// How much is free on a disk, and how large that is
pub type Free = Box<dyn Fn(&Path) -> Option<(u64, u64)> + Send + Sync>;

pub struct Shelf {
    folder: PathBuf,
    free: Free,
    state: Mutex<State>,
}

/// How it is with one device
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Report {
    pub device: String,
    pub kept: u64,
    pub trash: u64,
    pub snapshots: u64,
    pub seen: u64,
    pub damaged: Vec<String>,
    /// Days on which something was deleted: the number, the time, and how many files
    pub days: Vec<(u32, u64, u64)>,
}

pub enum Begun<'a> {
    /// It is there already.
    There,
    Upload(Upload<'a>),
}

/// How much space a file takes on the disk
fn blocks(length: u64) -> u64 {
    length.div_ceil(BLOCK).saturating_mul(BLOCK)
}

fn folder_of(device: &str) -> String {
    let hash: [u8; 32] = Sha256::digest(device.as_bytes()).into();
    hex(&hash[..16])
}

fn sync_folder(folder: &Path) -> io::Result<()> {
    File::open(folder)?.sync_all()
}

/// All files below a folder that have a right name, and their sizes
fn files_in(folder: &Path) -> Vec<(PathBuf, Name, u64)> {
    let mut all = Vec::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name();
        let name = name.to_str().unwrap_or_default();
        if kind.is_dir() && name.len() == 2 {
            all.extend(files_in(&entry.path()));
        } else if kind.is_file()
            && let (Some(name), Ok(facts)) = (Name::read(name), entry.metadata())
        {
            all.push((entry.path(), name, facts.len()));
        }
    }
    all
}

fn path_in(folder: &Path, kind: Kind, name: &Name) -> PathBuf {
    let folder = folder.join(kind.folder());
    match kind {
        // There can be a lot of them.
        Kind::Data => folder.join(name.start()).join(name.as_str()),
        _ => folder.join(name.as_str()),
    }
}

fn label(kind: Kind, name: &Name) -> String {
    format!("{}/{}", kind.folder(), name.as_str())
}

/// The days in a trash, with their number, the time and the folder
fn days_in(folder: &Path) -> Vec<(u32, u64, PathBuf)> {
    let days = fs::read_dir(folder.join("trash"));
    let days = days.into_iter().flatten().flatten().filter_map(|e| {
        let name = e.file_name();
        let (day, time) = name.to_str()?.split_once('-')?;
        Some((day.parse().ok()?, time.parse().ok()?, e.path()))
    });
    let mut days: Vec<_> = days.collect();
    days.sort();
    days
}

pub fn space(folder: &Path) -> Option<(u64, u64)> {
    let facts = rustix::fs::statvfs(folder).ok()?;
    let size = facts.f_frsize;
    Some((
        facts.f_bavail.saturating_mul(size),
        facts.f_blocks.saturating_mul(size),
    ))
}

/// How much of what is free on a disk others can fill, as some of it always stays free
pub fn usable((free, all): (u64, u64)) -> u64 {
    free.saturating_sub((all / 10).min(MOST_FREE))
}

impl Shelf {
    pub fn open(folder: &Path, quota: u64, now: u64, free: Free) -> io::Result<Self> {
        byo_kit::folders::keep_private(folder)?;
        // What was coming when this ended last isn't whole.
        let incoming = folder.join("incoming");
        let _ = fs::remove_dir_all(&incoming);
        byo_kit::folders::make_private(&incoming)?;
        byo_kit::folders::make_private(&folder.join("devices"))?;
        let days = fs::read(folder.join("days.json")).ok();
        let days: Option<Days> = days.and_then(|d| serde_json::from_slice(&d).ok());
        // Without the file, the trash still has the last day that something was deleted.
        let mut days = days.unwrap_or(Days { day: 0, since: now });
        let mut state = State {
            quota,
            owners: BTreeMap::new(),
            days,
            now,
            used: 0,
            files: 0,
            next: 0,
        };
        for entry in fs::read_dir(folder.join("devices"))?.flatten() {
            let path = entry.path();
            let card = fs::read(path.join("card.json")).ok();
            let card: Option<Card> = card.and_then(|c| serde_json::from_slice(&c).ok());
            let name = entry.file_name().to_string_lossy().into_owned();
            // One without a card is still counted, as it takes space.
            let mut owner = Owner {
                card: card.unwrap_or_default(),
                ..Owner::default()
            };
            for kind in Kind::ALL {
                for (_, _, size) in files_in(&path.join(kind.folder())) {
                    match kind {
                        Kind::Locks => owner.locks += 1,
                        Kind::Snapshots => owner.snapshots += 1,
                        _ => {}
                    }
                    if kind != Kind::Locks {
                        owner.kept += blocks(size);
                        state.files += 1;
                    }
                }
            }
            for (day, _, trash) in days_in(&path) {
                days.day = days.day.max(day);
                for kind in Kind::ALL {
                    for (_, _, size) in files_in(&trash.join(kind.folder())) {
                        owner.trash += blocks(size);
                        state.files += 1;
                    }
                }
            }
            state.used += owner.kept + owner.trash;
            state.owners.insert(name, owner);
        }
        state.days = days;
        // Otherwise, a day would never be over on a computer that is off every night.
        let text = serde_json::to_vec(&days).map_err(io::Error::other)?;
        byo_kit::files::store(&folder.join("days.json"), text)?;
        Ok(Self {
            folder: folder.to_owned(),
            free,
            state: Mutex::new(state),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("nobody panics with it")
    }

    fn device(&self, name: &str) -> PathBuf {
        self.folder.join("devices").join(name)
    }

    pub fn set_quota(&self, quota: u64) {
        self.lock().quota = quota;
    }

    /// Say what time it is, from time to time. What is in the trash for long enough goes. Returns whether another day has
    /// begun.
    pub fn look(&self, now: u64) -> bool {
        let mut state = self.lock();
        state.now = now;
        if !state.days.look(now) {
            return false;
        }
        let days = state.days;
        if let Ok(text) = serde_json::to_vec(&days)
            && let Err(e) = byo_kit::files::store(&self.folder.join("days.json"), text)
        {
            tracing::warn!("can't remember which day it is: {e}");
        }
        let names: Vec<String> = state.owners.keys().cloned().collect();
        for name in names {
            for (day, _, trash) in days_in(&self.device(&name)) {
                if day.saturating_add(DAYS) > days.day {
                    continue;
                }
                let mut size = 0;
                let mut count = 0;
                for kind in Kind::ALL {
                    for (path, _, length) in files_in(&trash.join(kind.folder())) {
                        if fs::remove_file(path).is_ok() {
                            size += blocks(length);
                            count += 1;
                        }
                    }
                }
                let _ = fs::remove_dir_all(&trash);
                state.used = state.used.saturating_sub(size);
                state.files = state.files.saturating_sub(count);
                if let Some(owner) = state.owners.get_mut(&name) {
                    owner.trash = owner.trash.saturating_sub(size);
                }
            }
        }
        true
    }

    /// A device is here. The first time, it gets a folder.
    pub fn greet(&self, who: &Who) -> Result<(), No> {
        let name = folder_of(&who.device);
        let mut state = self.lock();
        let now = state.now;
        let count = state.owners.len();
        if !state.owners.contains_key(&name) {
            if !who.write {
                return Err(No::Missing);
            }
            if count >= MOST_DEVICES {
                return Err(No::Full);
            }
        }
        // Others of the same person may look at it, but that isn't a sign of life.
        if !who.write {
            return Ok(());
        }
        let folder = self.device(&name);
        byo_kit::folders::make_private(&folder)?;
        let owner = state.owners.entry(name).or_default();
        owner.card.device.clone_from(&who.device);
        owner.card.seen = now;
        self.write_card(&folder, &owner.card);
        Ok(())
    }

    fn write_card(&self, folder: &Path, card: &Card) {
        if let Ok(text) = serde_json::to_vec(card)
            && let Err(e) = byo_kit::files::store(&folder.join("card.json"), text)
        {
            tracing::warn!("can't write about a device: {e}");
        }
    }

    // -- What clients do ---------------------------------------------------------------------

    pub fn list(&self, who: &Who, kind: Kind) -> Vec<(Name, u64)> {
        let folder = self.device(&folder_of(&who.device)).join(kind.folder());
        let files = files_in(&folder).into_iter();
        files.map(|(_, name, size)| (name, size)).collect()
    }

    /// A file, and how long it is
    pub fn read(&self, who: &Who, place: &Place) -> Result<(File, u64), No> {
        let folder = self.device(&folder_of(&who.device));
        let path = match place {
            Place::Config => folder.join("config"),
            Place::File(kind, name) => path_in(&folder, *kind, name),
            Place::Root | Place::List(_) => return Err(No::Missing),
        };
        let file = File::open(path)?;
        let length = file.metadata()?.len();
        Ok((file, length))
    }

    /// Begin to store something of this length. There is space for it if this works.
    pub fn begin(&self, who: &Who, place: &Place, length: u64) -> Result<Begun<'_>, No> {
        if !who.write {
            return Err(No::Denied);
        }
        let owner_name = folder_of(&who.device);
        let folder = self.device(&owner_name);
        let (path, largest) = match place {
            Place::Config => (folder.join("config"), LARGEST_CONFIG),
            Place::File(kind, name) => {
                let largest = match kind {
                    Kind::Locks => LARGEST_LOCK,
                    Kind::Keys => LARGEST_CONFIG,
                    _ => LARGEST,
                };
                (path_in(&folder, *kind, name), largest)
            }
            Place::Root | Place::List(_) => return Err(No::Denied),
        };
        if length > largest {
            return Err(No::TooLarge);
        }
        let kind = match place {
            Place::File(kind, _) => Some(*kind),
            _ => None,
        };
        let free = (self.free)(&self.folder);
        let mut state = self.lock();
        let quota = state.quota;
        let (used, files) = (state.used, state.files);
        let owner = state.owners.get_mut(&owner_name).ok_or(No::Denied)?;
        let is_there = path.symlink_metadata().is_ok();
        let is_damaged = match place {
            Place::File(kind, name) => owner.card.damaged.contains(&label(*kind, name)),
            _ => false,
        };
        if is_there && !is_damaged {
            return match place {
                // There is only one, and it never changes.
                Place::Config => Err(No::Denied),
                _ => Ok(Begun::There),
            };
        }
        // Without locks, nobody could free any space.
        let is_always = matches!(kind, None | Some(Kind::Locks));
        let size = if is_always { 0 } else { blocks(length) };
        if kind == Some(Kind::Locks) {
            if owner.locks >= MOST_LOCKS {
                return Err(No::Full);
            }
            owner.locks += 1;
        }
        if !is_always {
            let extra = match kind {
                Some(Kind::Data) => 0,
                _ => (quota / 100).max(LEAST_EXTRA),
            };
            let most_files = (quota / SMALL).max(LEAST_FILES);
            // The files of the index are few, so they may be a few more.
            let most_files = most_files + if extra > 0 { LEAST_FILES } else { 0 };
            let is_full = used.saturating_add(size) > quota.saturating_add(extra);
            // If nobody knows how much is free, the disk says so itself in the end.
            let is_disk_full = free.is_some_and(|space| usable(space) < size);
            if is_full || is_disk_full || files >= most_files {
                return Err(No::Full);
            }
            state.used += size;
            state.files += 1;
        }
        state.next += 1;
        let incoming = self.folder.join(format!("incoming/{}", state.next));
        drop(state);
        let mut upload = Upload {
            shelf: self,
            owner: owner_name,
            incoming,
            path,
            place: place.clone(),
            file: None,
            hash: Sha256::new(),
            left: length,
            size,
            is_done: false,
        };
        let mut options = OpenOptions::new();
        let file = options.write(true).create_new(true).mode(0o600);
        upload.file = Some(file.open(&upload.incoming)?);
        Ok(Begun::Upload(upload))
    }

    /// Locks are gone at once, and all else is in the trash.
    pub fn delete(&self, who: &Who, place: &Place) -> Result<(), No> {
        let Place::File(kind, name) = place else {
            return Err(No::Denied);
        };
        if !who.write {
            return Err(No::Denied);
        }
        let owner_name = folder_of(&who.device);
        let folder = self.device(&owner_name);
        let path = path_in(&folder, *kind, name);
        let mut state = self.lock();
        let size = blocks(path.symlink_metadata()?.len());
        let (day, now) = (state.days.day, state.now);
        let owner = state.owners.get_mut(&owner_name).ok_or(No::Missing)?;
        if *kind == Kind::Locks {
            fs::remove_file(path)?;
            owner.locks = owner.locks.saturating_sub(1);
            return Ok(());
        }
        let today = days_in(&folder).into_iter().find(|(d, ..)| *d == day);
        let trash = match today {
            Some((_, _, folder)) => folder,
            None => folder.join(format!("trash/{day}-{now}")),
        };
        let to = path_in(&trash, *kind, name);
        if let Some(folder) = to.parent() {
            byo_kit::folders::make_private(folder)?;
        }
        let was_there = to.symlink_metadata().is_ok();
        fs::rename(&path, &to)?;
        owner.kept = owner.kept.saturating_sub(size);
        if *kind == Kind::Snapshots {
            owner.snapshots = owner.snapshots.saturating_sub(1);
        }
        if was_there {
            state.used = state.used.saturating_sub(size);
            state.files = state.files.saturating_sub(1);
        } else {
            owner.trash += size;
        }
        Ok(())
    }

    // -- What the owner of the disk does -------------------------------------------------------

    /// Bring back all that a device has deleted since this day. As files are never changed, and more of them do no harm, the
    /// repository is as it was, with what is newer.
    pub fn undo(&self, device: &str, since: u32) -> io::Result<u64> {
        let owner_name = folder_of(device);
        let folder = self.device(&owner_name);
        let mut state = self.lock();
        let mut count = 0;
        for (_, _, trash) in days_in(&folder).into_iter().filter(|(d, ..)| *d >= since) {
            for kind in Kind::ALL {
                for (path, name, length) in files_in(&trash.join(kind.folder())) {
                    let size = blocks(length);
                    let to = path_in(&folder, kind, &name);
                    if let Some(folder) = to.parent() {
                        byo_kit::folders::make_private(folder)?;
                    }
                    let is_there = to.symlink_metadata().is_ok();
                    match is_there {
                        true => fs::remove_file(&path)?,
                        false => fs::rename(&path, &to)?,
                    }
                    if is_there {
                        state.used = state.used.saturating_sub(size);
                        state.files = state.files.saturating_sub(1);
                    }
                    let Some(owner) = state.owners.get_mut(&owner_name) else {
                        continue;
                    };
                    owner.trash = owner.trash.saturating_sub(size);
                    if !is_there {
                        count += 1;
                        owner.kept += size;
                        owner.snapshots += u64::from(kind == Kind::Snapshots);
                    }
                }
            }
            let _ = fs::remove_dir_all(trash);
        }
        Ok(count)
    }

    /// Delete all that is stored for a device, for good.
    pub fn forget(&self, device: &str) -> io::Result<()> {
        let name = folder_of(device);
        let mut state = self.lock();
        match fs::remove_dir_all(self.device(&name)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        if let Some(owner) = state.owners.remove(&name) {
            state.used = state.used.saturating_sub(owner.kept + owner.trash);
        }
        // How many files that were isn't known any more, so they are counted again.
        let mut files = 0;
        for name in state.owners.keys() {
            let folder = self.device(name);
            let trash = days_in(&folder).into_iter().map(|(_, _, path)| path);
            for folder in trash.chain([folder.clone()]) {
                let kinds = Kind::ALL.into_iter().filter(|k| *k != Kind::Locks);
                files += kinds
                    .map(|k| files_in(&folder.join(k.folder())).len() as u64)
                    .sum::<u64>();
            }
        }
        state.files = files;
        Ok(())
    }

    pub fn reports(&self) -> Vec<Report> {
        let state = self.lock();
        let owners = state.owners.iter().map(|(name, owner)| {
            let days = days_in(&self.device(name)).into_iter();
            let days = days.map(|(day, time, folder)| {
                let count = Kind::ALL.map(|k| files_in(&folder.join(k.folder())).len() as u64);
                (day, time, count.iter().sum::<u64>())
            });
            Report {
                device: owner.card.device.clone(),
                kept: owner.kept,
                trash: owner.trash,
                snapshots: owner.snapshots,
                seen: owner.card.seen,
                damaged: owner.card.damaged.iter().cloned().collect(),
                days: days.collect(),
            }
        });
        owners.collect()
    }

    /// How much is used and there is, all together
    pub fn usage(&self) -> (u64, u64) {
        let state = self.lock();
        (state.used, state.quota)
    }

    /// Read a part of all files, and see whether they are still what they were. After 30 days, each was read once. It takes
    /// as many breaks as it works, as nobody waits for it. Returns how many are damaged now that weren't.
    pub fn scrub(&self, stop: &AtomicBool, nap: impl Fn(Duration)) -> usize {
        let (day, names) = {
            let state = self.lock();
            let names: Vec<String> = state.owners.keys().cloned().collect();
            (state.days.day, names)
        };
        let mut found = 0;
        for owner_name in names {
            let folder = self.device(&owner_name);
            for kind in Kind::ALL.into_iter().filter(|k| *k != Kind::Locks) {
                for (path, name, _) in files_in(&folder.join(kind.folder())) {
                    if name.first() % DAYS != day % DAYS {
                        continue;
                    }
                    let start = Instant::now();
                    // Something else is wrong if it can't be read, and it may be gone by now.
                    let Ok(is_whole) = is_whole(&path, &name, stop) else {
                        continue;
                    };
                    if stop.load(Ordering::Relaxed) {
                        return found;
                    }
                    let mut state = self.lock();
                    if let Some(owner) = state.owners.get_mut(&owner_name) {
                        let label = label(kind, &name);
                        let is_new = match is_whole {
                            true => owner.card.damaged.remove(&label),
                            false => owner.card.damaged.insert(label),
                        };
                        if is_new {
                            found += usize::from(!is_whole);
                            self.write_card(&folder, &owner.card);
                        }
                    }
                    drop(state);
                    nap(start.elapsed());
                }
            }
        }
        found
    }

    fn release(&self, owner: &str, place: &Place, size: u64) {
        let mut state = self.lock();
        match place {
            Place::File(Kind::Locks, _) => {
                if let Some(owner) = state.owners.get_mut(owner) {
                    owner.locks = owner.locks.saturating_sub(1);
                }
            }
            Place::File(..) => {
                state.used = state.used.saturating_sub(size);
                state.files = state.files.saturating_sub(1);
            }
            _ => {}
        }
    }
}

fn is_whole(path: &Path, name: &Name, stop: &AtomicBool) -> io::Result<bool> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut part = vec![0; PART];
    loop {
        let count = file.read(&mut part)?;
        if count == 0 || stop.load(Ordering::Relaxed) {
            break;
        }
        hash.update(&part[..count]);
    }
    let hash: [u8; 32] = hash.finalize().into();
    Ok(Name::of(&hash) == *name)
}

/// Something that is just coming. If it doesn't get finished, nothing is left of it.
pub struct Upload<'a> {
    shelf: &'a Shelf,
    owner: String,
    incoming: PathBuf,
    path: PathBuf,
    place: Place,
    file: Option<File>,
    hash: Sha256,
    left: u64,
    /// What was counted for it
    size: u64,
    is_done: bool,
}

impl Upload<'_> {
    pub fn write(&mut self, data: &[u8]) -> Result<(), No> {
        self.left = self.left.checked_sub(data.len() as u64).ok_or(No::Wrong)?;
        self.hash.update(data);
        let file = self.file.as_mut().ok_or(No::Wrong)?;
        Ok(file.write_all(data)?)
    }

    /// All of it is there. It gets its place only if it is what its name says.
    pub fn finish(mut self) -> Result<(), No> {
        let hash: [u8; 32] = std::mem::take(&mut self.hash).finalize().into();
        let is_right = match &self.place {
            Place::File(_, name) => Name::of(&hash) == *name,
            _ => true,
        };
        if self.left > 0 || !is_right {
            return Err(No::Wrong);
        }
        self.file.take().ok_or(No::Wrong)?.sync_all()?;
        if let Some(folder) = self.path.parent() {
            byo_kit::folders::make_private(folder)?;
        }
        let shelf = self.shelf;
        let mut state = shelf.lock();
        let device = shelf.device(&self.owner);
        let Some(owner) = state.owners.get_mut(&self.owner) else {
            return Err(No::Denied);
        };
        let damaged = match &self.place {
            Place::File(kind, name) => owner.card.damaged.take(&label(*kind, name)),
            _ => None,
        };
        let mut gone = 0;
        if damaged.is_some() {
            gone = self.path.symlink_metadata().map_or(0, |f| blocks(f.len()));
            fs::rename(&self.incoming, &self.path)?;
            shelf.write_card(&device, &owner.card);
            owner.kept = owner.kept.saturating_sub(gone);
        } else {
            match byo_kit::files::rename(&self.incoming, &self.path) {
                // Two have sent the same at once. That for this one goes again, with what was counted for it.
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    return match self.place {
                        Place::Config => Err(No::Denied),
                        _ => Ok(()),
                    };
                }
                result => result?,
            }
        }
        self.is_done = true;
        let mut count = u64::from(gone > 0);
        if let Place::File(kind, name) = &self.place
            && *kind != Kind::Locks
        {
            owner.kept += self.size;
            if *kind == Kind::Snapshots && gone == 0 {
                owner.snapshots += 1;
            }
            // It was deleted, and is wanted again.
            for (_, _, trash) in days_in(&device) {
                let old = path_in(&trash, *kind, name);
                if let Ok(facts) = old.symlink_metadata()
                    && fs::remove_file(old).is_ok()
                {
                    let size = blocks(facts.len());
                    owner.trash = owner.trash.saturating_sub(size);
                    gone += size;
                    count += 1;
                }
            }
        }
        state.used = state.used.saturating_sub(gone);
        state.files = state.files.saturating_sub(count);
        drop(state);
        if let Some(folder) = self.path.parent() {
            sync_folder(folder)?;
        }
        Ok(())
    }
}

impl Drop for Upload<'_> {
    fn drop(&mut self) {
        if !self.is_done {
            let _ = fs::remove_file(&self.incoming);
            self.shelf.release(&self.owner, &self.place, self.size);
        }
    }
}

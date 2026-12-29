//! Keeps the index as the disk is: looks at all folders, hears of changes, and has files read, one after the other in one
//! thread, and only as much as nobody notices.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, Metadata};
use std::hash::{Hash as _, Hasher as _};
use std::io::{self, Read as _, Seek as _, SeekFrom};
use std::os::unix::ffi::OsStringExt as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::db::{Counts, Entry, Index, Row, Stamp, State};
use crate::find::Live;
use crate::kinds::{Kind, READERS, Reader};
use crate::names::{id_of, path_of};
use crate::pace::{Limits, Pace, Reason, SLICE, Work, World};
use crate::rules::{self, Excluded, Ignored};
use crate::system::{self, Pressure};
use crate::watching::{Hint, Watcher};
use crate::worker::{Outcome, ReadFiles};

/// Files are read once nobody has written to them for so long, in seconds.
const QUIET: i64 = 5;
/// One that is saved all the time isn't read more often, in seconds.
const AGAIN: i64 = 600;
/// Names are looked at this long after a change, together with others.
const SOON: Duration = Duration::from_millis(300);
/// One file that changes all the time isn't looked at more often.
const SAME: Duration = Duration::from_secs(30);
/// How often all folders are looked at, in seconds
const DAILY: i64 = 24 * 3600;
/// The same if there are folders where we don't hear of changes
const OFTEN: i64 = 4 * 3600;
/// Larger ones aren't read, except for what they say about themselves.
const LARGEST: i64 = 100 << 20;
const DEEPEST: u8 = 120;
const COMMIT: Duration = Duration::from_secs(5);
/// Something else has to be done from time to time, even if there is nothing new.
const NAP: Duration = Duration::from_secs(3600);

/// How much space it may take
#[derive(Debug, Clone, Copy)]
pub struct Space {
    /// Below this, nothing is written.
    pub least_free: u64,
    pub most: u64,
    /// Of what is free
    pub share: f64,
}

impl Default for Space {
    fn default() -> Self {
        Self {
            least_free: 2 << 30,
            most: 2 << 30,
            share: 0.05,
        }
    }
}

/// What people have chosen
#[derive(Debug, Clone, PartialEq, Hash)]
pub struct Choice {
    pub excluded: Excluded,
    pub reads_content: bool,
}

impl Default for Choice {
    fn default() -> Self {
        Self {
            excluded: Excluded::default(),
            reads_content: true,
        }
    }
}

/// What others tell the indexer
#[derive(Debug)]
pub enum Order {
    Hint(Hint),
    World(World),
    Choice(Choice),
    Rebuild,
    /// Which files couldn't be read
    Failed(std::sync::mpsc::Sender<Vec<PathBuf>>),
    Quit,
}

/// What it says to others
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Status {
    pub is_scanning: bool,
    pub reason: Option<Reason>,
    pub is_paused: bool,
    pub counts: Counts,
    pub bytes: u64,
}

/// A folder that will be looked at
#[derive(Debug, Clone)]
struct Place {
    path: PathBuf,
    id: i64,
    ignored: Ignored,
    disk: u64,
    depth: u8,
    is_early: bool,
}

pub struct Indexer {
    index: Index,
    folder: PathBuf,
    root: PathBuf,
    root_id: i64,
    live: Arc<Live>,
    files: Box<dyn ReadFiles>,
    watcher: Option<Watcher>,
    pub choice: Choice,
    pub pace: Pace,
    pub space: Space,
    /// Folders whose files come first
    early: Vec<PathBuf>,
    clock: fn() -> i64,
    /// Added to the clock, for tests
    pub skew: i64,
    left: Vec<Place>,
    /// Whether the folders that are left are all of them
    is_full_scan: bool,
    has_unwatched: bool,
    hints: HashMap<PathBuf, Instant>,
    looked: HashMap<PathBuf, Instant>,
    committed: Instant,
    wants_erase: bool,
    is_tidy: bool,
    /// How many files were read, for tests
    pub reads: usize,
}

fn now() -> i64 {
    let time = SystemTime::now().duration_since(UNIX_EPOCH);
    time.map_or(0, |t| i64::try_from(t.as_secs()).unwrap_or(i64::MAX))
}

fn stamp(data: &Metadata) -> Stamp {
    Stamp {
        size: i64::try_from(data.len()).unwrap_or(i64::MAX),
        mtime: system::changed(data),
        ctime: system::touched(data),
        // Only compared, never counted with
        ino: data.ino().cast_signed(),
    }
}

/// Enough to say whether a file is the same as before, without reading large ones as a whole
fn fingerprint(file: &mut File, size: i64) -> io::Result<i64> {
    let mut hash = std::hash::DefaultHasher::new();
    hash.write_i64(size);
    let mut part = Vec::new();
    file.seek(SeekFrom::Start(0))?;
    file.take(256 * 1024).read_to_end(&mut part)?;
    hash.write(&part);
    if size > 256 * 1024 {
        part.clear();
        file.seek(SeekFrom::End(-64 * 1024))?;
        file.take(64 * 1024).read_to_end(&mut part)?;
        hash.write(&part);
    }
    // Zero stands for none.
    Ok(hash.finish().cast_signed() | 1)
}

impl Indexer {
    /// `folder` is where the index is, and `root` what it is about.
    pub fn new(
        folder: &Path,
        root: &Path,
        live: Arc<Live>,
        files: Box<dyn ReadFiles>,
    ) -> rusqlite::Result<Self> {
        let mut index = Index::open(folder, false)?;
        let root_id = index.root(root)?;
        index.commit()?;
        live.set_complete(index.about("scanned")?.is_some());
        let special = byo_kit::folders::special().into_iter();
        let early = special.filter(|(_, role)| matches!(*role, "desktop" | "documents"));
        let mut indexer = Self {
            index,
            folder: folder.to_owned(),
            root: root.to_owned(),
            root_id,
            live,
            files,
            watcher: None,
            choice: Choice::default(),
            pace: Pace::default(),
            space: Space::default(),
            early: early.map(|(p, _)| p).collect(),
            clock: now,
            skew: 0,
            left: Vec::new(),
            is_full_scan: false,
            has_unwatched: false,
            hints: HashMap::new(),
            looked: HashMap::new(),
            committed: Instant::now(),
            wants_erase: false,
            is_tidy: false,
            reads: 0,
        };
        indexer.commit()?;
        Ok(indexer)
    }

    pub fn watch(&mut self, watcher: Option<Watcher>) {
        self.watcher = watcher;
    }

    pub fn index(&self) -> &Index {
        &self.index
    }

    fn now(&self) -> i64 {
        (self.clock)().saturating_add(self.skew)
    }

    /// Look at all folders again.
    pub fn scan(&mut self) {
        let Ok(data) = fs::symlink_metadata(&self.root) else {
            tracing::warn!("{} isn't there", self.root.display());
            return;
        };
        self.left.clear();
        self.left.push(Place {
            path: self.root.clone(),
            id: self.root_id,
            ignored: Ignored::default(),
            disk: data.dev(),
            depth: 1,
            is_early: false,
        });
        self.is_full_scan = true;
        self.has_unwatched = false;
    }

    fn commit(&mut self) -> rusqlite::Result<()> {
        self.index.commit()?;
        self.committed = Instant::now();
        let changes = self.index.take_changes();
        if !changes.is_empty() {
            self.live.apply(changes);
        }
        self.measure();
        Ok(())
    }

    /// How much space there is, and how much of it we may take
    fn measure(&mut self) {
        let own = self.index.bytes();
        if let Some(free) = system::free(&self.folder) {
            let most = (self.space.share * (free + own) as f64) as u64;
            self.pace.limits.is_disk_full = free < self.space.least_free;
            self.pace.limits.is_too_large = own > most.min(self.space.most);
        }
    }

    /// Whether the text of a file will be read, and by whom
    fn reader(&self, name: &str, size: i64, is_ignored: bool) -> Option<Reader> {
        if !self.choice.reads_content || is_ignored || size == 0 || rules::is_secret(name) {
            return None;
        }
        Reader::of_file(name).filter(|r| size <= LARGEST || r.is_quick())
    }

    /// Look into one folder, and write down what is different.
    fn visit(&mut self, place: Place) -> rusqlite::Result<()> {
        // Before it is read, or something could change in between.
        let is_watched = self.watcher.as_ref().is_some_and(|w| w.add(&place.path));
        self.has_unwatched |= !is_watched;
        let entries = match fs::read_dir(&place.path) {
            Ok(entries) => entries,
            // If it is gone, the folder that it was in says so. Otherwise, what we know is better than nothing.
            Err(e) => {
                tracing::debug!("can't look into {}: {e}", place.path.display());
                return Ok(());
            }
        };
        let mut is_partial = false;
        let mut found: Vec<(OsString, Metadata)> = Vec::new();
        for entry in entries {
            let data = entry.and_then(|e| Ok((e.file_name(), fs::symlink_metadata(e.path())?)));
            match data {
                Ok(one) => found.push(one),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(_) => is_partial = true,
            }
        }
        let names: Vec<&OsStr> = found.iter().map(|(n, _)| n.as_os_str()).collect();
        let is_root = place.id == self.root_id;
        let children = self.index.children(place.id)?;
        // A home folder that is empty all at once isn't there yet, such as an encrypted one.
        if is_root && found.is_empty() && !children.is_empty() {
            return Ok(());
        }
        if !is_root && rules::is_closed(&place.path, &names) {
            for child in children {
                self.remove(child.id, &place.path.join(OsString::from_vec(child.name)))?;
            }
            return Ok(());
        }
        let has_project = names.iter().any(|n| rules::is_project(n));
        let place = Place {
            ignored: match names.iter().any(|n| *n == ".gitignore") {
                true => place.ignored.enter(&place.path),
                false => place.ignored.clone(),
            },
            ..place
        };
        let mut known: HashMap<Vec<u8>, Row> =
            children.into_iter().map(|r| (r.name.clone(), r)).collect();
        for (name, data) in &found {
            let row = known.remove(name.as_encoded_bytes());
            self.enter(&place, name, data, row, has_project)?;
        }
        if !is_partial {
            for (name, row) in known {
                self.remove(row.id, &place.path.join(OsString::from_vec(name)))?;
            }
        }
        // The last one comes first.
        self.left.sort_by_key(|p| p.is_early);
        Ok(())
    }

    fn remove(&mut self, id: i64, path: &Path) -> rusqlite::Result<()> {
        self.index.remove(id)?;
        self.is_tidy = false;
        if let Some(watcher) = &self.watcher {
            watcher.forget(path);
        }
        Ok(())
    }

    /// Write down one file or folder, if it isn't as it was
    fn enter(
        &mut self,
        place: &Place,
        name: &OsStr,
        data: &Metadata,
        row: Option<Row>,
        has_project: bool,
    ) -> rusqlite::Result<()> {
        let path = place.path.join(name);
        let types = data.file_type();
        let is_known_type = types.is_file() || types.is_dir() || types.is_symlink();
        if !is_known_type || rules::is_hidden(name) || self.choice.excluded.has(&path) {
            if let Some(row) = row {
                self.remove(row.id, &path)?;
            }
            return Ok(());
        }
        // Something else has the same name now.
        let row = match row {
            Some(row) if (row.kind == Kind::Folder) != types.is_dir() => {
                self.remove(row.id, &path)?;
                None
            }
            row => row,
        };
        let text = name.to_string_lossy();
        let stamp = stamp(data);
        let is_ignored = place.ignored.has(&path, types.is_dir());
        let is_early = place.is_early || self.early.contains(&path);
        let mut entry = Entry {
            parent: place.id,
            name,
            kind: if types.is_dir() {
                Kind::Folder
            } else {
                Kind::of_file(&text)
            },
            stamp,
            state: State::Name,
            is_early,
            due: 0,
            depth: place.depth.saturating_add(1),
        };
        if types.is_dir() {
            let is_other_disk = data.dev() != place.disk;
            let is_closed = is_ignored
                || rules::is_boring(&text, has_project)
                || place.depth >= DEEPEST
                || is_other_disk && system::is_far(&path);
            entry.state = match (is_closed, is_other_disk) {
                (true, _) => State::Closed,
                (_, true) => State::Mount,
                _ => State::Name,
            };
            let was_mount = row.as_ref().is_some_and(|r| r.state == State::Mount);
            let is_empty = || fs::read_dir(&path).is_ok_and(|mut d| d.next().is_none());
            if was_mount && !is_closed && !is_other_disk && is_empty() {
                // The disk isn't there. What is on it hasn't gone away.
                return Ok(());
            }
            let id = match row {
                Some(row) => {
                    if row.state != entry.state || row.stamp.mtime != stamp.mtime {
                        self.index.update(row.id, &entry)?;
                    }
                    if is_closed {
                        for child in self.index.children(row.id)? {
                            self.remove(child.id, &path.join(OsString::from_vec(child.name)))?;
                        }
                    }
                    row.id
                }
                None => self.index.add(&entry)?,
            };
            if !is_closed {
                self.left.push(Place {
                    path,
                    id,
                    ignored: place.ignored.clone(),
                    disk: data.dev(),
                    depth: entry.depth,
                    is_early,
                });
            }
            return Ok(());
        }
        let reader = types
            .is_file()
            .then(|| self.reader(&text, stamp.size, is_ignored))
            .flatten();
        if reader.is_some() {
            entry.state = State::Waiting;
        }
        let now = self.now();
        // Whoever has just written it may go on.
        if stamp.mtime / 1_000_000_000 > now - QUIET {
            entry.due = now + QUIET;
        }
        match row {
            None => {
                self.index.add(&entry)?;
            }
            Some(row) => {
                let was_read = row.state != State::Name;
                let is_other = row.stamp != stamp || row.kind != entry.kind;
                if !is_other && was_read == reader.is_some() {
                    return Ok(());
                }
                if row.read > 0 {
                    entry.due = entry.due.max(row.read + AGAIN).min(now + AGAIN);
                }
                self.index.update(row.id, &entry)?;
            }
        }
        Ok(())
    }

    /// What has to be known about a folder that wasn't reached from the root
    fn place(&self, path: &Path) -> rusqlite::Result<Option<Place>> {
        let Some(id) = id_of(self.index.db(), path)? else {
            return Ok(None);
        };
        let is_closed = self
            .index
            .row(id)?
            .is_none_or(|r| r.state == State::Closed || r.kind != Kind::Folder);
        let Ok(data) = fs::symlink_metadata(path) else {
            return Ok(None);
        };
        if is_closed || !data.is_dir() {
            return Ok(None);
        }
        let above = path
            .strip_prefix(&self.root)
            .map_or(0, |p| p.components().count());
        Ok(Some(Place {
            path: path.to_owned(),
            id,
            ignored: Ignored::above(&self.root, path),
            disk: data.dev(),
            depth: u8::try_from(above + 1).unwrap_or(u8::MAX),
            is_early: self.early.iter().any(|e| path.starts_with(e)),
        }))
    }

    pub fn hint(&mut self, hint: Hint) -> rusqlite::Result<()> {
        match hint {
            Hint::Everything => self.scan(),
            Hint::Entry(path) => {
                self.hints
                    .entry(path)
                    .or_insert_with(|| Instant::now() + SOON);
                // Nobody can follow that, so all is looked at instead.
                if self.hints.len() > 20_000 {
                    self.hints.clear();
                    self.scan();
                }
            }
            Hint::Moved { from, to } => {
                if !self.moved(&from, &to)? {
                    self.hint(Hint::Entry(from))?;
                    self.hint(Hint::Entry(to))?;
                }
            }
        }
        Ok(())
    }

    /// Follow something to its new place, so that nothing has to be read again. Returns whether that was possible.
    fn moved(&mut self, from: &Path, to: &Path) -> rusqlite::Result<bool> {
        let (Some(folder), Some(name)) = (to.parent(), to.file_name()) else {
            return Ok(false);
        };
        let Some(id) = id_of(self.index.db(), from)? else {
            return Ok(false);
        };
        let (Some(row), Some(place)) = (self.index.row(id)?, self.place(folder)?) else {
            return Ok(false);
        };
        let Ok(data) = fs::symlink_metadata(to) else {
            return Ok(false);
        };
        let is_same = data.ino().cast_signed() == row.stamp.ino
            && data.is_dir() == (row.kind == Kind::Folder);
        let is_wanted =
            !rules::is_hidden(name) && !self.choice.excluded.has(to) && !rules::is_sign(name);
        // Whether another folder is boring depends on what is next to it.
        if !is_same || !is_wanted || row.state == State::Closed || row.state == State::Mount {
            return Ok(false);
        }
        if let Some(old) = self.index.child(place.id, name)? {
            if old.id == id {
                return Ok(true);
            }
            self.remove(old.id, to)?;
        }
        let kind = if data.is_dir() {
            Kind::Folder
        } else {
            Kind::of_file(&name.to_string_lossy())
        };
        let entry = Entry {
            parent: place.id,
            name,
            kind,
            stamp: stamp(&data),
            state: if row.state == State::Name {
                State::Name
            } else {
                State::Waiting
            },
            is_early: place.is_early,
            due: 0,
            depth: place.depth.saturating_add(1),
        };
        self.index.update(id, &entry)?;
        // Its name is one of its words.
        self.index.forget_hash(id)?;
        if data.is_dir()
            && let Some(watcher) = &self.watcher
        {
            watcher.renamed(from, to);
        }
        self.hint(Hint::Entry(to.to_owned()))?;
        Ok(true)
    }

    /// Look at what we have heard of. Returns when the next one is.
    fn follow(&mut self) -> rusqlite::Result<Option<Instant>> {
        let now = Instant::now();
        let due: Vec<PathBuf> = self
            .hints
            .extract_if(|_, at| *at <= now)
            .map(|(p, _)| p)
            .collect();
        self.looked.retain(|_, at| at.elapsed() < SAME);
        for path in due {
            let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
                continue;
            };
            let Some(place) = self.place(folder)? else {
                continue;
            };
            if rules::is_sign(name) {
                self.left.push(place);
                continue;
            }
            let row = self.index.child(place.id, name)?;
            match fs::symlink_metadata(&path) {
                Ok(data) => {
                    if row.is_some()
                        && let Some(at) = self.looked.get(&path)
                    {
                        self.hints.insert(path, *at + SAME);
                        continue;
                    }
                    let has_project = data.is_dir() && has_project(folder);
                    self.enter(&place, name, &data, row, has_project)?;
                    self.looked.insert(path, now);
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    if let Some(row) = row {
                        self.remove(row.id, &path)?;
                    }
                }
                Err(_) => {}
            }
        }
        Ok(self.hints.values().min().copied())
    }

    /// Read one file. Returns whether there was one.
    fn read_next(&mut self, work: Work) -> rusqlite::Result<bool> {
        let since = match work {
            Work::Everything => None,
            Work::Today => Some((self.now() - 24 * 3600).saturating_mul(1_000_000_000)),
            Work::Names | Work::Nothing => return Ok(false),
        };
        let now = self.now();
        let Some(row) = self.index.next(now, since)? else {
            return Ok(false);
        };
        let path = path_of(self.index.db(), row.id)?;
        let name = String::from_utf8_lossy(&row.name).into_owned();
        // The rules can have changed since it was entered.
        let is_wanted = path.as_ref().is_some_and(|p| !self.choice.excluded.has(p));
        let (Some(path), Some(reader)) = (path.filter(|_| is_wanted), self.reader(&name, 1, false))
        else {
            self.index.remove(row.id)?;
            return Ok(true);
        };
        let opened = system::open(&path).and_then(|f| Ok((f.metadata()?, f)));
        let (data, mut file) = match opened {
            Ok(opened) => opened,
            Err(e) => {
                tracing::debug!("can't open {}: {e}", path.display());
                match e.kind() {
                    io::ErrorKind::NotFound => {
                        self.index.remove(row.id)?;
                    }
                    _ => self.index.fail(row.id, 6, 0)?,
                }
                return Ok(true);
            }
        };
        let size = i64::try_from(data.len()).unwrap_or(i64::MAX);
        if size > LARGEST && !reader.is_quick() {
            self.index.fail(row.id, 6, 0)?;
            return Ok(true);
        }
        let Ok(hash) = fingerprint(&mut file, size) else {
            self.index.fail(row.id, 2, now + 60)?;
            return Ok(true);
        };
        if hash == row.hash && row.reader == reader.stamp() {
            self.index.is_same(row.id, now)?;
            return Ok(true);
        }
        if !self.files.can_read(reader) {
            self.index.is_missing(row.id, reader)?;
            return Ok(true);
        }
        self.reads += 1;
        self.index.set_trying(Some(row.id));
        let outcome = self.files.read(reader, file);
        match outcome {
            Outcome::Found(found) => self.index.store(&row, reader, &found, hash, now)?,
            Outcome::Unreadable(problem) => {
                tracing::debug!("can't read {}: {problem}", path.display());
                self.index.fail(row.id, 6, 0)?;
            }
            Outcome::Died => {
                tracing::info!("reading {} went wrong", path.display());
                self.index.fail(row.id, 3, now + 60)?;
            }
            Outcome::NoProgram => self.index.is_missing(row.id, reader)?,
            Outcome::NoSandbox => self.pace.limits.has_no_sandbox = true,
        }
        self.index.set_trying(None);
        Ok(true)
    }

    fn finish_scan(&mut self) -> rusqlite::Result<()> {
        if !self.is_full_scan {
            return Ok(());
        }
        self.is_full_scan = false;
        let now = self.now();
        self.index.set_about("scanned", now)?;
        for reader in READERS {
            // Someone may have installed what was missing.
            if reader.program().is_some() && self.files.can_read(reader) {
                self.index.found_program(reader)?;
            }
        }
        self.commit()?;
        self.live.set_complete(true);
        Ok(())
    }

    pub fn is_scanning(&self) -> bool {
        self.is_full_scan
    }

    /// Whether it is time to look at everything again
    fn is_scan_due(&self) -> bool {
        let last = self.index.about("scanned").ok().flatten().unwrap_or(0);
        let pause = if self.has_unwatched { OFTEN } else { DAILY };
        // A clock that was wrong can say that it was in a year.
        !(0..pause).contains(&(self.now() - last))
    }

    /// Do something for a moment. Returns whether there was anything to do.
    pub fn step(&mut self) -> rusqlite::Result<bool> {
        let (work, _) = self.pace.work(Instant::now());
        if work == Work::Nothing {
            match self.index.has_uncommitted() {
                true => self.commit()?,
                false => self.measure(),
            }
            return Ok(false);
        }
        self.follow()?;
        let did = if let Some(place) = self.left.pop() {
            self.visit(place)?;
            if self.left.is_empty() {
                self.finish_scan()?;
            }
            true
        } else if self.wants_erase {
            self.commit()?;
            let is_done = self.index.erase(|| true)?;
            self.wants_erase = !is_done;
            is_done
        } else {
            self.read_next(work)?
        };
        let is_old = self.index.has_uncommitted() && self.committed.elapsed() >= COMMIT;
        if self.index.is_full() || is_old || !did && self.index.has_uncommitted() {
            self.commit()?;
        }
        Ok(did)
    }

    /// Work until there is nothing left, without any rest
    pub fn finish(&mut self) -> rusqlite::Result<()> {
        while self.step()? {}
        Ok(())
    }

    /// A number that is another one if something else was chosen, to notice what has changed while we weren't there
    fn mark(&self) -> i64 {
        let mut hash = std::hash::DefaultHasher::new();
        self.choice.hash(&mut hash);
        hash.finish().cast_signed()
    }

    /// What is chosen at the start
    pub fn begin(&mut self, choice: Choice) -> rusqlite::Result<()> {
        self.choice = choice;
        let mark = self.mark();
        let old = self.index.about("choice")?;
        if old.is_some_and(|o| o != mark) {
            self.wants_erase = true;
            if !self.choice.reads_content {
                self.index.forget_contents()?;
            }
        }
        self.index.set_about("choice", mark)?;
        self.commit()
    }

    pub fn choose(&mut self, choice: Choice) -> rusqlite::Result<()> {
        if choice == self.choice {
            return Ok(());
        }
        let old = std::mem::replace(&mut self.choice, choice);
        if !self.choice.reads_content && old.reads_content {
            self.commit()?;
            self.index.forget_contents()?;
        }
        self.index.set_about("choice", self.mark())?;
        // Everything that isn't wanted any more is gone after it, and what is new is there.
        self.wants_erase |= !self.choice.excluded.is_only_less(&old.excluded);
        self.scan();
        Ok(())
    }

    pub fn rebuild(&mut self) -> rusqlite::Result<()> {
        self.live.set_complete(false);
        self.index.take_changes();
        self.index.commit()?;
        self.index = Index::open(&self.folder, true)?;
        self.root_id = self.index.root(&self.root)?;
        self.live.forget();
        self.pace.limits = Limits::default();
        self.commit()?;
        self.scan();
        Ok(())
    }

    pub fn status(&self) -> Status {
        let (work, reason) = self.pace.work(Instant::now());
        let counts = self.index.counts().unwrap_or_default();
        Status {
            is_scanning: self.is_full_scan,
            // If nothing is left to do, nobody has to know why it wouldn't be done.
            reason: reason
                .filter(|r| counts.waiting > 0 || self.is_full_scan || *r == Reason::Asked),
            is_paused: work == Work::Nothing,
            counts,
            bytes: self.index.bytes(),
        }
    }

    /// Returns whether to go on.
    fn order(&mut self, order: Order) -> rusqlite::Result<bool> {
        match order {
            Order::Hint(hint) => self.hint(hint)?,
            Order::World(world) => self.pace.world = world,
            Order::Choice(choice) => self.choose(choice)?,
            Order::Rebuild => self.rebuild()?,
            Order::Failed(answer) => {
                let _ = answer.send(self.index.failed(100)?);
            }
            Order::Quit => return Ok(false),
        }
        Ok(true)
    }

    /// How long nothing has to be done
    fn nap(&self) -> Duration {
        let (work, reason) = self.pace.work(Instant::now());
        if work == Work::Nothing {
            return match reason {
                Some(Reason::Busy) => self.pace.rest(Instant::now(), Duration::ZERO).max(SLICE),
                Some(Reason::DiskFull) => Duration::from_secs(300),
                _ => NAP,
            };
        }
        let hint = self
            .hints
            .values()
            .min()
            .map(|at| at.saturating_duration_since(Instant::now()));
        let due = self
            .index
            .next_due()
            .ok()
            .flatten()
            .filter(|_| work >= Work::Today);
        // One that is due already isn't read now for another reason, such as its age.
        let due = due
            .map(|d| d - self.now())
            .filter(|d| (1..=AGAIN).contains(d));
        let due = due.map(|d| Duration::from_secs(d.unsigned_abs()));
        [hint, due, Some(NAP)]
            .into_iter()
            .flatten()
            .min()
            .unwrap_or(NAP)
    }

    /// The thread of the indexer. It ends with [`Order::Quit`], or if its database can't be used any more.
    pub fn run(mut self, orders: &Receiver<Order>, tell: impl Fn(Status)) -> rusqlite::Result<()> {
        const TELL: Duration = Duration::from_secs(5);
        system::step_back();
        let pressure = Pressure::new();
        // Nothing is looked at before we know what nobody wants to be looked at.
        loop {
            match orders.recv() {
                Ok(Order::Choice(choice)) => {
                    self.begin(choice)?;
                    break;
                }
                Ok(order) => {
                    if !self.order(order)? {
                        return Ok(());
                    }
                }
                Err(_) => return Ok(()),
            }
        }
        self.scan();
        let mut told: Option<(Instant, Status)> = None;
        let mut slice = Instant::now();
        loop {
            while let Ok(order) = orders.try_recv() {
                if !self.order(order)? {
                    self.commit()?;
                    self.index.close();
                    return Ok(());
                }
            }
            let did = self.step()?;
            let is_time = told.as_ref().is_none_or(|(at, _)| at.elapsed() >= TELL);
            if is_time || !did {
                let status = self.status();
                if told.as_ref().is_none_or(|(_, old)| *old != status) {
                    tell(status);
                }
                told = Some((Instant::now(), status));
            }
            if did {
                let worked = slice.elapsed();
                if worked < SLICE {
                    continue;
                }
                self.rest(&pressure, worked);
            } else {
                if self.is_scan_due()
                    && !self.is_full_scan
                    && self.pace.work(Instant::now()).0 != Work::Nothing
                {
                    self.scan();
                    continue;
                }
                // Only while nobody is there, and until there is nothing left to tidy
                if self.pace.world.is_idle && !self.is_tidy {
                    self.is_tidy = !self.index.tidy()?;
                    self.rest(&pressure, SLICE);
                } else {
                    self.files.rest();
                    match orders.recv_timeout(self.nap()) {
                        Ok(order) => {
                            if !self.order(order)? {
                                self.commit()?;
                                self.index.close();
                                return Ok(());
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => return Ok(()),
                    }
                }
            }
            slice = Instant::now();
        }
    }

    fn rest(&mut self, pressure: &Pressure, worked: Duration) {
        let since = Instant::now();
        loop {
            if self.pace.work(Instant::now()).0 == Work::Nothing {
                return;
            }
            // If others needed something meanwhile, it takes longer. Even without any rest, we ask whether they do.
            let left = self
                .pace
                .rest(since, worked)
                .saturating_sub(since.elapsed());
            match pressure.wait(left) {
                Some(short) => self.pace.press(Instant::now(), since, short),
                None => return,
            }
        }
    }
}

fn has_project(folder: &Path) -> bool {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .take(10_000)
        .any(|e| rules::is_project(&e.file_name()))
}

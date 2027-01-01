//! What is done with a place for backups: setting it up, a backup with all that belongs to it, and looking into it. Each of these
//! takes long and has to be in a thread.

#[cfg(test)]
mod tests;

use std::os::unix::fs::MetadataExt as _;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use std::{fs, io, thread};

use byo_kit::folders;
use byo_kit::tr;
use serde::{Deserialize, Serialize};

use crate::config::{Kind, Memory, Place};
use crate::door::{Door, Limit};
use crate::engine::{
    Backup, Engine, Found, Node, Progress, Repo, Restored, Stop, Trouble, Where, unstoppable,
};
use crate::hosting::{self, Info, Want};
use crate::keep::{self, Snapshot};
use crate::link::Error;
use crate::password::Password;
use crate::plan::{self, Care, Now};
use crate::store::http;

/// More often than that, nobody can see how far it is.
const OFTEN: Duration = Duration::from_millis(500);

/// How many files are restored as a test, and how large they may be
const TESTS: usize = 5;
const LARGEST_TEST: u64 = 50 * 1024 * 1024;

/// Why something didn't work
#[derive(Debug, Clone, PartialEq)]
pub enum Problem {
    Engine(Trouble),
    Link(Error),
    /// The disk isn't connected, or the folder isn't there.
    Away,
    /// Something else is there.
    Other,
    /// A check has failed, or what came back isn't what was stored.
    Damaged,
    /// People have chosen a password that is too short.
    Short,
}

impl From<Trouble> for Problem {
    fn from(trouble: Trouble) -> Self {
        Self::Engine(trouble)
    }
}

impl From<io::Error> for Problem {
    fn from(e: io::Error) -> Self {
        Self::Engine(e.into())
    }
}

impl From<Error> for Problem {
    fn from(e: Error) -> Self {
        Self::Link(e)
    }
}

impl Problem {
    /// For programs
    pub fn word(&self) -> &str {
        match self {
            Self::Engine(Trouble::Missing) => "missing",
            Self::Engine(Trouble::Old) => "old",
            Self::Engine(Trouble::WrongPassword) => "password",
            Self::Engine(Trouble::Full) => "full",
            Self::Engine(Trouble::Stopped) => "cancelled",
            Self::Engine(Trouble::Gone) => "gone",
            Self::Engine(_) => "failed",
            Self::Link(e) => e.word(),
            Self::Away => "away",
            Self::Other => "other",
            Self::Damaged => "damaged",
            Self::Short => "short",
        }
    }

    /// For people. `name` is that of the place.
    pub fn text(&self, name: &str) -> String {
        match self {
            Self::Engine(trouble) => trouble.text(),
            Self::Link(Error::Denied) => {
                tr!("“{name}” doesn’t offer storage to this device.", name)
            }
            Self::Link(e) => e.text(name),
            Self::Away => tr!("“{name}” isn’t connected.", name),
            Self::Other => tr!("“{name}” contains a different backup than expected.", name),
            Self::Damaged => tr!("The backup on “{name}” is damaged.", name),
            Self::Short => {
                let least = crate::password::SHORTEST;
                tr!("The password must have at least {least} characters.", least)
            }
        }
    }

    /// It is only a matter of time, so nobody has to do anything.
    pub fn can_pass(&self) -> bool {
        match self {
            Self::Link(e) => e.can_pass(),
            Self::Away | Self::Engine(Trouble::Stopped | Trouble::Locked) => true,
            _ => false,
        }
    }
}

type Result<T = ()> = std::result::Result<T, Problem>;

/// Opens a stream to another device.
pub type Dial = Arc<dyn Fn(&str, &Want) -> std::result::Result<UnixStream, Error> + Send + Sync>;

/// What all of this needs
#[derive(Clone)]
pub struct Tools {
    pub engine: Engine,
    pub dial: Dial,
    pub find_disk: fn(&str) -> Option<PathBuf>,
    pub limit: Limit,
    pub sockets: PathBuf,
    /// Files that are only there while something runs
    pub folder: PathBuf,
}

/// A repository that can be used, for as long as this is there
struct Reached {
    repo: Repo,
    door: Option<Door>,
}

impl Reached {
    /// Why it really didn't work. restic only knows that its socket didn't answer.
    fn explain(&self, problem: Problem) -> Problem {
        let trouble = self.door.as_ref().and_then(Door::trouble);
        match (problem, trouble) {
            // Someone has stopped it, or the door has.
            (Problem::Engine(Trouble::Stopped), Some(e)) if !e.can_pass() => e.into(),
            (Problem::Engine(Trouble::Failed(_)), Some(e)) => e.into(),
            (problem, _) => problem,
        }
    }
}

/// The part that is going on, for people
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Doing {
    Preparing,
    /// A step of the first backup, and how many there are
    Stage(usize, usize),
    Copying,
    Cleaning,
    Checking,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Doing(Doing),
    Progress(Progress),
    /// The way to the store is interrupted, or fine again.
    Waiting(Option<Error>),
    /// This has to be remembered, whatever happens next.
    Memory(Box<Memory>),
}

/// What a backup needs to know
pub struct Order {
    pub place: Place,
    pub password: Password,
    pub memory: Memory,
    /// What this device is called in snapshots
    pub host: String,
    pub stages: Vec<Vec<PathBuf>>,
    pub exclude: Vec<String>,
    pub now: Now,
    /// The password for the other devices of the account
    pub sealed: Option<String>,
}

/// A new repository that isn't at a store yet. If that is interrupted, the same one is sent again.
#[derive(Serialize, Deserialize)]
struct New {
    id: String,
    config: Vec<u8>,
    name: String,
    key: Vec<u8>,
}

fn now() -> u64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.map_or(0, |n| n.as_secs())
}

fn snapshots_of(found: &[Found], host: &str) -> Vec<Snapshot> {
    let own = found.iter().filter(|f| f.host == host);
    let own = own.map(|f| Snapshot {
        id: f.id.clone(),
        time: f.time,
        is_partial: f.is_partial,
    });
    own.collect()
}

impl Tools {
    /// Where the repository of a place is now
    pub fn folder_of(&self, place: &Place) -> Option<PathBuf> {
        match place.kind {
            // Never by a path alone: if the disk isn't there, its folder may still be, on the disk of the system.
            Kind::Disk => Some((self.find_disk)(&place.disk)?.join(&place.path)),
            Kind::Folder => Some(place.path.clone().into()).filter(|p: &PathBuf| p.is_absolute()),
            Kind::Device => None,
        }
    }

    /// Whether a disk or folder is there, without looking into it
    pub fn is_there(&self, place: &Place) -> bool {
        self.folder_of(place).is_some_and(|p| p.is_dir())
    }

    fn reach(&self, place: &Place, password: &Password, stop: &Stop) -> Result<Reached> {
        let repo = |at| Repo {
            at,
            password: password.clone(),
            is_fresh: false,
            is_read_only: place.read_only,
        };
        if place.kind != Kind::Device {
            let folder = self.folder_of(place).filter(|p| p.is_dir());
            return Ok(Reached {
                repo: repo(Where::Folder(folder.ok_or(Problem::Away)?)),
                door: None,
            });
        }
        let (dial, device) = (self.dial.clone(), place.device.clone());
        let want = Want::Files(place.of.clone());
        let dial = Arc::new(move || dial(&device, &want));
        let door = Door::open(&self.sockets, dial, self.limit.clone(), stop.clone())?;
        #[cfg(test)]
        if !self.engine.knows_sockets() {
            let port = tests::bridge(door.path());
            return Ok(Reached {
                repo: repo(Where::Port(port)),
                door: Some(door),
            });
        }
        if !self.engine.knows_sockets() {
            return Err(Trouble::Old.into());
        }
        Ok(Reached {
            repo: repo(Where::Socket(door.path().to_owned())),
            door: Some(door),
        })
    }

    /// Do something with a repository.
    fn with<T>(
        &self,
        place: &Place,
        password: &Password,
        stop: &Stop,
        f: impl FnOnce(&Reached) -> Result<T>,
    ) -> Result<T> {
        let reached = self.reach(place, password, stop)?;
        f(&reached).map_err(|p| reached.explain(p))
    }

    // -- Setting up -----------------------------------------------------------------------

    /// What another device says about the space for us
    pub fn info(&self, device: &str) -> Result<Info> {
        let stream = (self.dial)(device, &Want::Info)?;
        hosting::read_info(&stream).ok_or(Problem::Link(Error::Lost))
    }

    /// The sealed password of a device whose backups are at another one
    pub fn sealed(&self, device: &str, of: &str) -> Result<Option<String>> {
        let stream = (self.dial)(device, &Want::Sealed(of.to_owned()))?;
        Ok(hosting::read_sealed(&stream)?)
    }

    /// Have one of our own devices offer some of its space. Those of others have refused before.
    fn ask_for_space(&self, device: &str) -> Result {
        use std::io::Read as _;
        let stream = (self.dial)(device, &Want::Space)?;
        stream.set_read_timeout(Some(Duration::from_secs(60)))?;
        let mut answer = String::new();
        stream.take(16).read_to_string(&mut answer)?;
        match answer.as_str() {
            "ok" => Ok(()),
            "full" => Err(Trouble::Full.into()),
            "busy" => Err(Error::Busy.into()),
            _ => Err(Error::Lost.into()),
        }
    }

    fn keep_sealed(&self, device: &str, sealed: &str) -> Result {
        use std::io::{Read as _, Write as _};
        let mut stream = (self.dial)(device, &Want::Keep)?;
        stream.set_read_timeout(Some(Duration::from_secs(60)))?;
        stream.write_all(sealed.as_bytes())?;
        stream.shutdown(std::net::Shutdown::Write)?;
        let mut answer = String::new();
        stream.take(16).read_to_string(&mut answer)?;
        match answer.as_str() {
            "ok" => Ok(()),
            _ => Err(Error::Lost.into()),
        }
    }

    /// Make the repository of a new place, or find the one that is there. Returns its ID.
    pub fn set_up(&self, place: &Place, password: &Password, stop: &Stop) -> Result<String> {
        if place.kind != Kind::Device {
            return self.set_up_folder(place, password, stop);
        }
        // This says at once whether there is any space for us at all.
        let info = self.info(&place.device)?;
        if info.quota == 0 && !place.read_only {
            self.ask_for_space(&place.device)?;
        }
        let file = self.folder.join(format!("new-{}.json", place.id));
        let unfinished = fs::read(&file)
            .ok()
            .and_then(|t| serde_json::from_slice::<New>(&t).ok());
        let new = match unfinished {
            Some(new) => new,
            None if place.read_only => return self.id(place, password, stop),
            None => {
                // There may be one from before, such as if this place was removed here and is added again.
                match self.id(place, password, stop) {
                    Err(Problem::Engine(Trouble::NoRepository)) => {}
                    other => return other,
                }
                let (id, config, name, key) = self.engine.init_unnamed(password, stop)?;
                let new = New {
                    id,
                    config,
                    name,
                    key,
                };
                byo_kit::files::store(&file, serde_json::to_vec(&new).map_err(io::Error::from)?)?;
                new
            }
        };
        let send = |path: &str, data: &[u8]| -> Result<u16> {
            let stream = (self.dial)(&place.device, &Want::Files(String::new()))?;
            Ok(http::post(stream, path, data)?)
        };
        let key = format!("/keys/{}", new.name);
        for (path, data) in [("/config", &new.config), (key.as_str(), &new.key)] {
            match send(path, data)? {
                200 => {}
                // It is there already. Whether it is ours is seen below.
                403 if path == "/config" => {}
                507 => return Err(Trouble::Full.into()),
                other => {
                    return Err(Trouble::Failed(tr!(
                        "the store has answered {status}",
                        status = other
                    ))
                    .into());
                }
            }
        }
        let id = self.id(place, password, stop)?;
        let _ = fs::remove_file(&file);
        match id == new.id {
            true => Ok(id),
            false => Err(Problem::Other),
        }
    }

    fn set_up_folder(&self, place: &Place, password: &Password, stop: &Stop) -> Result<String> {
        let folder = self.folder_of(place).ok_or(Problem::Away)?;
        // What it is in has to be there.
        if !folder.parent().is_some_and(Path::is_dir) {
            return Err(Problem::Away);
        }
        if folder.join("config").exists() || place.read_only {
            return self.id(place, password, stop);
        }
        folders::keep_private(&folder)?;
        if folder.read_dir()?.next().is_some() {
            return Err(Problem::Other);
        }
        let repo = Repo {
            at: Where::Folder(folder),
            password: password.clone(),
            is_fresh: false,
            is_read_only: false,
        };
        Ok(self.engine.init(&repo, stop)?)
    }

    fn id(&self, place: &Place, password: &Password, stop: &Stop) -> Result<String> {
        self.with(place, password, stop, |r| {
            Ok(self.engine.id(&r.repo, stop)?)
        })
    }

    // -- Backups ----------------------------------------------------------------------------

    /// Make a backup, and take care of those that there are. The memory is what is true afterwards, also if it didn't work.
    pub fn backup(
        &self,
        order: Order,
        stop: &Stop,
        tell: &(dyn Fn(Step) + Sync),
    ) -> (Memory, Result) {
        let mut memory = order.memory.clone();
        tell(Step::Doing(Doing::Preparing));
        let result = self.with(&order.place, &order.password, stop, |reached| {
            let is_done = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let watch = reached.door.as_ref().map(Door::watch);
            thread::scope(|scope| {
                if let Some(watch) = watch {
                    let is_done = is_done.clone();
                    scope.spawn(move || {
                        let mut last = None;
                        while !is_done.load(Ordering::Relaxed) {
                            thread::sleep(Duration::from_millis(200));
                            let now = watch();
                            if now != last {
                                last.clone_from(&now);
                                tell(Step::Waiting(now));
                            }
                        }
                    });
                }
                let result = self.run(&order, reached, &mut memory, stop, tell);
                is_done.store(true, Ordering::Relaxed);
                result
            })
        });
        (memory, result)
    }

    fn run(
        &self,
        order: &Order,
        reached: &Reached,
        memory: &mut Memory,
        stop: &Stop,
        tell: &(dyn Fn(Step) + Sync),
    ) -> Result {
        let (engine, repo, place) = (&self.engine, &reached.repo, &order.place);
        // Another one with the same name, or an empty folder, never gets a backup.
        if engine.id(repo, stop)? != place.repository {
            return Err(Problem::Other);
        }
        engine.unlock(repo, stop)?;
        let is_forced = self.repair(order, reached, stop)?;
        let mut found = engine.snapshots(repo, stop)?;
        self.compare(order, memory, &found);
        let is_first = !memory.past.is_whole;
        let count = order.stages.len();
        let first = match is_first {
            true => memory.past.stage.min(count.saturating_sub(1)),
            false => count.saturating_sub(1),
        };
        for (at, paths) in order.stages.iter().enumerate().skip(first) {
            let is_last = at + 1 == count;
            tell(Step::Doing(match is_first && count > 1 {
                true => Doing::Stage(at + 1, count),
                false => Doing::Copying,
            }));
            let own = found.iter().filter(|f| f.host == order.host);
            let parent = own.max_by_key(|f| f.time).map(|f| f.id.clone());
            let backup = Backup {
                host: &order.host,
                paths,
                exclude: &order.exclude,
                parent: parent.as_deref(),
                is_partial: !is_last,
                is_forced,
                folder: &self.folder,
            };
            let summary = self.store(repo, &backup, &found, stop, tell)?;
            // What is in the list has the time that everybody sees.
            found = engine.snapshots(repo, stop)?;
            self.remember(order, memory, &found);
            memory.size = summary.bytes;
            memory.unread = summary.unread;
            memory.trouble.clear();
            for (path, why) in summary.errors.iter().take(5) {
                tracing::debug!("can't read {path}: {why}");
            }
            let past = &mut memory.past;
            past.stage = at + 1;
            past.failures = 0;
            past.last_try = now();
            if is_last {
                past.is_whole = true;
                past.last_good = now();
                past.count += 1;
                past.warned = 0;
            }
            tell(Step::Memory(Box::new(memory.clone())));
        }
        if let Some(sealed) = &order.sealed {
            self.put_sealed(order, sealed);
        }
        self.care(order, reached, memory, stop, tell)
    }

    /// If the space is used up, the oldest ones go, as long as there are enough others.
    fn store(
        &self,
        repo: &Repo,
        backup: &Backup,
        found: &[Found],
        stop: &Stop,
        tell: &(dyn Fn(Step) + Sync),
    ) -> Result<crate::engine::Summary> {
        let mut all = snapshots_of(found, backup.host);
        let mut said: Option<Instant> = None;
        loop {
            let result = self.engine.backup(repo, backup, stop, |now| {
                if said.is_none_or(|s| s.elapsed() > OFTEN) {
                    said = Some(Instant::now());
                    tell(Step::Progress(now));
                }
            });
            // At a store, what is deleted takes space for 30 more days, so that would help nobody.
            let is_disk = matches!(repo.at, Where::Folder(_));
            let oldest = keep::oldest(&all, now().cast_signed());
            match (result, oldest) {
                (Err(Trouble::Full), Some(oldest)) if is_disk => {
                    tell(Step::Doing(Doing::Cleaning));
                    self.engine.unlock(repo, stop)?;
                    self.engine
                        .forget(repo, std::slice::from_ref(&oldest), stop)?;
                    self.engine.prune(repo, true, stop)?;
                    all.retain(|s| s.id != oldest);
                    tell(Step::Doing(Doing::Copying));
                }
                (result, _) => return Ok(result?),
            }
        }
    }

    /// Those that should be there and aren't. We remove some ourselves, but then we don't remember them any more.
    fn compare(&self, order: &Order, memory: &mut Memory, found: &[Found]) {
        let is_there = |id: &String| found.iter().any(|f| f.id == *id);
        let lost = memory.snapshots.keys().filter(|id| !is_there(id)).count();
        if lost > 0 {
            tracing::warn!("{lost} snapshots are missing at {}", order.place.id);
            memory.lost += lost as u64;
        }
        self.remember(order, memory, found);
    }

    fn remember(&self, order: &Order, memory: &mut Memory, found: &[Found]) {
        let own = found.iter().filter(|f| f.host == order.host);
        memory.snapshots = own.map(|f| (f.id.clone(), f.time)).collect();
    }

    /// If the store has found damaged files, save what is left. Returns whether all files have to be read again.
    fn repair(&self, order: &Order, reached: &Reached, stop: &Stop) -> Result<bool> {
        if order.place.kind != Kind::Device {
            return Ok(false);
        }
        let info = self.info(&order.place.device)?;
        if info.damaged.is_empty() {
            return Ok(false);
        }
        tracing::warn!(
            "{} files at {} are damaged",
            info.damaged.len(),
            order.place.id
        );
        let packs = info.damaged.iter().filter_map(|d| d.strip_prefix("data/"));
        let packs: Vec<String> = packs.map(str::to_owned).collect();
        self.engine.repair(&reached.repo, &packs, stop)?;
        Ok(true)
    }

    /// Put the sealed password next to the backup, so that a new computer of the same account can open it.
    fn put_sealed(&self, order: &Order, sealed: &str) {
        let place = &order.place;
        let result = match self.folder_of(place) {
            // restic ignores files that it doesn't know. Beside it, there could be other files of people.
            Some(folder) => {
                byo_kit::files::store(&folder.join(SEALED), sealed).map_err(Problem::from)
            }
            None => self.keep_sealed(&place.device, sealed),
        };
        if let Err(e) = result {
            tracing::warn!(
                "can't put the sealed password to {}: {}",
                place.id,
                e.text(&place.name)
            );
        }
    }

    /// Forget, free space, and make sure that all is well. What can't be done now is due again the next time.
    fn care(
        &self,
        order: &Order,
        reached: &Reached,
        memory: &mut Memory,
        stop: &Stop,
        tell: &(dyn Fn(Step) + Sync),
    ) -> Result {
        let (engine, repo) = (&self.engine, &reached.repo);
        for care in plan::care(&order.now, &memory.past) {
            tell(Step::Doing(match care {
                Care::Forget | Care::Prune => Doing::Cleaning,
                Care::Check | Care::Read | Care::Test => Doing::Checking,
            }));
            let result: Result = match care {
                Care::Forget => (|| {
                    let found = engine.snapshots(repo, stop)?;
                    let own = snapshots_of(&found, &order.host);
                    let gone = keep::forget(&own, now().cast_signed());
                    engine.forget(repo, &gone, stop)?;
                    memory.snapshots.retain(|id, _| !gone.contains(id));
                    Ok(())
                })(),
                Care::Prune => engine.prune(repo, false, stop).map_err(Problem::from),
                Care::Check => engine.check(repo, false, stop).map_err(Problem::from),
                Care::Read => engine.check(repo, true, stop).map_err(Problem::from),
                Care::Test => self.test(order, reached, memory, stop),
            };
            match result {
                Ok(()) => {}
                // The backup itself is there.
                Err(Problem::Engine(Trouble::Stopped)) => return Ok(()),
                Err(problem) if reached.explain(problem.clone()).can_pass() => return Ok(()),
                Err(problem) => {
                    let is_check = matches!(care, Care::Check | Care::Read);
                    let is_unclear = matches!(problem, Problem::Engine(Trouble::Failed(_)));
                    if (is_check && is_unclear) || problem == Problem::Damaged {
                        memory.is_damaged = true;
                        // It is looked at again tomorrow, and not each hour, as that takes long.
                        memory.past.checked = now().saturating_sub(6 * plan::DAY);
                        memory.past.read = memory.past.count;
                        memory.past.tested = now();
                        return Err(Problem::Damaged);
                    }
                    return Err(problem);
                }
            }
            let (past, now) = (&mut memory.past, now());
            match care {
                Care::Forget => past.forgotten = now,
                Care::Prune => past.pruned = now,
                Care::Check => {
                    past.checked = now;
                    memory.is_damaged = false;
                }
                Care::Read => past.read = past.count,
                Care::Test => past.tested = now,
            }
            tell(Step::Memory(Box::new(memory.clone())));
        }
        match memory.is_damaged {
            true => Err(Problem::Damaged),
            false => Ok(()),
        }
    }

    /// Restore a few files and compare them with those here.
    fn test(&self, order: &Order, reached: &Reached, memory: &Memory, stop: &Stop) -> Result {
        let newest = memory.snapshots.iter().max_by_key(|(_, time)| **time);
        let (Some((snapshot, time)), Some(paths)) = (newest, order.stages.last()) else {
            return Ok(());
        };
        let repo = Repo {
            is_fresh: true,
            ..reached.repo.clone()
        };
        let folder = self.folder.join("test");
        for path in some_files(paths, *time) {
            let _ = fs::remove_dir_all(&folder);
            folders::keep_private(&folder)?;
            let same = self.compare_file(&repo, snapshot, &path, &folder, stop);
            let _ = fs::remove_dir_all(&folder);
            if !same? {
                tracing::error!("a file in {} isn't what it was", order.place.id);
                return Err(Problem::Damaged);
            }
        }
        Ok(())
    }

    fn compare_file(
        &self,
        repo: &Repo,
        snapshot: &str,
        path: &Path,
        folder: &Path,
        stop: &Stop,
    ) -> Result<bool> {
        let above = path.parent().and_then(Path::to_str);
        let (Some(above), Some(name)) = (above, path.file_name().and_then(|n| n.to_str())) else {
            return Ok(true);
        };
        let nodes = match self.engine.list(repo, snapshot, above, stop) {
            // It is left out.
            Err(Trouble::Gone) => return Ok(true),
            nodes => nodes?,
        };
        let Some(node) = nodes.iter().find(|n| n.name() == name) else {
            return Ok(true);
        };
        self.engine
            .restore(repo, (snapshot, above, name), folder, stop, |_| ())?;
        let there = fs::read(folder.join(name))?;
        let here = fs::read(path);
        // Only if nobody has changed it since
        let is_same =
            fs::metadata(path).is_ok_and(|m| m.len() == node.size && m.mtime() == node.time);
        Ok(!is_same || here.is_ok_and(|here| here == there))
    }

    // -- Looking into it ----------------------------------------------------------------------

    pub fn snapshots(&self, place: &Place, password: &Password, stop: &Stop) -> Result<Vec<Found>> {
        self.with(place, password, stop, |r| {
            Ok(self.engine.snapshots(&r.repo, stop)?)
        })
    }

    pub fn list(
        &self,
        (place, password): (&Place, &Password),
        snapshot: &str,
        folder: &str,
        stop: &Stop,
    ) -> Result<Vec<Node>> {
        self.with(place, password, stop, |r| {
            Ok(self.engine.list(&r.repo, snapshot, folder, stop)?)
        })
    }

    pub fn search(
        &self,
        (place, password): (&Place, &Password),
        host: &str,
        pattern: &str,
        stop: &Stop,
    ) -> Result<Vec<(String, Vec<Node>)>> {
        self.with(place, password, stop, |r| {
            Ok(self.engine.search(&r.repo, host, pattern, stop)?)
        })
    }

    /// Restore one thing into an empty folder.
    pub fn restore(
        &self,
        (place, password): (&Place, &Password),
        from: (&str, &str, &str),
        to: &Path,
        stop: &Stop,
        progress: impl FnMut(Progress),
    ) -> Result<Restored> {
        self.with(place, password, stop, |r| {
            Ok(self.engine.restore(&r.repo, from, to, stop, progress)?)
        })
    }

    /// The sealed password that is next to a repository on a disk
    pub fn sealed_here(&self, place: &Place) -> Option<String> {
        use std::io::Read as _;
        let mut text = String::new();
        let file = fs::File::open(self.folder_of(place)?.join(SEALED)).ok()?;
        file.take(hosting::LONGEST_SEALED as u64 + 1)
            .read_to_string(&mut text)
            .ok()?;
        hosting::is_sealed(&text).then_some(text)
    }

    /// How much space is free, and how much there is
    pub fn space(&self, place: &Place) -> Option<(u64, u64)> {
        crate::store::shelf::space(&self.folder_of(place)?)
    }

    /// Whether a password opens what is at a place
    pub fn opens(&self, place: &Place, password: &Password) -> bool {
        self.id(place, password, &unstoppable()).is_ok()
    }
}

/// The sealed password in the folder of a repository
const SEALED: &str = "byo-password.sealed";

/// Files that were there before a time, by chance
fn some_files(paths: &[PathBuf], before: i64) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    let chance = |most: usize| {
        let mut number = [0; 8];
        let _ = getrandom::fill(&mut number);
        (u64::from_le_bytes(number) % most.max(1) as u64) as usize
    };
    for _ in 0..200 {
        let Some(mut path) = paths.get(chance(paths.len())).cloned() else {
            break;
        };
        for _ in 0..32 {
            let entries = fs::read_dir(&path).into_iter().flatten().flatten();
            let entries: Vec<_> = entries.take(10_000).collect();
            let Some(entry) = entries.get(chance(entries.len())) else {
                break;
            };
            let Ok(about) = entry.metadata() else {
                break;
            };
            path = entry.path();
            if about.is_dir() {
                continue;
            }
            let is_fine = about.is_file() && about.len() <= LARGEST_TEST && about.mtime() < before;
            if is_fine && !found.contains(&path) {
                found.push(path);
            }
            break;
        }
        if found.len() >= TESTS {
            break;
        }
    }
    found
}

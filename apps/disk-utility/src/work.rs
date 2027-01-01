//! Doing something with a disk, in threads of their own. This is the same for all systems: finding the disk again, unmounting what is
//! on it, looking a second time, and only then changing something.

use std::collections::HashMap;
use std::fmt;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use byo_kit::formats;
use byo_kit::{tr, tr_now, trc, trn};

use crate::guard::{self, CHANGED, What};
use crate::image;
use crate::model::{Abilities, Disk, Format, Lock, Scheme, Volume};
use crate::plan::{Change, Plan};

/// Something that nobody should find in a log
#[derive(Clone, PartialEq)]
pub struct Secret(pub String);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("Secret")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    Mount,
    Unmount,
    Unlock(Secret),
    Eject,
    Check,
    Repair,
    Rename(String),
    /// All of the disk with a new partition map, or one volume without that
    Erase {
        scheme: Option<Scheme>,
        format: &'static Format,
        name: String,
    },
    Partition(Vec<Change>),
    SaveImage(PathBuf),
    Restore(PathBuf),
}

impl Act {
    pub fn what(&self) -> What {
        match self {
            Self::Mount => What::Mount,
            Self::Unmount => What::Unmount,
            Self::Unlock(_) => What::Unlock,
            Self::Eject => What::Eject,
            Self::Check => What::Check,
            Self::Repair => What::Repair,
            Self::Rename(_) => What::Rename,
            Self::Erase { .. } => What::Erase,
            Self::Partition(_) => What::Partition,
            Self::SaveImage(_) => What::SaveImage,
            Self::Restore(_) => What::Restore,
        }
    }

    /// Whether it can be stopped on the way
    pub fn can_stop(&self) -> bool {
        matches!(self, Self::SaveImage(_) | Self::Restore(_))
    }

    /// Whether it is worth a task
    pub fn is_long(&self) -> bool {
        matches!(
            self,
            Self::Check
                | Self::Repair
                | Self::Erase { .. }
                | Self::Partition(_)
                | Self::SaveImage(_)
                | Self::Restore(_)
        )
    }
}

/// What to do, and with which disk, as someone has seen it when they said so
#[derive(Debug, Clone, PartialEq)]
pub struct Op {
    pub disk: Disk,
    /// All of the disk without one
    pub volume: Option<String>,
    pub act: Act,
}

impl Op {
    pub fn target(&self) -> Option<&Volume> {
        self.disk.volume(self.volume.as_deref()?)
    }

    pub fn title(&self) -> &str {
        self.target().map_or(self.disk.title(), Volume::title)
    }
}

#[derive(Debug, PartialEq)]
pub enum Wish {
    Look,
    Do(u64, Box<Op>),
    /// Open an image.
    Attach(u64, PathBuf),
    Stop(u64),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Trouble {
    /// What does the work isn't installed.
    Missing,
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /// After checking or repairing
    Healthy,
    Damaged,
    Stopped,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Said {
    Disks(Result<(Vec<Disk>, Abilities), Trouble>),
    /// What it is at now
    Step(u64, String),
    /// How many bytes of how many
    Copied(u64, u64, u64),
    Ended(u64, Result<Outcome, String>),
}

/// Whom to tell how far something is
pub struct Tell {
    id: u64,
    say: Box<dyn Fn(Said) + Send>,
    stop: Arc<AtomicBool>,
}

impl Tell {
    fn step(&self, text: &str) {
        (self.say)(Said::Step(self.id, text.to_owned()));
    }

    pub fn copied(&self, done: u64, total: u64) {
        (self.say)(Said::Copied(self.id, done, total));
    }

    pub fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// A device that an image goes to
pub trait Sink: Write + Send {
    /// Everything has to be there now.
    fn finish(self: Box<Self>) -> Result<(), String>;
}

type Result0 = Result<(), String>;

/// What each system does in its own way. All of these wait until it is done.
pub trait System: Send + Sync {
    fn list(&self) -> Result<(Vec<Disk>, Abilities), Trouble>;
    /// Call something whenever a disk may have changed. Returns whether it does.
    fn watch(&self, tell: Box<dyn Fn() + Send>) -> bool;
    /// The program ends.
    fn end(&self) {}

    fn mount(&self, volume: &Volume) -> Result0;
    fn unmount(&self, volume: &Volume) -> Result0;
    fn unlock(&self, volume: &Volume, password: &Secret) -> Result0;
    fn lock(&self, volume: &Volume) -> Result0;
    fn eject(&self, disk: &Disk) -> Result0;
    /// Whether there are no errors
    fn check(&self, volume: &Volume) -> Result<bool, String>;
    /// Whether there are none any more
    fn repair(&self, volume: &Volume) -> Result<bool, String>;
    fn rename(&self, volume: &Volume, name: &str) -> Result0;
    fn erase_disk(&self, disk: &Disk, scheme: Scheme, format: &Format, name: &str) -> Result0;
    fn erase_volume(&self, disk: &Disk, volume: &Volume, format: &Format, name: &str) -> Result0;
    fn delete(&self, disk: &Disk, volume: &Volume) -> Result0;
    fn add(&self, disk: &Disk, offset: u64, size: u64, format: &Format, name: &str) -> Result0;
    fn resize(&self, disk: &Disk, volume: &Volume, size: u64) -> Result0;
    /// The bytes of a disk or partition
    fn read(&self, disk: &Disk, volume: Option<&Volume>) -> Result<Box<dyn Read + Send>, String>;
    fn write(&self, disk: &Disk, volume: Option<&Volume>) -> Result<Box<dyn Sink>, String>;
    /// Make a disk of an image, and return the device.
    fn attach(&self, path: &Path) -> Result<String, String>;
}

// -- Threads -------------------------------------------------------------------

/// How long to wait after something has changed, as there is a lot of news at once then
const QUIET: Duration = Duration::from_millis(300);
/// How often to look if nobody says what changes, and how often anyway, for how full they are
const OFTEN: Duration = Duration::from_secs(5);
const RARELY: Duration = Duration::from_secs(30);

/// Look for disks whenever someone asks, or something has changed.
fn look(system: &dyn System, asked: &Receiver<()>, every: Duration, say: &dyn Fn(Said)) {
    loop {
        say(Said::Disks(system.list()));
        match asked.recv_timeout(every) {
            Ok(()) => {
                // What comes at once is one change, but it doesn't have to end.
                let end = Instant::now() + QUIET * 5;
                while Instant::now() < end && asked.recv_timeout(QUIET).is_ok() {}
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

/// Do what is wished for, until nobody wishes for anything any more.
pub fn run(
    system: Arc<dyn System>,
    wishes: &Receiver<Wish>,
    say: impl Fn(Said) + Send + Clone + 'static,
) {
    let (ask, asked): (Sender<()>, _) = channel();
    let tell = ask.clone();
    let is_told = system.watch(Box::new(move || {
        // Whoever looks for disks ends with the program.
        let _ = tell.send(());
    }));
    let (of_list, says) = (Arc::clone(&system), say.clone());
    let every = if is_told { RARELY } else { OFTEN };
    std::thread::spawn(move || look(&*of_list, &asked, every, &says));
    let stops: Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>> = Arc::default();
    let start = |id: u64, work: Box<dyn FnOnce(&dyn System, &Tell) -> Answer + Send>| {
        let stop = Arc::new(AtomicBool::new(false));
        let tell = Tell {
            id,
            say: Box::new(say.clone()),
            stop: Arc::clone(&stop),
        };
        stops
            .lock()
            .expect("nobody panics with it")
            .insert(id, stop);
        let (system, ask) = (Arc::clone(&system), ask.clone());
        let (say, stops) = (say.clone(), Arc::clone(&stops));
        std::thread::spawn(move || {
            let result = work(&*system, &tell);
            stops.lock().expect("nobody panics with it").remove(&id);
            say(Said::Ended(id, result));
            let _ = ask.send(());
        });
    };
    for wish in wishes {
        match wish {
            Wish::Look => {
                let _ = ask.send(());
            }
            Wish::Do(id, op) => start(id, Box::new(move |system, tell| perform(system, &op, tell))),
            Wish::Attach(id, path) => {
                start(
                    id,
                    Box::new(move |system, tell| attach(system, &path, tell)),
                );
            }
            Wish::Stop(id) => {
                if let Some(stop) = stops.lock().expect("nobody panics with it").get(&id) {
                    stop.store(true, Ordering::Relaxed);
                }
            }
        }
    }
    system.end();
}

// -- What is done --------------------------------------------------------------

type Answer = Result<Outcome, String>;

fn list(system: &dyn System) -> Result<(Vec<Disk>, Abilities), String> {
    system.list().map_err(|trouble| match trouble {
        Trouble::Missing => tr!("The service that manages disks isn’t installed.").to_owned(),
        Trouble::Failed(why) => why,
    })
}

/// The disk as it is now, if it still is the one that was meant, and if it may be done
fn find(system: &dyn System, op: &Op) -> Result<(Disk, Option<Volume>, Abilities), String> {
    let (disks, can) = list(system)?;
    let (disk, volume) = guard::find(&op.disk, op.volume.as_deref(), &disks)?;
    guard::may(op.act.what(), disk, volume, &can)?;
    Ok((disk.clone(), volume.cloned(), can))
}

/// Unmount and lock these. Nothing is forced: if someone has a file open there, it ends here, and those before it are
/// mounted again.
fn release<'a>(
    system: &dyn System,
    disk: &Disk,
    volumes: impl IntoIterator<Item = &'a Volume>,
    tell: &Tell,
) -> Result<Vec<String>, String> {
    let volumes: Vec<&Volume> = volumes.into_iter().collect();
    let mut were_mounted = Vec::new();
    let mut release = || {
        for volume in volumes.iter().filter(|v| v.is_mounted()) {
            tell.step(&tr!("Unmounting “{name}”", name = volume.title()));
            system.unmount(volume)?;
            were_mounted.push(volume.id.clone());
        }
        // Opening these again takes a password, so this comes last.
        let mut open = volumes.iter().filter(|v| v.lock == Lock::Unlocked);
        open.try_for_each(|v| system.lock(v))
    };
    match release() {
        Ok(()) => Ok(were_mounted),
        Err(why) => {
            mount_again(system, disk, Some(&were_mounted));
            Err(why)
        }
    }
}

/// Release what is on it, and look at the disk again. Also returns what was mounted before.
fn take(
    system: &dyn System,
    op: &Op,
    disk: &Disk,
    volumes: Vec<&Volume>,
    tell: &Tell,
) -> Result<(Disk, Option<Volume>, Vec<String>), String> {
    let mounted = release(system, disk, volumes, tell)?;
    let found = find(system, op).and_then(|(disk, volume, _)| {
        check_released(&disk, volume.as_ref())?;
        Ok((disk, volume))
    });
    match found {
        Ok((disk, volume)) => Ok((disk, volume, mounted)),
        Err(why) => {
            mount_again(system, disk, Some(&mounted));
            Err(why)
        }
    }
}

fn check_released(disk: &Disk, volume: Option<&Volume>) -> Result0 {
    let all = guard::inside(disk, volume);
    let used = all
        .into_iter()
        .find(|v| v.is_mounted() || v.lock == Lock::Unlocked);
    match used {
        Some(used) => Err(tr!(
            "“{name}” is still in use. Quit apps that use it, then try again.",
            name = used.title()
        )),
        None => Ok(()),
    }
}

/// Mount them again, or everything on it. If that doesn't work, people see it, and can do it themselves.
fn mount_again(system: &dyn System, disk: &Disk, only: Option<&[String]>) {
    let Ok((disks, _)) = list(system) else {
        return;
    };
    let Some(disk) = disks.iter().find(|d| d.is_same_drive(disk)) else {
        return;
    };
    for volume in &disk.volumes {
        let is_wanted = match only {
            Some(only) => only.contains(&volume.id),
            None => !volume.is_minor,
        };
        let can = volume.can_mount && !volume.is_mounted() && volume.lock != Lock::Locked;
        if is_wanted
            && can
            && let Err(e) = system.mount(volume)
        {
            tracing::warn!("can't mount {}: {e}", volume.device);
        }
    }
}

pub fn perform(system: &dyn System, op: &Op, tell: &Tell) -> Answer {
    let (disk, volume, can) = find(system, op)?;
    let done = |()| Outcome::Done;
    let one = || volume.as_ref().ok_or_else(|| tr_now!(CHANGED).to_owned());
    let all = guard::inside(&disk, volume.as_ref());
    match &op.act {
        Act::Mount => system.mount(one()?).map(done),
        Act::Unmount => system.unmount(one()?).map(done),
        Act::Unlock(password) => {
            system.unlock(one()?, password)?;
            mount_again(system, &disk, Some(&[one()?.id.clone()]));
            Ok(Outcome::Done)
        }
        Act::Rename(name) => system.rename(one()?, name).map(done),
        Act::Eject => {
            let (disk, _, mounted) = take(system, op, &disk, all, tell)?;
            let result = system.eject(&disk);
            if result.is_err() {
                mount_again(system, &disk, Some(&mounted));
            }
            result.map(done)
        }
        Act::Check | Act::Repair => {
            let is_check = op.act == Act::Check;
            let mounted = match is_check && can.is_live {
                true => Vec::new(),
                false => unmount_only(system, &disk, one()?, tell)?,
            };
            let found = find(system, op)
                .and_then(|(_, volume, _)| volume.ok_or(tr_now!(CHANGED).to_owned()));
            let result = found.and_then(|volume| match is_check {
                true => {
                    tell.step(tr!("Checking the file system"));
                    system.check(&volume)
                }
                false => {
                    tell.step(tr!("Repairing the file system"));
                    system.repair(&volume)
                }
            });
            mount_again(system, &disk, Some(&mounted));
            Ok(match result? {
                true => Outcome::Healthy,
                false => Outcome::Damaged,
            })
        }
        Act::Erase {
            scheme,
            format,
            name,
        } => {
            let (disk, volume, _) = take(system, op, &disk, all, tell)?;
            tell.step(tr!("Erasing"));
            match (&volume, scheme) {
                (Some(volume), _) => system.erase_volume(&disk, volume, format, name)?,
                (None, Some(scheme)) => system.erase_disk(&disk, *scheme, format, name)?,
                (None, None) => return Err(tr_now!(CHANGED).to_owned()),
            }
            mount_again(system, &disk, None);
            Ok(Outcome::Done)
        }
        Act::Partition(changes) => partition(system, op, changes, &can, tell),
        Act::SaveImage(path) => {
            image::check_place(path, &disk)?;
            let (disk, volume, mounted) = take(system, op, &disk, all, tell)?;
            let size = volume.as_ref().map_or(disk.size, |v| v.size);
            let result = system.read(&disk, volume.as_ref()).and_then(|mut from| {
                // Translators: What is being done: the disk is being read
                tell.step(trc!("state", "Reading"));
                image::save(&mut *from, path, size, tell)
            });
            mount_again(system, &disk, Some(&mounted));
            result
        }
        Act::Restore(path) => {
            image::check_place(path, &disk)?;
            let (mut file, size) = image::open(path)?;
            let space = volume.as_ref().map_or(disk.size, |v| v.size);
            if size > space {
                return Err(tr!(
                    "The image is {size}, which is larger than “{name}” ({space}).",
                    size = formats::bytes(size),
                    name = op.title(),
                    space = formats::bytes(space)
                ));
            }
            let (disk, volume, _) = take(system, op, &disk, all, tell)?;
            // Translators: What is being done: the disk is being written
            tell.step(trc!("state", "Writing"));
            let mut to = system.write(&disk, volume.as_ref())?;
            if !image::copy(&mut file, &mut *to, size, tell)? {
                return Ok(Outcome::Stopped);
            }
            tell.step(tr!("Finishing"));
            to.finish().map(done)
        }
    }
}

/// What is encrypted stays unlocked, as that is where the file system is.
fn unmount_only(
    system: &dyn System,
    disk: &Disk,
    volume: &Volume,
    tell: &Tell,
) -> Result<Vec<String>, String> {
    let mut only = volume.clone();
    only.lock = Lock::None;
    release(system, disk, [&only], tell)
}

/// Do one after the other. Before each, the disk is looked at again, as the one before has changed it.
fn partition(
    system: &dyn System,
    op: &Op,
    changes: &[Change],
    can: &Abilities,
    tell: &Tell,
) -> Answer {
    let mut mounted = Vec::new();
    // All of them have to be possible before the first is done.
    let (disk, ..) = find(system, op)?;
    Plan::again(disk.clone(), changes)?;
    let mut now = disk;
    let mut result = Ok(Outcome::Done);
    for (i, change) in changes.iter().enumerate() {
        tell.step(&crate::words::doing(change));
        match step(system, &now, change, can, &mut mounted, tell) {
            Ok(next) => now = next,
            Err(why) if i == 0 => {
                result = Err(why);
                break;
            }
            Err(why) => {
                let done = trn!(
                    "Only {done} of {count} change was made.",
                    "Only {done} of {count} changes were made.",
                    changes.len(),
                    done = i
                );
                result = Err(format!("{done} {why}"));
                break;
            }
        }
    }
    mount_again(system, &now, Some(&mounted));
    result
}

/// Returns the disk after that.
fn step(
    system: &dyn System,
    seen: &Disk,
    change: &Change,
    can: &Abilities,
    mounted: &mut Vec<String>,
    tell: &Tell,
) -> Result<Disk, String> {
    let look = || -> Result<Disk, String> {
        let (disks, _) = list(system)?;
        let (disk, _) = guard::find(seen, None, &disks)?;
        Plan::again(disk.clone(), std::slice::from_ref(change))?;
        Ok(disk.clone())
    };
    let disk = look()?;
    match change {
        Change::Delete { id, .. } => {
            let volume = disk.volume(id).ok_or(tr_now!(CHANGED))?;
            release(system, &disk, guard::inside(&disk, Some(volume)), tell)?;
            let disk = look()?;
            let volume = disk.volume(id).ok_or(tr_now!(CHANGED))?;
            check_released(&disk, Some(volume))?;
            system.delete(&disk, volume)?;
        }
        Change::Add {
            offset,
            size,
            format,
            name,
        } => system.add(&disk, *offset, *size, format, name)?,
        Change::Resize { id, to, .. } => {
            let volume = disk.volume(id).ok_or(tr_now!(CHANGED))?;
            if !can.is_live {
                // Once it isn't mounted any more, nobody knows how much is in it, so this was checked before.
                mounted.extend(release(system, &disk, [volume], tell)?);
                let (disks, _) = list(system)?;
                let (disk, volume) = guard::find(seen, Some(id), &disks)?;
                check_released(disk, volume)?;
            }
            system.resize(&disk, volume, *to)?;
        }
    }
    let (disks, _) = list(system)?;
    let disk = disks.into_iter().find(|d| d.is_same_drive(seen));
    disk.ok_or_else(|| tr!("The disk was disconnected.").to_owned())
}

/// Make a disk of an image, and mount what is in it.
fn attach(system: &dyn System, path: &Path, tell: &Tell) -> Answer {
    // Translators: A step that is being done: a disk image is opened
    tell.step(tr!("Opening"));
    let device = system.attach(path)?;
    // The system may need a moment to find out what is in it.
    for _ in 0..20 {
        let (disks, _) = list(system)?;
        if let Some(disk) = disks.iter().find(|d| d.device == device)
            && !disk.volumes.is_empty()
        {
            mount_again(system, disk, None);
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(Outcome::Done)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::model::tests::disk;
    use crate::model::{GIB, format_of};

    /// A system that only exists here
    #[derive(Default)]
    struct Fake {
        disks: Mutex<Vec<Disk>>,
        log: Mutex<Vec<String>>,
        /// What happens to the disk while it is being unmounted
        swaps: bool,
        is_busy: bool,
        /// Someone uses this volume.
        used: &'static str,
    }

    impl Fake {
        fn new(disk: Disk) -> Self {
            Self {
                disks: Mutex::new(vec![disk]),
                ..Self::default()
            }
        }

        fn log(&self, what: String) -> Result0 {
            self.log.lock().unwrap().push(what);
            Ok(())
        }

        fn change(&self, id: &str, f: impl FnOnce(&mut Volume)) {
            let mut disks = self.disks.lock().unwrap();
            let mut all = disks[0].volumes.iter_mut();
            f(all.find(|v| v.id == id).unwrap());
        }

        fn took(&self) -> Vec<String> {
            std::mem::take(&mut *self.log.lock().unwrap())
        }
    }

    impl System for Fake {
        fn list(&self) -> Result<(Vec<Disk>, Abilities), Trouble> {
            Ok((self.disks.lock().unwrap().clone(), Abilities::default()))
        }
        fn watch(&self, _: Box<dyn Fn() + Send>) -> bool {
            false
        }
        fn mount(&self, volume: &Volume) -> Result0 {
            self.change(&volume.id, |v| v.mounts.push("/mnt".into()));
            self.log(format!("mount {}", volume.id))
        }
        fn unmount(&self, volume: &Volume) -> Result0 {
            if self.is_busy || self.used == volume.id {
                return Err("busy".into());
            }
            self.change(&volume.id, |v| v.mounts.clear());
            if self.swaps {
                self.disks.lock().unwrap()[0].serial = "another".into();
            }
            self.log(format!("unmount {}", volume.id))
        }
        fn unlock(&self, volume: &Volume, _: &Secret) -> Result0 {
            self.change(&volume.id, |v| v.lock = Lock::Unlocked);
            self.log(format!("unlock {}", volume.id))
        }
        fn lock(&self, volume: &Volume) -> Result0 {
            self.change(&volume.id, |v| v.lock = Lock::Locked);
            self.log(format!("lock {}", volume.id))
        }
        fn eject(&self, disk: &Disk) -> Result0 {
            self.log(format!("eject {}", disk.id))
        }
        fn check(&self, volume: &Volume) -> Result<bool, String> {
            assert!(!volume.is_mounted());
            self.log(format!("check {}", volume.id)).map(|()| false)
        }
        fn repair(&self, volume: &Volume) -> Result<bool, String> {
            self.log(format!("repair {}", volume.id)).map(|()| true)
        }
        fn rename(&self, volume: &Volume, name: &str) -> Result0 {
            self.log(format!("rename {} {name}", volume.id))
        }
        fn erase_disk(&self, disk: &Disk, scheme: Scheme, format: &Format, _: &str) -> Result0 {
            let (scheme, format) = (scheme.name(), format.name);
            self.log(format!("erase {} {scheme} {format}", disk.id))
        }
        fn erase_volume(&self, _: &Disk, volume: &Volume, format: &Format, _: &str) -> Result0 {
            self.log(format!("erase {} {}", volume.id, format.name))
        }
        fn delete(&self, _: &Disk, volume: &Volume) -> Result0 {
            let mut disks = self.disks.lock().unwrap();
            disks[0].volumes.retain(|v| v.id != volume.id);
            self.log(format!("delete {}", volume.id))
        }
        fn add(&self, disk: &Disk, offset: u64, size: u64, format: &Format, _: &str) -> Result0 {
            let id = format!("{}-{}", disk.id, offset / GIB);
            let mut volume = crate::model::tests::volume(&id, 0, size / GIB);
            volume.offset = offset;
            self.disks.lock().unwrap()[0].volumes.push(volume);
            self.log(format!("add {id} {}", format.name))
        }
        fn resize(&self, _: &Disk, volume: &Volume, size: u64) -> Result0 {
            self.change(&volume.id, |v| v.size = size);
            self.log(format!("resize {} {}", volume.id, size / GIB))
        }
        fn read(&self, _: &Disk, _: Option<&Volume>) -> Result<Box<dyn Read + Send>, String> {
            Err("no".into())
        }
        fn write(&self, _: &Disk, _: Option<&Volume>) -> Result<Box<dyn Sink>, String> {
            Err("no".into())
        }
        fn attach(&self, _: &Path) -> Result<String, String> {
            Err("no".into())
        }
    }

    pub fn quiet() -> Tell {
        Tell {
            id: 0,
            say: Box::new(|_| ()),
            stop: Arc::default(),
        }
    }

    fn mounted() -> Disk {
        let mut disk = disk();
        disk.volumes[1].mounts.push("/media/one".into());
        disk
    }

    fn op(disk: Disk, volume: Option<&str>, act: Act) -> Op {
        Op {
            disk,
            volume: volume.map(str::to_owned),
            act,
        }
    }

    fn erase() -> Act {
        Act::Erase {
            scheme: Some(Scheme::Gpt),
            format: format_of("ext4").unwrap(),
            name: "New".into(),
        }
    }

    #[test]
    fn erasing_unmounts_first() {
        let fake = Fake::new(mounted());
        let result = perform(&fake, &op(mounted(), None, erase()), &quiet());
        assert_eq!(result, Ok(Outcome::Done));
        assert_eq!(fake.took()[..2], ["unmount b1", "erase b gpt ext4"]);
    }

    #[test]
    fn what_is_unmounted_for_nothing_comes_back() {
        let mut disk = mounted();
        disk.volumes[0].mounts.push("/media/zero".into());
        disk.volumes[0].can_mount = true;
        disk.volumes[1].can_mount = true;
        let all: Vec<String> = disk.volumes.iter().map(|v| v.id.clone()).collect();
        let mut fake = Fake::new(disk.clone());
        fake.used = "b1";
        assert_eq!(all[1], fake.used);
        let result = perform(&fake, &op(disk, None, erase()), &quiet());
        assert_eq!(result, Err("busy".into()));
        let first = &all[0];
        assert_eq!(
            fake.took(),
            [format!("unmount {first}"), format!("mount {first}")]
        );
    }

    #[test]
    fn nothing_happens_to_another_disk() {
        // It was replaced before,
        let mut other = mounted();
        other.serial = "another".into();
        let fake = Fake::new(other);
        let result = perform(&fake, &op(mounted(), None, erase()), &quiet());
        assert_eq!(result, Err(CHANGED.into()));
        assert!(fake.took().is_empty());
        // or in the last moment,
        let mut fake = Fake::new(mounted());
        fake.swaps = true;
        let result = perform(&fake, &op(mounted(), None, erase()), &quiet());
        assert_eq!(result, Err(CHANGED.into()));
        assert_eq!(fake.took(), ["unmount b1"]);
        // or something else is on it,
        let mut changed = mounted();
        changed.volumes[0].content_uuid = "new".into();
        let fake = Fake::new(changed);
        assert!(perform(&fake, &op(mounted(), Some("b2"), erase()), &quiet()).is_err());
        assert!(fake.took().is_empty());
        // or it is in use.
        let mut fake = Fake::new(mounted());
        fake.is_busy = true;
        let result = perform(&fake, &op(mounted(), None, erase()), &quiet());
        assert_eq!(result, Err("busy".into()));
        assert!(fake.took().is_empty());
    }

    #[test]
    fn the_system_is_never_erased() {
        // Whoever asks can be wrong about it.
        let mut system = mounted();
        system.is_system = true;
        system.volumes[1].is_system = true;
        let fake = Fake::new(system);
        for volume in [None, Some("b1")] {
            for act in [erase(), Act::Restore("/nowhere".into())] {
                assert!(perform(&fake, &op(mounted(), volume, act), &quiet()).is_err());
            }
        }
        let delete = Change::Delete {
            id: "b1".into(),
            name: String::new(),
            size: 0,
        };
        let act = Act::Partition(vec![delete]);
        assert!(perform(&fake, &op(mounted(), None, act), &quiet()).is_err());
        assert!(fake.took().is_empty());
    }

    #[test]
    fn checking_mounts_again() {
        let fake = Fake::new(mounted());
        let result = perform(&fake, &op(mounted(), Some("b1"), Act::Check), &quiet());
        assert_eq!(result, Ok(Outcome::Damaged));
        assert_eq!(fake.took(), ["unmount b1", "check b1", "mount b1"]);
    }

    #[test]
    fn a_plan() {
        let mut plan = Plan::new(mounted());
        let ext4 = format_of("ext4").unwrap();
        plan.delete("b2").unwrap();
        plan.resize("b1", 40 * GIB).unwrap();
        plan.add(51 * GIB, 10 * GIB, ext4, "").unwrap();
        let fake = Fake::new(mounted());
        let act = Act::Partition(plan.changes.clone());
        let result = perform(&fake, &op(mounted(), None, act), &quiet());
        assert_eq!(result, Ok(Outcome::Done));
        let all = [
            "delete b2",
            "unmount b1",
            "resize b1 40",
            "add b-51 ext4",
            "mount b1",
        ];
        assert_eq!(fake.took(), all);
    }

    #[test]
    fn secrets() {
        let act = Act::Unlock(Secret("hush".into()));
        assert!(!format!("{act:?}").contains("hush"));
    }
}

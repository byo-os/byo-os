//! Copying, moving and deleting files. This can take long, so it runs in a thread of its own.
//!
//! Nothing here ever replaces a file. What would have the name of another gets a number.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rustix::fs::{CWD, RenameFlags, renameat_with};
use rustix::io::Errno;

use crate::folder::home;
use crate::place::{self, names};

/// How much is copied at once, before one can stop it.
const PART: u64 = 16 << 20;

#[derive(Debug, Clone, PartialEq)]
pub enum Job {
    /// Into a folder
    Copy(Vec<PathBuf>, PathBuf),
    Move(Vec<PathBuf>, PathBuf),
    /// From one name to another: renaming, and undoing something
    Rename(Vec<(PathBuf, PathBuf)>),
    Trash(Vec<PathBuf>),
    /// For good
    Delete(Vec<PathBuf>),
    // Only sources can do the rest, see `transfer`.
    /// All that is in archives, next to them or in a folder
    Extract(Vec<PathBuf>, Option<PathBuf>),
    /// Make an archive of a kind in a folder.
    Compress(Vec<PathBuf>, PathBuf, &'static str),
    /// A new folder in another one
    Folder(PathBuf),
    /// Copies on this computer, for programs that need a path
    Fetch(Vec<PathBuf>),
}

impl Job {
    pub fn what(&self) -> &'static str {
        match self {
            Self::Copy(..) => "Copying",
            Self::Move(..) | Self::Rename(_) => "Moving",
            Self::Trash(_) | Self::Delete(_) => "Deleting",
            Self::Extract(..) => "Extracting",
            Self::Compress(..) => "Compressing",
            Self::Folder(_) => "Creating a folder",
            Self::Fetch(_) => "Copying",
        }
    }

    /// What it does, and where to, for people who look at something else
    pub fn title(&self) -> (String, String) {
        let name = place::name_of;
        let (count, first, to) = match self {
            Self::Copy(all, to) | Self::Move(all, to) => (all.len(), all.first(), Some(to)),
            Self::Rename(all) => (all.len(), all.first().map(|(from, _)| from), None),
            Self::Trash(all) | Self::Delete(all) | Self::Fetch(all) => {
                (all.len(), all.first(), None)
            }
            Self::Extract(all, to) => (all.len(), all.first(), to.as_ref()),
            Self::Compress(all, ..) => (all.len(), all.first(), None),
            Self::Folder(to) => return (self.what().to_owned(), format!("In “{}”", name(to))),
        };
        let files = match first {
            Some(first) if count == 1 => format!("“{}”", name(first)),
            _ => format!("{count} items"),
        };
        let to = to.map(|to| match *to == home() {
            true => "To Home".to_owned(),
            false => format!("To “{}”", name(to)),
        });
        (format!("{} {files}", self.what()), to.unwrap_or_default())
    }

    /// How far it is, for people. `count` is how many it has done.
    pub fn describe(&self, count: usize, size: u64) -> String {
        let what = self.what();
        let count = match count {
            0 | 1 => String::new(),
            count => format!(" {count} files"),
        };
        match size {
            0 => format!("{what}{count}…"),
            size => format!(
                "{what}{count}, {} so far…",
                crate::folder::describe_size(size)
            ),
        }
    }
}

#[derive(Debug, Default)]
pub struct Done {
    /// What there is now that wasn't there before
    pub made: Vec<PathBuf>,
    pub undo: Option<Job>,
    pub error: Option<String>,
    /// What people should know although it worked
    pub note: Option<String>,
    /// Folders of sources that aren't as they were. Those on this computer are watched.
    pub changed: Vec<PathBuf>,
    /// The copies of what `Job::Fetch` has, in the same order
    pub copies: Vec<PathBuf>,
}

/// How far something is
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Progress {
    pub text: String,
    /// In bytes. Without a `total`, nobody knows how much there is.
    pub done: u64,
    pub total: u64,
}

/// What someone wants from something that runs
#[derive(Debug, Default)]
pub struct Control {
    is_stopped: AtomicBool,
    is_paused: AtomicBool,
}

impl Control {
    pub fn stop(&self) {
        self.is_stopped.store(true, Ordering::Relaxed);
    }

    pub fn pause(&self, is_paused: bool) {
        self.is_paused.store(is_paused, Ordering::Relaxed);
    }

    /// Whether to go on. It takes as long as there is a break.
    pub fn goes_on(&self) -> bool {
        loop {
            if self.is_stopped.load(Ordering::Relaxed) {
                return false;
            }
            if !self.is_paused.load(Ordering::Relaxed) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// What is being done, and who wants to know about it.
struct Work<'a> {
    job: &'a Job,
    /// Is told how far it is now and then, and says whether to go on.
    tell: &'a mut dyn FnMut(Option<Progress>) -> bool,
    count: usize,
    size: u64,
    total: u64,
    told: Instant,
}

impl Work<'_> {
    fn step(&mut self) -> io::Result<()> {
        let is_time = self.told.elapsed() > Duration::from_millis(250);
        if is_time {
            self.told = Instant::now();
        }
        let progress = is_time.then(|| Progress {
            text: self.job.describe(self.count, self.size),
            done: self.size,
            total: self.total.max(self.size),
        });
        match (self.tell)(progress) {
            true => Ok(()),
            false => Err(io::ErrorKind::Interrupted.into()),
        }
    }

    /// Find out how much there is to copy. What can't be read is found out about later.
    fn measure(&mut self, path: &Path) -> io::Result<()> {
        self.step()?;
        let Ok(info) = fs::symlink_metadata(path) else {
            return Ok(());
        };
        if info.is_file() {
            self.total += info.len();
        } else if info.is_dir()
            && let Ok(all) = fs::read_dir(path)
        {
            for entry in all.flatten() {
                self.measure(&entry.path())?;
            }
        }
        Ok(())
    }
}

/// It stops at the first thing that doesn't work. What was done until then stays.
pub fn run(job: &Job, tell: &mut dyn FnMut(Option<Progress>) -> bool) -> Done {
    let mut work = Work {
        job,
        tell,
        count: 0,
        size: 0,
        total: 0,
        told: Instant::now(),
    };
    let disk = |p: &Path| fs::symlink_metadata(p).map(|i| i.dev()).ok();
    let copied: Vec<&PathBuf> = match job {
        Job::Copy(all, _) => all.iter().collect(),
        // Only its name changes on the same disk.
        Job::Move(all, to) => all.iter().filter(|p| disk(p) != disk(to)).collect(),
        _ => Vec::new(),
    };
    if copied.iter().any(|path| work.measure(path).is_err()) {
        return Done {
            error: Some(String::new()),
            ..Done::default()
        };
    }
    let mut done = Done::default();
    let mut moved = Vec::new();
    let verb = match job {
        Job::Move(..) => "move",
        Job::Rename(all) if all.iter().any(|(from, to)| from.parent() != to.parent()) => "move",
        Job::Rename(_) => "rename",
        Job::Trash(_) | Job::Delete(_) => "delete",
        _ => "copy",
    };
    let mut each = |from: &Path, f: &mut dyn FnMut(&mut Work) -> io::Result<()>| {
        let result = work.step().and_then(|()| f(&mut work));
        let error = result.err()?;
        if error.kind() == io::ErrorKind::Interrupted {
            return Some(String::new());
        }
        let name = from.file_name().unwrap_or_default().to_string_lossy();
        Some(format!("Can’t {verb} “{name}”: {}", describe(&error)))
    };
    match job {
        Job::Copy(all, to) => {
            done.error = all.iter().find_map(|from| {
                each(from, &mut |work| {
                    done.made.push(copy_into(from, to, work)?);
                    Ok(())
                })
            });
        }
        Job::Move(all, to) => {
            let is_there = |p: &&PathBuf| p.parent() == Some(to);
            done.error = all.iter().filter(|p| !is_there(p)).find_map(|from| {
                each(from, &mut |work| {
                    check_inside(from, to)?;
                    let new = move_as(from, to, &name_of(from)?, work)?;
                    moved.push((new.clone(), from.clone()));
                    Ok(())
                })
            });
        }
        Job::Rename(all) => {
            done.error = all.iter().find_map(|(from, to)| {
                each(from, &mut |work| {
                    let folder = to.parent().ok_or(io::ErrorKind::InvalidInput)?;
                    fs::create_dir_all(folder)?;
                    let new = move_as(from, folder, &name_of(to)?, work)?;
                    forget_trashed(from);
                    moved.push((new.clone(), from.clone()));
                    Ok(())
                })
            });
        }
        Job::Trash(all) => {
            done.error = all.iter().find_map(|from| {
                each(from, &mut |_| {
                    moved.push((trash(from)?, from.clone()));
                    Ok(())
                })
            });
        }
        Job::Delete(all) => {
            for from in all {
                let error = each(from, &mut |_| {
                    match fs::symlink_metadata(from)?.is_dir() {
                        true => remove_folder(from)?,
                        false => fs::remove_file(from)?,
                    }
                    forget_trashed(from);
                    Ok(())
                });
                // One that can't be deleted doesn't keep the others, unless someone has stopped it.
                let is_stopped = error.as_deref() == Some("");
                done.error = done.error.take().or(error);
                if is_stopped {
                    done.error = Some(String::new());
                    break;
                }
            }
        }
        // Those that only sources can do don't get here.
        Job::Extract(..) | Job::Compress(..) | Job::Folder(_) | Job::Fetch(_) => {}
    }
    if !moved.is_empty() {
        if !matches!(job, Job::Trash(_)) {
            done.made = moved.iter().map(|(new, _)| new.clone()).collect();
        }
        done.undo = Some(Job::Rename(moved));
    } else if !done.made.is_empty() {
        done.undo = Some(Job::Trash(done.made.clone()));
    }
    done
}

pub fn describe(error: &io::Error) -> String {
    let text = match error.kind() {
        io::ErrorKind::PermissionDenied => "you don’t have permission",
        io::ErrorKind::NotFound => "the item no longer exists",
        io::ErrorKind::StorageFull => "there isn’t enough disk space",
        io::ErrorKind::ReadOnlyFilesystem => "the disk is read-only",
        io::ErrorKind::AlreadyExists => "an item with this name already exists",
        io::ErrorKind::InvalidFilename => "this name isn’t allowed",
        _ => return error.to_string(),
    };
    text.to_owned()
}

fn name_of(path: &Path) -> io::Result<String> {
    let name = path.file_name().and_then(|n| n.to_str());
    let name = name.ok_or_else(|| io::Error::other("its name isn’t valid"))?;
    Ok(name.to_owned())
}

/// Try something with one name after the other, until there is none like it yet.
fn with_new_name(
    folder: &Path,
    name: &str,
    is_folder: bool,
    mut f: impl FnMut(&Path) -> io::Result<()>,
) -> io::Result<PathBuf> {
    for name in names(name, is_folder) {
        let path = folder.join(name);
        match f(&path) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            result => return result.map(|()| path),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// Give something a place in a folder of the same disk, where nothing has its name yet.
pub fn put_into(folder: &Path, name: &str, from: &Path) -> io::Result<PathBuf> {
    let is_folder = fs::symlink_metadata(from)?.is_dir();
    with_new_name(folder, name, is_folder, |to| rename(from, to))
}

/// Make a new file with something in it.
pub fn write_new(folder: &Path, name: &str, mut data: impl Read) -> io::Result<PathBuf> {
    let mut file = None;
    let path = with_new_name(folder, name, false, |path| {
        file = Some(File::create_new(path)?);
        Ok(())
    })?;
    if let Some(mut file) = file
        && let Err(e) = io::copy(&mut data, &mut file)
    {
        // Half of it is of no use.
        let _ = fs::remove_file(&path);
        return Err(e);
    }
    Ok(path)
}

pub fn new_folder(folder: &Path, name: &str) -> io::Result<PathBuf> {
    with_new_name(folder, name, true, |path| fs::create_dir(path))
}

/// Remove a folder with all that is in it, also if parts of it are read-only.
fn remove_folder(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            unlock(folder)?;
            fs::remove_dir_all(folder)
        }
        other => other,
    }
}

/// Let us remove what is in these folders. Links aren't followed.
fn unlock(folder: &Path) -> io::Result<()> {
    let mode = fs::symlink_metadata(folder)?.permissions().mode();
    if mode & 0o700 != 0o700 {
        fs::set_permissions(folder, fs::Permissions::from_mode(mode | 0o700))?;
    }
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            unlock(&entry.path())?;
        }
    }
    Ok(())
}

fn check_inside(from: &Path, to: &Path) -> io::Result<()> {
    let from = fs::canonicalize(from.parent().unwrap_or(from))?.join(name_of(from)?);
    match fs::canonicalize(to)?.starts_with(from) {
        true => Err(io::Error::other("a folder can’t be placed inside itself")),
        false => Ok(()),
    }
}

fn copy_into(from: &Path, to: &Path, work: &mut Work) -> io::Result<PathBuf> {
    check_inside(from, to)?;
    copy_as(from, to, &name_of(from)?, work)
}

fn copy_as(from: &Path, folder: &Path, name: &str, work: &mut Work) -> io::Result<PathBuf> {
    let is_folder = fs::symlink_metadata(from)?.is_dir();
    let mut made = None;
    let result = with_new_name(folder, name, is_folder, |path| {
        copy(from, path, work, &mut made)
    });
    if let (Err(_), Some(path)) = (&result, made) {
        // Nobody should take a part for the whole. It is what we have just made ourselves.
        let _ = match is_folder {
            true => remove_folder(&path),
            false => fs::remove_file(path),
        };
    }
    result
}

/// `made` is set once there is something at `to` that is ours.
fn copy(from: &Path, to: &Path, work: &mut Work, made: &mut Option<PathBuf>) -> io::Result<()> {
    let info = fs::symlink_metadata(from)?;
    let kind = info.file_type();
    if kind.is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(from)?, to)?;
        made.get_or_insert_with(|| to.to_owned());
        return Ok(());
    }
    if kind.is_dir() {
        fs::create_dir(to)?;
        made.get_or_insert_with(|| to.to_owned());
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy(&entry.path(), &to.join(entry.file_name()), work, made).map_err(|e| {
                // Something new in a new folder has every name for itself.
                match e.kind() {
                    io::ErrorKind::AlreadyExists => {
                        io::Error::other("it changed while it was being copied")
                    }
                    _ => e,
                }
            })?;
        }
    } else if kind.is_file() {
        let mut source = File::open(from)?;
        let mut target = File::create_new(to)?;
        made.get_or_insert_with(|| to.to_owned());
        loop {
            let size = io::copy(&mut (&mut source).take(PART), &mut target)?;
            work.size += size;
            work.step()?;
            if size == 0 {
                break;
            }
        }
        target.flush()?;
    } else {
        // Sockets and the like are only of use where they are.
        return match made {
            Some(_) => Ok(()),
            None => Err(io::Error::other("it isn’t a regular file")),
        };
    }
    work.count += 1;
    fs::set_permissions(to, info.permissions())?;
    if let (Ok(time), Ok(file)) = (info.modified(), File::open(to)) {
        // Not all disks can keep it.
        let _ = file.set_modified(time);
    }
    Ok(())
}

/// Everything in a folder, and when it was changed. What is deleted after it was copied has to be what was copied, as
/// others can put something into it in the meantime.
#[derive(PartialEq)]
pub struct Seen(Vec<(PathBuf, Option<[i64; 4]>)>);

impl Seen {
    pub fn of(path: &Path) -> io::Result<Self> {
        let mut all = Vec::new();
        let mut left = vec![path.to_owned()];
        while let Some(path) = left.pop() {
            let info = fs::symlink_metadata(&path)?;
            if info.is_dir() {
                for entry in fs::read_dir(&path)? {
                    left.push(entry?.path());
                }
            }
            let (id, size) = (info.ino().cast_signed(), info.len().cast_signed());
            let state = (!info.is_dir()).then(|| [id, size, info.mtime(), info.mtime_nsec()]);
            all.push((path, state));
        }
        all.sort();
        Ok(Self(all))
    }

    /// Whether all is still as it was
    pub fn check(&self, path: &Path) -> io::Result<()> {
        match Self::of(path)? == *self {
            true => Ok(()),
            false => Err(io::Error::other(
                "it changed while it was being copied, so the original was kept",
            )),
        }
    }
}

/// The disk that something is copied to. Some only say that they are full when it is really written.
struct Disk(#[cfg_attr(not(target_os = "linux"), expect(dead_code))] File);

impl Disk {
    /// This has to be before the copying, as only errors since then are heard of.
    fn of(folder: &Path) -> io::Result<Self> {
        File::open(folder).map(Self)
    }

    #[cfg(target_os = "linux")]
    fn sync(&self, _new: &Path) -> io::Result<()> {
        Ok(rustix::fs::syncfs(&self.0)?)
    }

    #[cfg(not(target_os = "linux"))]
    fn sync(&self, new: &Path) -> io::Result<()> {
        let info = fs::symlink_metadata(new)?;
        if info.is_dir() {
            for entry in fs::read_dir(new)? {
                self.sync(&entry?.path())?;
            }
        } else if info.is_file() {
            rustix::fs::fsync(File::open(new)?)?;
        }
        Ok(())
    }
}

fn move_as(from: &Path, folder: &Path, name: &str, work: &mut Work) -> io::Result<PathBuf> {
    let is_folder = fs::symlink_metadata(from)?.is_dir();
    let new = with_new_name(folder, name, is_folder, |to| rename(from, to));
    match new {
        // It is on another disk.
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {
            let before = Seen::of(from)?;
            let disk = Disk::of(folder)?;
            let new = copy_as(from, folder, name, work)?;
            disk.sync(&new)?;
            before.check(from)?;
            match is_folder {
                true => fs::remove_dir_all(from)?,
                false => fs::remove_file(from)?,
            }
            Ok(new)
        }
        new => new,
    }
}

fn rename(from: &Path, to: &Path) -> io::Result<()> {
    // Another way to write the same name, on disks for which `a` is `A`
    let is_same = || match (fs::symlink_metadata(from), fs::symlink_metadata(to)) {
        (Ok(a), Ok(b)) => {
            (a.dev(), a.ino()) == (b.dev(), b.ino()) && (a.is_dir() || a.nlink() == 1)
        }
        _ => false,
    };
    if from != to && is_same() {
        return fs::rename(from, to);
    }
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        // Not every kind of disk can do that.
        Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => match fs::symlink_metadata(to) {
            Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
            Err(_) => fs::rename(from, to),
        },
        result => Ok(result?),
    }
}

// -- Trash ----------------------------------------------------------------------
// As on other desktops: https://specifications.freedesktop.org/trash-spec/

pub use byo_kit::folders::{trash_files, trash_folder};

fn make_private(folder: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true).mode(0o700).create(folder)
}

/// Returns where it is now.
fn trash(path: &Path) -> io::Result<PathBuf> {
    let name = name_of(path)?;
    let info = fs::symlink_metadata(path)?;
    let mut trash = trash_folder();
    // That of the disk that it is on, as moving it to another could take long.
    let mut top = None;
    make_private(&trash)?;
    if fs::metadata(&trash)?.dev() != info.dev() {
        let is_on_it = |p: &&Path| fs::metadata(p).is_ok_and(|i| i.dev() == info.dev());
        let folders = path.ancestors().skip(1);
        let root = folders.take_while(is_on_it).last();
        let root = root.ok_or_else(|| io::Error::other("this disk has no trash"))?;
        let user = rustix::process::getuid().as_raw();
        trash = root.join(format!(".Trash-{user}"));
        top = Some(root.to_owned());
        make_private(&trash)
            .map_err(|_| io::Error::other("a trash folder can’t be created on this disk"))?;
        let made = fs::symlink_metadata(&trash)?;
        if !made.is_dir() || made.uid() != user {
            return Err(io::Error::other(
                "you don’t have permission to use the trash of this disk",
            ));
        }
    }
    if cfg!(target_os = "macos") {
        return with_new_name(&trash, &name, info.is_dir(), |to| rename(path, to));
    }
    let (files, infos) = (trash.join("files"), trash.join("info"));
    make_private(&files)?;
    make_private(&infos)?;
    let origin = match &top {
        Some(top) => path.strip_prefix(top).unwrap_or(path),
        None => path,
    };
    let time = jiff::Zoned::now().strftime("%Y-%m-%dT%H:%M:%S").to_string();
    let origin = byo_kit::uri::encode(origin.as_os_str().as_bytes());
    let text = format!("[Trash Info]\nPath={origin}\nDeletionDate={time}\n");
    with_new_name(&files, &name, info.is_dir(), |to| {
        // Whoever makes this file first has the name.
        let info = info_of(to).ok_or(io::ErrorKind::InvalidInput)?;
        File::create_new(&info)?.write_all(text.as_bytes())?;
        rename(path, to).inspect_err(|_| {
            let _ = fs::remove_file(&info);
        })
    })
}

/// Where it says what a file in the trash was. `None` if it isn't in one.
fn info_of(path: &Path) -> Option<PathBuf> {
    let files = path.parent()?;
    let trash = files.parent()?;
    let name = trash.file_name()?.to_str()?;
    let is_trash = files.file_name()? == "files" && (name == "Trash" || name.starts_with(".Trash"));
    let mut info = path.file_name()?.to_owned();
    info.push(".trashinfo");
    is_trash.then(|| trash.join("info").join(info))
}

pub fn is_in_trash(path: &Path) -> bool {
    path == trash_files() || path.starts_with(trash_files())
}

fn forget_trashed(path: &Path) {
    // Only if it is really gone from there
    if let Some(info) = info_of(path)
        && fs::symlink_metadata(path).is_err()
    {
        let _ = fs::remove_file(info);
    }
}

/// Where a file in the trash was before.
pub fn origin_of(path: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(info_of(path)?).ok()?;
    let origin = text.lines().find_map(|l| l.strip_prefix("Path="))?;
    let origin = PathBuf::from(byo_kit::uri::decode(origin));
    if origin.is_absolute() {
        return Some(origin);
    }
    // Next to the trash of that disk
    let trash = path.parent()?.parent()?;
    let is_simple = |c| matches!(c, std::path::Component::Normal(_));
    let is_inside = origin.components().all(is_simple);
    is_inside.then(|| Some(trash.parent()?.join(origin)))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn go(job: Job) -> Done {
        run(&job, &mut |_| true)
    }

    #[test]
    fn how_far_it_is() {
        let root = std::env::temp_dir().join(format!("byo-far-{}", std::process::id()));
        fs::create_dir_all(root.join("a")).unwrap();
        fs::write(root.join("a/x"), vec![0; 3000]).unwrap();
        let job = Job::Copy(vec![root.join("a")], root.clone());
        assert_eq!(job.title().0, "Copying “a”");
        // Someone stops it once it is known how much there is.
        let mut told = Vec::new();
        let done = run(&job, &mut |progress| {
            std::thread::sleep(Duration::from_millis(130));
            told.extend(progress);
            told.last().is_none_or(|p: &Progress| p.done < 3000)
        });
        assert_eq!(
            told.last().map(|p| (p.done, p.total)),
            Some((3000, 3000)),
            "{told:?}"
        );
        assert_eq!(done.error.as_deref(), Some(""));
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    /// Only what was copied is deleted.
    #[test]
    fn moving_to_another_disk() {
        let other = Path::new("/dev/shm");
        let root = std::env::temp_dir().join(format!("byo-disks-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("a/in")).unwrap();
        fs::write(root.join("a/in/x"), "hello").unwrap();
        let disk = |p: &Path| fs::metadata(p).map(|i| i.dev()).ok();
        if !other.is_dir() || disk(other) == disk(&root) {
            return fs::remove_dir_all(root).unwrap();
        }
        let to = other.join(format!("byo-disks-{}", std::process::id()));
        let _ = fs::remove_dir_all(&to);
        fs::create_dir(&to).unwrap();
        let job = Job::Move(vec![root.join("a")], to.clone());

        // Another program saves something while it is being copied.
        let done = run(&job, &mut |_| {
            if to.join("a/in/x").exists() {
                fs::write(root.join("a/in/new"), "new").unwrap();
            }
            true
        });
        assert!(done.error.is_some_and(|e| e.contains("original was kept")));
        assert_eq!(fs::read(root.join("a/in/new")).unwrap(), b"new");
        assert_eq!(fs::read(root.join("a/in/x")).unwrap(), b"hello");

        let done = go(job);
        assert_eq!((done.error, done.made), (None, vec![to.join("a 2")]));
        assert!(!root.join("a").exists());
        assert_eq!(fs::read(to.join("a 2/in/new")).unwrap(), b"new");
        fs::remove_dir_all(root).unwrap();
        fs::remove_dir_all(to).unwrap();
    }

    #[test]
    fn numbers_in_names() {
        let second = |name, is_folder| names(name, is_folder).nth(1).unwrap();
        assert_eq!(second("a.txt", false), "a 2.txt");
        assert_eq!(second("a.tar.gz", false), "a 2.tar.gz");
        assert_eq!(second(".hidden", false), ".hidden 2");
        assert_eq!(second("v1.2", true), "v1.2 2");
    }

    #[test]
    fn copying_and_moving() {
        let root = std::env::temp_dir().join(format!("byo-ops-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("a/in")).unwrap();
        fs::create_dir_all(root.join("b")).unwrap();
        fs::write(root.join("a/in/x.txt"), "hello").unwrap();
        fs::write(root.join("b/x.txt"), "other").unwrap();
        std::os::unix::fs::symlink("in/x.txt", root.join("a/link")).unwrap();

        // What is there stays.
        let x = root.join("a/in/x.txt");
        let done = go(Job::Copy(vec![x.clone()], root.join("b")));
        assert_eq!(done.made, [root.join("b/x 2.txt")]);
        assert_eq!(fs::read(root.join("b/x.txt")).unwrap(), b"other");
        assert_eq!(fs::read(root.join("b/x 2.txt")).unwrap(), b"hello");
        assert_eq!(done.undo, Some(Job::Trash(done.made)));

        // Folders, with links as they are
        let done = go(Job::Copy(vec![root.join("a")], root.join("b")));
        assert_eq!(done.error, None);
        assert_eq!(fs::read(root.join("b/a/in/x.txt")).unwrap(), b"hello");
        let link = fs::read_link(root.join("b/a/link")).unwrap();
        assert_eq!(link, Path::new("in/x.txt"));
        let done = go(Job::Copy(vec![root.join("a")], root.join("a/in")));
        assert!(done.error.unwrap().contains("inside itself"));
        assert!(!root.join("a/in/a").exists());
        let done = go(Job::Move(vec![root.join("a")], root.join("a/in")));
        assert!(done.error.unwrap().contains("inside itself"));

        // Moving, and back again
        let done = go(Job::Move(vec![x.clone()], root.join("b")));
        assert_eq!(done.made, [root.join("b/x 3.txt")]);
        assert!(!x.exists());
        go(done.undo.unwrap());
        assert_eq!(fs::read(&x).unwrap(), b"hello");
        assert!(!root.join("b/x 3.txt").exists());

        // One that was stopped leaves nothing behind.
        let mut left = 1;
        let done = run(&Job::Copy(vec![x], root.join("b")), &mut |_| {
            left -= 1;
            left >= 0
        });
        assert_eq!(done.error.as_deref(), Some(""));
        assert!(done.made.is_empty() && !root.join("b/x 3.txt").exists());

        let done = go(Job::Delete(vec![root.join("nothing")]));
        assert!(done.error.unwrap().contains("no longer exists"));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn what_was_in_the_trash() {
        let root = std::env::temp_dir().join(format!("byo-trash-{}", std::process::id()));
        let trash = root.join("disk/.Trash-1000");
        for part in ["files", "info"] {
            fs::create_dir_all(trash.join(part)).unwrap();
        }
        let file = trash.join("files/a b.txt");
        fs::write(&file, "x").unwrap();
        assert_eq!(origin_of(&file), None);
        let info = trash.join("info/a b.txt.trashinfo");
        fs::write(&info, "[Trash Info]\nPath=some/a%20b.txt\n").unwrap();
        let origin = origin_of(&file).unwrap();
        assert_eq!(origin, root.join("disk/some/a b.txt"));
        let done = go(Job::Rename(vec![(file, origin.clone())]));
        assert_eq!((done.made, done.error), (vec![origin.clone()], None));
        assert!(origin.exists() && !info.exists());
        fs::write(&info, "[Trash Info]\nPath=../../etc/x\n").unwrap();
        assert_eq!(origin_of(&trash.join("files/a b.txt")), None);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn read_only_folders_can_be_deleted() {
        let folder = std::env::temp_dir().join(format!("byo-locked-{}", std::process::id()));
        let inner = folder.join("a/b");
        fs::create_dir_all(&inner).unwrap();
        fs::write(inner.join("c"), "").unwrap();
        fs::set_permissions(&inner, fs::Permissions::from_mode(0o500)).unwrap();
        remove_folder(&folder).unwrap();
        assert!(!folder.exists());
    }
}

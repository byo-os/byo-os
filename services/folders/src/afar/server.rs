//! What others get to see of shared folders: SFTP, version 3, with only the operations that `byo-remote` uses. Each path is
//! looked up from the shared folder by `cap-std`, so no link and no `..` leads out of it. What changes something is done
//! with a single name in a folder that is open already.

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::FileExt as _;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use byo_transfer::door::{Peer, lock, new_id};
use byo_transfer::names::{clean, is_possible};
use byo_transfer::outside::{HIDDEN, LARGEST, RESERVE, mark};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, Metadata, MetadataExt as _, OpenOptions, OpenOptionsExt as _, ReadDir};
use rustix::fs::{OFlags, RenameFlags, renameat_with};
use rustix::io::Errno;

use super::used::Used;
use crate::config::{Folders, May};

const INIT: u8 = 1;
const VERSION: u8 = 2;
const OPEN: u8 = 3;
const CLOSE: u8 = 4;
const READ: u8 = 5;
const WRITE: u8 = 6;
const LSTAT: u8 = 7;
const OPENDIR: u8 = 11;
const READDIR: u8 = 12;
const REMOVE: u8 = 13;
const MKDIR: u8 = 14;
const RMDIR: u8 = 15;
const REALPATH: u8 = 16;
const STAT: u8 = 17;
const RENAME: u8 = 18;
const STATUS: u8 = 101;
const HANDLE: u8 = 102;
const DATA: u8 = 103;
const NAME: u8 = 104;
const ATTRS: u8 = 105;

const FOR_READING: u32 = 1;
/// Write to a new file, and not to one that is there.
const FOR_NEW: u32 = 2 | 8 | 32;

/// Longer packets aren't read. Whatever writes files sends much smaller ones.
const LONGEST: usize = 1024 * 1024;
const MOST_READ: usize = 256 * 1024;
const MOST_OPEN: usize = 64;
/// How many names are in one answer
const NAMES: usize = 100;
/// What someone has just made can be removed for good by them, which is what happens if copying is cancelled.
const JUST: Duration = Duration::from_secs(30);
const MOST_MADE: usize = 100_000;
/// After so many bytes, see again how much space there is.
const STEP: u64 = 64 << 20;
/// What Syncthing needs in a folder
const MARKER: &str = ".stfolder";
const VERSIONS: &str = ".stversions";

/// Nobody else renames anything in shared folders while something is moved to the trash, which only knows paths.
static MOVES: Mutex<()> = Mutex::new(());

#[derive(Debug, PartialEq)]
enum Trouble {
    End,
    Gone,
    Denied,
    Unsupported,
    Failed(&'static str),
}

type Result<T> = std::result::Result<T, Trouble>;

impl From<io::Error> for Trouble {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Self::Gone,
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => Self::Denied,
            io::ErrorKind::AlreadyExists => Self::Failed("there is something with this name"),
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
                Self::Failed("there isn’t enough space")
            }
            io::ErrorKind::CrossesDevices => Self::Unsupported,
            // What the system says could have paths in it.
            _ => Self::Failed("the disk has a problem"),
        }
    }
}

/// Where a path leads to
enum At {
    /// The list of all that is shared
    Top,
    Share(Share, PathBuf),
}

struct Share {
    may: May,
    root: PathBuf,
    dir: Dir,
}

/// The folder that something is in, and its name there
struct Spot {
    share: Share,
    /// The path of the folder in the shared one
    above: PathBuf,
    folder: Dir,
    name: String,
}

enum Handle {
    Top(Vec<(String, Vec<u8>)>),
    Folder(ReadDir),
    File(String, File),
    New(Box<New>),
}

/// A file that is being written. It only gets its name once all of it is there.
struct New {
    share: String,
    folder: Dir,
    hidden: String,
    name: String,
    file: File,
    /// How many bytes were written since we have looked for space
    since: u64,
    is_done: bool,
}

impl Drop for New {
    fn drop(&mut self) {
        if !self.is_done {
            let _ = self.folder.remove_file(&self.hidden);
        }
    }
}

struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let parts = self.0.split_at_checked(count);
        let (first, rest) = parts.ok_or(Trouble::Failed("the request is damaged"))?;
        self.0 = rest;
        Ok(first)
    }

    fn u32(&mut self) -> Result<u32> {
        let bytes = self.take(4)?.first_chunk::<4>();
        Ok(bytes.map_or(0, |b| u32::from_be_bytes(*b)))
    }

    fn u64(&mut self) -> Result<u64> {
        Ok((u64::from(self.u32()?) << 32) | u64::from(self.u32()?))
    }

    fn text(&mut self) -> Result<&'a [u8]> {
        let length = self.u32()?;
        self.take(length as usize)
    }
}

fn put(body: &mut Vec<u8>, text: &[u8]) {
    body.extend((text.len() as u32).to_be_bytes());
    body.extend(text);
}

/// Size, permissions and times. The owner's own ones are nobody else's business.
fn attributes(mode: u32, size: u64, time: i64) -> Vec<u8> {
    let time = u32::try_from(time.max(0)).unwrap_or(u32::MAX);
    let mut out = 0xdu32.to_be_bytes().to_vec();
    out.extend(size.to_be_bytes());
    let numbers = [mode, time, time];
    numbers.iter().for_each(|n| out.extend(n.to_be_bytes()));
    out
}

const FOLDER: u32 = 0o040_755;

fn describe(facts: &Metadata) -> Vec<u8> {
    let kind = facts.mode() & 0o170_000;
    let mode = match kind {
        0o040_000 => FOLDER,
        0o120_000 => kind | 0o777,
        _ => kind | 0o644,
    };
    attributes(mode, facts.len(), facts.mtime())
}

struct Session<'a> {
    peer: &'a Peer,
    folders: &'a Folders,
    used: &'a Used,
    handles: BTreeMap<u32, Handle>,
    next: u32,
    /// What was made in this session, by its device and number
    made: HashMap<(u64, u64), Instant>,
}

/// Answer all that comes, one after the other, until the stream ends.
pub fn serve(
    peer: &Peer,
    folders: &Folders,
    used: &Used,
    mut stream: impl Read + Write,
) -> io::Result<()> {
    let mut session = Session {
        peer,
        folders,
        used,
        handles: BTreeMap::new(),
        next: 0,
        made: HashMap::new(),
    };
    let mut is_agreed = false;
    loop {
        let mut length = [0; 4];
        match stream.read_exact(&mut length) {
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            result => result?,
        }
        let length = u32::from_be_bytes(length) as usize;
        if length == 0 || length > LONGEST {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut packet = vec![0; length];
        stream.read_exact(&mut packet)?;
        let (kind, body) = match packet.split_first() {
            Some((&INIT, _)) if !is_agreed => {
                is_agreed = true;
                (VERSION, 3u32.to_be_bytes().to_vec())
            }
            Some((kind, rest)) if is_agreed => {
                let Some((id, rest)) = rest.split_first_chunk::<4>() else {
                    return Err(io::ErrorKind::InvalidData.into());
                };
                let answer = session.answer(*kind, Fields(rest));
                let (kind, body) = answer.unwrap_or_else(|trouble| status(&trouble));
                (kind, [&id[..], &body].concat())
            }
            _ => return Err(io::ErrorKind::InvalidData.into()),
        };
        let mut answer = Vec::with_capacity(body.len() + 5);
        answer.extend((body.len() as u32 + 1).to_be_bytes());
        answer.push(kind);
        answer.extend(body);
        stream.write_all(&answer)?;
        stream.flush()?;
    }
}

fn status(trouble: &Trouble) -> (u8, Vec<u8>) {
    let (code, text) = match trouble {
        Trouble::End => (1u32, ""),
        Trouble::Gone => (2, ""),
        Trouble::Denied => (3, ""),
        Trouble::Failed(text) => (4, *text),
        Trouble::Unsupported => (8, ""),
    };
    (STATUS, status_body(code, text))
}

fn status_body(code: u32, text: &str) -> Vec<u8> {
    let mut body = code.to_be_bytes().to_vec();
    put(&mut body, text.as_bytes());
    put(&mut body, b"");
    body
}

fn fine() -> (u8, Vec<u8>) {
    (STATUS, status_body(0, ""))
}

fn names(all: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut body = (all.len() as u32).to_be_bytes().to_vec();
    for (name, facts) in all {
        put(&mut body, name.as_bytes());
        // As `ls -l` would write it, which nobody reads
        put(&mut body, name.as_bytes());
        body.extend(facts);
    }
    body
}

/// What isn't complete yet, and what Syncthing keeps for itself, isn't for others.
fn is_hidden_name(name: &str) -> bool {
    name.starts_with(HIDDEN) || matches!(name, MARKER | VERSIONS)
}

/// A path without anything odd in it. `..` is only from those who look for a way out.
fn parts(path: &[u8]) -> Result<Vec<&str>> {
    let path = std::str::from_utf8(path).map_err(|_| Trouble::Gone)?;
    let parts: Vec<&str> = path
        .split('/')
        .filter(|p| !matches!(*p, "" | "."))
        .collect();
    match parts.iter().all(|p| is_possible(p) && !is_hidden_name(p)) {
        true => Ok(parts),
        false => Err(Trouble::Gone),
    }
}

/// Give something another name without replacing what is there.
fn rename(from: &Dir, name: &str, to: &Dir, new: &str) -> io::Result<()> {
    match renameat_with(from, name, to, new, RenameFlags::NOREPLACE) {
        // Not every kind of disk can do that.
        Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => match to.symlink_metadata(new) {
            Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
            Err(_) => from.rename(name, to, new),
        },
        result => Ok(result?),
    }
}

fn has_room(file: &File) -> bool {
    let disk = rustix::fs::fstatvfs(file);
    disk.is_ok_and(|d| d.f_bavail.saturating_mul(d.f_frsize) > RESERVE)
}

impl Session<'_> {
    /// What someone may do is looked up each time, as it can change.
    fn share(&self, name: &str, need: May) -> Result<Share> {
        let mut all = self.folders.of(self.peer).into_iter();
        let (folder, may) = all.find(|(f, _)| f.name == name).ok_or(Trouble::Gone)?;
        if may < need {
            return Err(Trouble::Denied);
        }
        let root = self.folders.root(&folder.path).ok_or(Trouble::Gone)?;
        let dir = Dir::open_ambient_dir(&root, ambient_authority())?;
        Ok(Share { may, root, dir })
    }

    fn find(&self, path: &[u8]) -> Result<At> {
        let parts = parts(path)?;
        let Some((share, rest)) = parts.split_first() else {
            return Ok(At::Top);
        };
        let rest = match rest {
            [] => PathBuf::from("."),
            rest => rest.iter().collect(),
        };
        Ok(At::Share(self.share(share, May::View)?, rest))
    }

    /// Where something is to be changed. That can't be a shared folder itself.
    fn spot(&self, path: &[u8], need: May) -> Result<Spot> {
        let parts = parts(path)?;
        let [first, above @ .., name] = &parts[..] else {
            return Err(Trouble::Denied);
        };
        let share = self.share(first, need)?;
        let above: PathBuf = [&"."].into_iter().chain(above).collect();
        Ok(Spot {
            folder: share.dir.open_dir(&above)?,
            above,
            share,
            name: (*name).to_owned(),
        })
    }

    fn keep(&mut self, handle: Handle) -> Result<(u8, Vec<u8>)> {
        if self.handles.len() >= MOST_OPEN {
            return Err(Trouble::Failed("too many files are open"));
        }
        self.next = self.next.wrapping_add(1);
        self.handles.insert(self.next, handle);
        let mut body = Vec::new();
        put(&mut body, &self.next.to_be_bytes());
        Ok((HANDLE, body))
    }

    fn has_made(&mut self, facts: &Metadata) {
        if self.made.len() < MOST_MADE {
            let key = (facts.dev(), facts.ino());
            self.made.insert(key, Instant::now());
        }
    }

    fn answer(&mut self, kind: u8, mut fields: Fields) -> Result<(u8, Vec<u8>)> {
        let text = fields.text()?;
        let number = text
            .first_chunk::<4>()
            .map_or(0, |b| u32::from_be_bytes(*b));
        match kind {
            REALPATH => {
                let path = format!("/{}", parts(text)?.join("/"));
                Ok((NAME, names(&[(path, attributes(FOLDER, 0, 0))])))
            }
            STAT | LSTAT => match self.find(text)? {
                At::Top => Ok((ATTRS, attributes(FOLDER, 0, 0))),
                At::Share(share, path) => {
                    let facts = match kind {
                        STAT => share.dir.metadata(&path)?,
                        _ => share.dir.symlink_metadata(&path)?,
                    };
                    Ok((ATTRS, describe(&facts)))
                }
            },
            OPENDIR => {
                let handle = match self.find(text)? {
                    At::Top => {
                        let all = self.folders.of(self.peer).into_iter();
                        // One whose disk isn't there isn't shown.
                        let all = all.filter(|(f, _)| self.folders.root(&f.path).is_some());
                        let all = all.map(|(f, _)| (f.name, attributes(FOLDER, 0, 0)));
                        Handle::Top(all.collect())
                    }
                    At::Share(share, path) => Handle::Folder(share.dir.open_dir(path)?.entries()?),
                };
                self.keep(handle)
            }
            READDIR => self.read_folder(number),
            OPEN => self.open(text, fields.u32()?),
            READ => self.read(number, fields.u64()?, fields.u32()?),
            WRITE => self.write(number, fields.u64()?, fields.text()?),
            CLOSE => {
                if let Some(Handle::New(new)) = self.handles.remove(&number) {
                    self.finish(*new)?;
                }
                Ok(fine())
            }
            MKDIR => {
                let spot = self.spot(text, May::Add)?;
                if clean(&spot.name) != spot.name {
                    return Err(Trouble::Unsupported);
                }
                spot.folder.create_dir(&spot.name)?;
                let facts = spot.folder.symlink_metadata(&spot.name)?;
                self.has_made(&facts);
                Ok(fine())
            }
            REMOVE | RMDIR => self.remove(text).map(|()| fine()),
            RENAME => {
                let from = self.spot(text, May::Change)?;
                let to = self.spot(fields.text()?, May::Change)?;
                if clean(&to.name) != to.name {
                    return Err(Trouble::Unsupported);
                }
                let _quiet = lock(&MOVES);
                rename(&from.folder, &from.name, &to.folder, &to.name)?;
                Ok(fine())
            }
            _ => Err(Trouble::Unsupported),
        }
    }

    fn read_folder(&mut self, handle: u32) -> Result<(u8, Vec<u8>)> {
        let mut some = Vec::new();
        match self.handles.get_mut(&handle) {
            Some(Handle::Top(all)) => some.extend(all.drain(..all.len().min(NAMES))),
            Some(Handle::Folder(entries)) => {
                for entry in entries.flatten() {
                    let name = entry.file_name();
                    // Others couldn't ask for it by another name anyway.
                    let name = name.to_str().filter(|n| !is_hidden_name(n));
                    if let (Some(name), Ok(facts)) = (name, entry.metadata()) {
                        some.push((name.to_owned(), describe(&facts)));
                    }
                    if some.len() >= NAMES {
                        break;
                    }
                }
            }
            _ => {}
        }
        match some.is_empty() {
            true => Err(Trouble::End),
            false => Ok((NAME, names(&some))),
        }
    }

    fn open(&mut self, path: &[u8], how: u32) -> Result<(u8, Vec<u8>)> {
        if self.handles.len() >= MOST_OPEN {
            return Err(Trouble::Failed("too many files are open"));
        }
        let first = parts(path)?.first().map(|n| (*n).to_owned());
        let share_name = first.ok_or(Trouble::Denied)?;
        if how == FOR_READING {
            let At::Share(share, path) = self.find(path)? else {
                return Err(Trouble::Denied);
            };
            let mut options = OpenOptions::new();
            options.read(true);
            // Opening a pipe would wait for someone who writes to it.
            options.custom_flags(OFlags::NONBLOCK.bits().cast_signed());
            let file = share.dir.open_with(path, &options)?;
            if !file.metadata()?.is_file() {
                return Err(Trouble::Denied);
            }
            self.used.opened(&self.peer.device);
            return self.keep(Handle::File(share_name, file.into_std()));
        }
        if how != FOR_NEW {
            // Everything else could change what is there.
            return Err(Trouble::Unsupported);
        }
        let spot = self.spot(path, May::Add)?;
        if clean(&spot.name) != spot.name {
            return Err(Trouble::Unsupported);
        }
        if spot.folder.symlink_metadata(&spot.name).is_ok() {
            return Err(io::Error::from(io::ErrorKind::AlreadyExists).into());
        }
        let hidden = format!("{HIDDEN}{}", new_id());
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        let file = spot.folder.open_with(&hidden, &options)?.into_std();
        let new = New {
            share: share_name,
            folder: spot.folder,
            hidden,
            name: spot.name,
            file,
            since: 0,
            is_done: false,
        };
        if !has_room(&new.file) {
            return Err(io::Error::from(io::ErrorKind::StorageFull).into());
        }
        self.keep(Handle::New(Box::new(new)))
    }

    /// Whether what was opened may still be used
    fn still(&self, share: &str, need: May) -> Result<()> {
        let mut all = self.folders.of(self.peer).into_iter();
        match all.any(|(f, may)| f.name == share && may >= need) {
            true => Ok(()),
            false => Err(Trouble::Denied),
        }
    }

    fn read(&self, handle: u32, at: u64, count: u32) -> Result<(u8, Vec<u8>)> {
        let Some(Handle::File(share, file)) = self.handles.get(&handle) else {
            return Err(Trouble::Gone);
        };
        self.still(share, May::View)?;
        let mut data = vec![0; (count as usize).min(MOST_READ)];
        let count = file.read_at(&mut data, at.min(LARGEST))?;
        if count == 0 {
            return Err(Trouble::End);
        }
        let mut body = Vec::with_capacity(count + 4);
        put(&mut body, &data[..count]);
        Ok((DATA, body))
    }

    fn write(&mut self, handle: u32, at: u64, data: &[u8]) -> Result<(u8, Vec<u8>)> {
        if let Some(Handle::New(new)) = self.handles.get(&handle) {
            self.still(&new.share, May::Add)?;
        }
        let Some(Handle::New(new)) = self.handles.get_mut(&handle) else {
            return Err(Trouble::Gone);
        };
        if at > LARGEST {
            return Err(Trouble::Failed("the file is too large"));
        }
        new.since += data.len() as u64;
        if new.since >= STEP {
            new.since = 0;
            if !has_room(&new.file) {
                return Err(io::Error::from(io::ErrorKind::StorageFull).into());
            }
        }
        new.file.write_all_at(data, at)?;
        Ok(fine())
    }

    fn finish(&mut self, mut new: New) -> Result<()> {
        self.still(&new.share, May::Add)?;
        if !self.peer.own {
            mark(&new.file);
        }
        new.file.sync_data()?;
        rename(&new.folder, &new.hidden, &new.folder, &new.name)?;
        new.is_done = true;
        let file = cap_std::fs::File::from_std(new.file.try_clone()?);
        self.has_made(&file.metadata()?);
        Ok(())
    }

    /// To the trash of whoever shares it, with all that is in it
    fn remove(&mut self, path: &[u8]) -> Result<()> {
        let spot = self.spot(path, May::Add)?;
        let facts = spot.folder.symlink_metadata(&spot.name)?;
        let made = self.made.get(&(facts.dev(), facts.ino()));
        let may = spot.share.may;
        // Whoever can only add things can still take back what they have made since they are here.
        if made.is_some_and(|m| may < May::Change || m.elapsed() < JUST) {
            let removed = match facts.is_dir() {
                true => spot.folder.remove_dir(&spot.name),
                false => spot.folder.remove_file(&spot.name),
            };
            match removed {
                // A folder that has something in it by now
                Err(_) if may == May::Change => {}
                result => return Ok(result?),
            }
        }
        if may < May::Change {
            return Err(Trouble::Denied);
        }
        let _quiet = lock(&MOVES);
        // The trash needs the real path, so links in it must not lead elsewhere.
        let folder = spot.share.root.join(&spot.above).canonicalize()?;
        if !folder.starts_with(&spot.share.root) {
            return Err(Trouble::Denied);
        }
        byo_kit::trash::put(&folder.join(&spot.name))
            .map_err(|_| Trouble::Failed("it couldn’t be moved to the Trash"))?;
        Ok(())
    }
}

/// The real folder for one that others see as `path`, for watching it
pub fn real_folder(folders: &Folders, peer: &Peer, path: &str) -> Option<PathBuf> {
    let parts = parts(path.as_bytes()).ok()?;
    let (share, rest) = parts.split_first()?;
    let all = folders.of(peer);
    let (folder, _) = all.iter().find(|(f, _)| f.name == *share)?;
    let root = folders.root(&folder.path)?;
    let inside: PathBuf = rest.iter().collect();
    let real = root.join(inside).canonicalize().ok()?;
    (real.starts_with(&root) && real.is_dir()).then_some(real)
}

/// Whether a path that has changed is a file that isn't complete yet
pub fn is_hidden(path: &Path) -> bool {
    let is = |name: &OsStr| name.as_bytes().starts_with(HIDDEN.as_bytes());
    path.components()
        .any(|c| matches!(c, Component::Normal(name) if is(name)))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::os::unix::net::UnixStream;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;

    use byo_remote::sftp::{Kind, Sftp, Trouble as There};

    use super::*;
    use crate::config::With;
    use crate::tests::Folder;

    struct Test {
        folder: Folder,
        folders: Arc<Folders>,
        id: String,
        used: Arc<Used>,
        /// The devices that have opened a file
        said: Arc<Mutex<Vec<String>>>,
    }

    impl Test {
        fn new(may: May) -> Self {
            let folder = Folder::new("sftp");
            let home = folder.at("home");
            fs::create_dir_all(home.join("Photos/2026")).unwrap();
            fs::create_dir_all(home.join("private")).unwrap();
            fs::write(home.join("private/key"), "secret").unwrap();
            fs::write(home.join("Photos/a.txt"), "hello").unwrap();
            symlink("/etc", home.join("Photos/etc")).unwrap();
            symlink("../private", home.join("Photos/out")).unwrap();
            symlink("a.txt", home.join("Photos/in")).unwrap();
            symlink("2026", home.join("Photos/now")).unwrap();
            let folders = Arc::new(Folders::open(folder.at("folders.toml"), home.clone()));
            let with = With {
                to: "person:ana".into(),
                may,
            };
            let id = folders.share(&home.join("Photos"), None, with).unwrap();
            let said = Arc::new(Mutex::new(Vec::new()));
            let heard = said.clone();
            let used = Used::new(move |device: &str| lock(&heard).push(device.to_owned()));
            Self {
                folder,
                folders,
                id,
                used: Arc::new(used),
                said,
            }
        }

        fn stream(&self) -> UnixStream {
            let (ours, theirs) = UnixStream::pair().unwrap();
            let (folders, used) = (self.folders.clone(), self.used.clone());
            thread::spawn(move || {
                let peer = Peer {
                    device: "laptop".into(),
                    person: "ana".into(),
                    ..Peer::default()
                };
                let _ = serve(&peer, &folders, &used, theirs);
            });
            ours
        }

        fn client(&self) -> Sftp {
            let ours = self.stream();
            Sftp::start(ours.try_clone().unwrap(), ours).unwrap()
        }

        fn at(&self, path: &str) -> PathBuf {
            self.folder.0.join("home/Photos").join(path)
        }
    }

    fn write(sftp: &Sftp, path: &str) -> std::result::Result<(), There> {
        sftp.write(&mut &b"new"[..], path, &mut |_| true)
    }

    fn read(sftp: &Sftp, path: &str) -> std::result::Result<Vec<u8>, There> {
        let mut data = Vec::new();
        sftp.read(path, &mut data, &mut |_| true).map(|()| data)
    }

    #[test]
    fn looking() {
        let test = Test::new(May::View);
        let sftp = test.client();
        assert_eq!(sftp.real_path(".").unwrap(), "/");
        let top = sftp.list("/").unwrap();
        let first = (top.len(), &*top[0].0, top[0].1.kind);
        assert_eq!(first, (1, "Photos", Kind::Folder));
        let mut names: Vec<_> = sftp.list("/Photos").unwrap();
        names.sort_by(|a, b| a.0.cmp(&b.0));
        let names: Vec<_> = names.iter().map(|(n, _)| &**n).collect();
        assert_eq!(names, ["2026", "a.txt", "etc", "in", "now", "out"]);
        // Only looking isn't mentioned.
        assert!(lock(&test.said).is_empty());
        assert_eq!(read(&sftp, "/Photos/a.txt").unwrap(), b"hello");
        assert_eq!(read(&sftp, "/Photos/in").unwrap(), b"hello");
        assert!(sftp.list("/Photos/now").unwrap().is_empty());
        // Two files were opened, but only the first one counts.
        assert_eq!(*lock(&test.said), ["laptop"]);
        // More than one answer can hold
        for i in 0..250 {
            fs::write(test.at(&format!("2026/{i}")), "").unwrap();
        }
        assert_eq!(sftp.list("/Photos/2026").unwrap().len(), 250);
        // Only looking
        assert_eq!(write(&sftp, "/Photos/b"), Err(There::Denied));
        assert_eq!(sftp.make_folder("/Photos/b"), Err(There::Denied));
        assert_eq!(sftp.remove_file("/Photos/a.txt"), Err(There::Denied));
        let renamed = sftp.rename("/Photos/a.txt", "/Photos/b");
        assert_eq!(renamed, Err(There::Denied));
        assert_eq!(fs::read(test.at("a.txt")).unwrap(), b"hello");
    }

    #[test]
    fn no_way_out() {
        let test = Test::new(May::Change);
        let sftp = test.client();
        for path in [
            "/Photos/etc/passwd",
            "/Photos/out/key",
            "/Photos/../private/key",
            "/../../etc/passwd",
            "/private/key",
            "/Photos/2026/../../private/key",
            "/etc/passwd",
        ] {
            assert!(read(&sftp, path).is_err(), "{path}");
            assert!(sftp.facts(path, true).is_err(), "{path}");
            assert!(sftp.remove_file(path).is_err(), "{path}");
            assert!(sftp.rename(path, "/Photos/x").is_err(), "{path}");
        }
        for path in ["/Photos/etc", "/Photos/out", "/Photos/..", "/.."] {
            assert!(sftp.list(path).is_err(), "{path}");
            assert!(sftp.facts(path, true).is_err(), "{path}");
        }
        for path in [
            "/Photos/out/x",
            "/Photos/../x",
            "/x",
            "/Photos",
            "/Photos/etc/x",
            "/",
        ] {
            assert!(write(&sftp, path).is_err(), "{path}");
            assert!(sftp.make_folder(path).is_err(), "{path}");
            assert!(sftp.rename("/Photos/a.txt", path).is_err(), "{path}");
        }
        let count = |path: &str| fs::read_dir(test.folder.0.join(path)).unwrap().count();
        assert_eq!((count("home/private"), count("home")), (1, 2));
    }

    #[test]
    fn a_pipe_holds_up_nothing() {
        let test = Test::new(May::View);
        let made = std::process::Command::new("mkfifo")
            .arg(test.at("pipe"))
            .status();
        assert!(made.unwrap().success());
        assert_eq!(read(&test.client(), "/Photos/pipe"), Err(There::Denied));
    }

    #[test]
    fn a_link_that_is_exchanged_all_the_time() {
        let test = Test::new(May::View);
        let sftp = test.client();
        let (is_over, at) = (Arc::new(AtomicBool::new(false)), test.at("x"));
        let swapping = {
            let is_over = is_over.clone();
            thread::spawn(move || {
                while !is_over.load(Ordering::Relaxed) {
                    let _ = symlink("../private", &at);
                    let _ = fs::remove_file(&at);
                    let _ = fs::create_dir(&at);
                    let _ = fs::remove_dir(&at);
                }
            })
        };
        for _ in 0..2000 {
            assert!(read(&sftp, "/Photos/x/key").is_err());
        }
        is_over.store(true, Ordering::Relaxed);
        swapping.join().unwrap();
    }

    #[test]
    fn adding() {
        let test = Test::new(May::Add);
        let sftp = test.client();
        write(&sftp, "/Photos/b.txt").unwrap();
        sftp.make_folder("/Photos/new").unwrap();
        write(&sftp, "/Photos/new/c").unwrap();
        assert_eq!(fs::read(test.at("new/c")).unwrap(), b"new");
        assert_eq!(write(&sftp, "/Photos/a.txt"), Err(There::Exists));
        assert_eq!(sftp.remove_file("/Photos/a.txt"), Err(There::Denied));
        for name in ["a.txt", "b.txt"] {
            let renamed = sftp.rename(&format!("/Photos/{name}"), "/Photos/d");
            assert_eq!(renamed, Err(There::Denied));
        }
        // What was just made can be taken back, but only by whoever has made it.
        let other = test.client().remove_file("/Photos/new/c");
        assert_eq!(other, Err(There::Denied));
        sftp.remove_file("/Photos/new/c").unwrap();
        sftp.remove_folder("/Photos/new").unwrap();
        // Stopped in the middle: nothing stays.
        let stopped = sftp.write(&mut &[1; 100_000][..], "/Photos/e", &mut |_| false);
        assert_eq!(stopped, Err(There::Cancelled));
        assert!(!test.at("e").exists());
        // Rights that are taken back count at once.
        test.folders.unshare(&test.id, None).unwrap();
        assert_eq!(write(&sftp, "/Photos/f"), Err(There::Gone));
        assert_eq!(read(&sftp, "/Photos/a.txt"), Err(There::Gone));
        assert!(sftp.list("/").unwrap().is_empty());
    }

    #[test]
    fn a_connection_that_ends() {
        let test = Test::new(May::Add);
        let mut stream = test.stream();
        let mut send = |kind: u8, body: &[u8]| {
            let length = body.len() as u32 + 1;
            stream.write_all(&length.to_be_bytes()).unwrap();
            stream.write_all(&[kind]).unwrap();
            stream.write_all(body).unwrap();
            let mut length = [0; 4];
            stream.read_exact(&mut length).unwrap();
            let mut answer = vec![0; u32::from_be_bytes(length) as usize];
            stream.read_exact(&mut answer).unwrap();
            answer
        };
        send(INIT, &3u32.to_be_bytes());
        let mut body = 1u32.to_be_bytes().to_vec();
        put(&mut body, b"/Photos/half");
        body.extend(FOR_NEW.to_be_bytes());
        body.extend(0u32.to_be_bytes());
        assert_eq!(send(OPEN, &body)[0], HANDLE);
        // Writing over something, links and permissions aren't possible at all.
        let mut body = 2u32.to_be_bytes().to_vec();
        put(&mut body, b"/Photos/a.txt");
        body.extend((2u32 | 8 | 16).to_be_bytes());
        assert_eq!(send(OPEN, &body)[0..9], [STATUS, 0, 0, 0, 2, 0, 0, 0, 8]);
        for kind in [9, 10, 20, 200] {
            assert_eq!(send(kind, &body)[8], 8);
        }
        // A length that is a lie
        assert_eq!(send(STAT, &[0, 0, 0, 3, 255, 255, 255, 255])[8], 4);
        let count = || fs::read_dir(test.at("")).unwrap().count();
        assert_eq!(count(), 7);
        drop(stream);
        let begin = Instant::now();
        while count() != 6 {
            assert!(begin.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn folders_to_watch() {
        let test = Test::new(May::View);
        let peer = Peer {
            person: "ana".into(),
            ..Peer::default()
        };
        let real = |path| real_folder(&test.folders, &peer, path);
        assert!(real("/Photos/2026").is_some() && real("/Photos/now").is_some());
        for wrong in [
            "/",
            "/Photos/out",
            "/Photos/..",
            "/private",
            "/Photos/a.txt",
        ] {
            assert_eq!(real(wrong), None, "{wrong}");
        }
    }
}

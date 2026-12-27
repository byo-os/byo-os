//! The archives that are looked into: where in them a place is, what is known about them, and their
//! passwords, which are only kept in memory.

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use byo_kit::folders;
use rustix::fs::Access;
use rustix::process::{Pid, test_kill_process};
use zeroize::Zeroizing;

use crate::extract::{Item, Source, extract};
use crate::formats::{self, Format, open_zip};
use crate::job::Job;
use crate::tree::{Kind, Node, ROOT, Tree};
use crate::trouble::{Result, Trouble};

pub const SCHEME: &str = "archive:";

/// How many lists are kept in memory
const KEPT: usize = 16;

/// Archives in archives in archives: someone could make one that has itself in it.
const MAX_LEVELS: usize = 16;

/// Reading a single file of these is quick, even if all before it have to be read, too.
const SMALL: u64 = 32 << 20;

/// By which one can see that a file has changed
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Stamp {
    file: u64,
    size: u64,
    seconds: i64,
    nanoseconds: i64,
}

impl Stamp {
    pub fn of(path: &Path) -> Result<Self> {
        let info = path.metadata()?;
        Ok(Self {
            file: info.ino(),
            size: info.size(),
            seconds: info.mtime(),
            nanoseconds: info.mtime_nsec(),
        })
    }

    pub fn text(&self) -> String {
        let Self {
            file,
            size,
            seconds,
            nanoseconds,
        } = self;
        format!("{file}-{size}-{seconds}-{nanoseconds}")
    }
}

/// An archive that has been looked into
pub struct Archive {
    /// The file. If it is in another archive, that is a copy.
    pub path: PathBuf,
    /// The place of what is in it
    pub place: PathBuf,
    pub name: String,
    pub format: Format,
    pub tree: Tree,
    pub stamp: Stamp,
    /// The file on the disk that it is in, and how that was
    pub outer: (PathBuf, Stamp),
    pub is_locked: bool,
    pub can_change: bool,
}

impl Archive {
    pub fn is_quick(&self) -> bool {
        self.format == Format::Zip || self.stamp.size < SMALL
    }

    pub fn size(&self) -> u64 {
        self.stamp.size
    }
}

/// Something in an archive
#[derive(Clone)]
pub struct Found {
    pub archive: Arc<Archive>,
    pub node: usize,
    /// Its folders and name in the archive
    pub parts: Vec<String>,
}

impl Found {
    pub fn node(&self) -> &Node {
        &self.archive.tree.nodes[self.node]
    }

    pub fn is_folder(&self) -> bool {
        self.node().kind == Kind::Folder
    }

    /// What it is called outside of the archive
    pub fn name(&self) -> &str {
        match self.node {
            ROOT => &self.archive.name,
            _ => &self.node().name,
        }
    }
}

type Password = Arc<Zeroizing<String>>;

pub struct Store {
    cache: PathBuf,
    archives: Mutex<Vec<Arc<Archive>>>,
    /// By the place of the archive
    passwords: Mutex<HashMap<PathBuf, Password>>,
    /// Copies of archives in archives, by where they are, and the version of the file on the disk
    copies: Mutex<HashMap<(PathBuf, Stamp), PathBuf>>,
    /// So that several requests don't read the same archive at once
    loading: Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>,
}

/// If a thread has failed, what it was working on is still fine, as it is only changed at once.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Store {
    /// `cache` is a folder that only we use.
    pub fn new(cache: PathBuf) -> Self {
        Self {
            cache,
            archives: Mutex::default(),
            passwords: Mutex::default(),
            copies: Mutex::default(),
            loading: Mutex::default(),
        }
    }

    /// What a place is. If it is an archive in another one, `enters` says whether what is in it is
    /// meant, or the archive as a file. A place that ends with `/` always means what is in it.
    pub fn find(&self, place: &str, enters: bool, job: &mut Job) -> Result<Found> {
        let (file, inside) = split(place)?;
        let enters = enters || place.ends_with('/');
        let root = PathBuf::from(format!("{SCHEME}{}", file.display()));
        let outer = (file.clone(), Stamp::of(&file)?);
        let mut archive = self.load(&file, root, &outer, job)?;
        let mut node = ROOT;
        let mut parts = Vec::new();
        let mut levels = 0;
        for (i, name) in inside.iter().enumerate() {
            let child = archive.tree.child(node, name);
            node = child.ok_or_else(|| Trouble::new("gone"))?;
            parts.push(name.clone());
            let is_last = i + 1 == inside.len();
            if matches!(archive.tree.nodes[node].kind, Kind::File(_)) && (enters || !is_last) {
                levels += 1;
                if levels > MAX_LEVELS {
                    return Err(Trouble::new("gone"));
                }
                let place = archive.place.join(parts.join("/"));
                let copy = self.copy_of(&archive, node, &place, job)?;
                archive = self.load(&copy, place, &outer, job)?;
                node = ROOT;
                parts.clear();
            }
        }
        Ok(Found {
            archive,
            node,
            parts,
        })
    }

    /// All archives that a place is in, from the outside to the inside
    pub fn around(&self, place: &str, job: &mut Job) -> Result<Vec<Arc<Archive>>> {
        let mut all = Vec::new();
        let mut place = place.to_owned();
        loop {
            let found = self.find(&place, true, job)?;
            let above = found.archive.place.parent().map(Path::to_owned);
            let is_outer = found.archive.path == found.archive.outer.0;
            all.insert(0, found.archive);
            match above {
                Some(above) if !is_outer => place = above.to_string_lossy().into_owned(),
                _ => return Ok(all),
            }
        }
    }

    fn load(
        &self,
        path: &Path,
        place: PathBuf,
        outer: &(PathBuf, Stamp),
        job: &mut Job,
    ) -> Result<Arc<Archive>> {
        let loading = lock(&self.loading)
            .entry(place.clone())
            .or_default()
            .clone();
        let _loading = lock(&loading);
        let stamp = Stamp::of(path)?;
        {
            let mut archives = lock(&self.archives);
            let is_it = |a: &Arc<Archive>| a.place == place && a.path == path && a.stamp == stamp;
            if let Some(at) = archives.iter().position(is_it) {
                // The oldest go first.
                let archive = archives.remove(at);
                archives.push(archive.clone());
                return Ok(archive);
            }
        }
        let format = Format::of(path)?;
        let password = self.password(&place);
        let password = password.as_ref().map(|p| p.as_str());
        let raws = formats::list(path, format, password, &job.stop)?;
        let is_locked = raws.iter().flatten().any(|raw| raw.is_locked);
        let archive = Arc::new(Archive {
            name: name_of(&place),
            can_change: path == outer.0 && !is_locked && can_change(path, format),
            tree: Tree::new(raws)?,
            path: path.to_owned(),
            place: place.clone(),
            outer: outer.clone(),
            format,
            stamp,
            is_locked,
        });
        let mut archives = lock(&self.archives);
        archives.retain(|a| a.place != place);
        archives.push(archive.clone());
        let surplus = archives.len().saturating_sub(KEPT);
        archives.drain(..surplus);
        Ok(archive)
    }

    /// An archive that is in another one, as a file
    fn copy_of(
        &self,
        archive: &Arc<Archive>,
        node: usize,
        place: &Path,
        job: &mut Job,
    ) -> Result<PathBuf> {
        let key = (place.to_owned(), archive.outer.1);
        if let Some(copy) = lock(&self.copies).get(&key).filter(|c| c.exists()) {
            return Ok(copy.clone());
        }
        let folder = self.new_folder()?;
        let name = name_of(place);
        let item = Item {
            node,
            name: name.clone(),
        };
        if let Err(e) = self.extract(archive, &[item], &folder, job) {
            let _ = fs::remove_dir(&folder);
            return Err(e);
        }
        let copy = folder.join(name);
        // Those of the archive as it was before are of no use any more.
        lock(&self.copies).retain(|(other, stamp), copy| {
            let is_new = other != place || *stamp == archive.outer.1;
            if let (false, Some(folder)) = (is_new, copy.parent()) {
                let _ = fs::remove_dir_all(folder);
            }
            is_new
        });
        lock(&self.copies).insert(key, copy.clone());
        Ok(copy)
    }

    fn new_folder(&self) -> Result<PathBuf> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let folder = self
            .cache
            .join(NEXT.fetch_add(1, Ordering::Relaxed).to_string());
        private_folder(&folder)?;
        Ok(folder)
    }

    pub fn extract(
        &self,
        archive: &Archive,
        items: &[Item],
        to: &Path,
        job: &mut Job,
    ) -> Result<u64> {
        let password = self.password(&archive.place);
        let source = Source {
            path: &archive.path,
            format: archive.format,
            password: password.as_ref().map(|p| p.as_str()),
            tree: &archive.tree,
            bytes: archive.size(),
            name: &archive.name,
        };
        let is_locked = |item: &Item| archive.tree.all_in(item.node).any(|n| n.is_locked);
        if source.password.is_none() && items.iter().any(is_locked) {
            return Err(Trouble::locked());
        }
        if Stamp::of(&archive.path)? != archive.stamp {
            // The numbers in the list are those of something else.
            return Err(Trouble::with(
                "failed",
                "The archive has changed. Try again.",
            ));
        }
        extract(&source, items, to, job)
    }

    fn password(&self, place: &Path) -> Option<Password> {
        lock(&self.passwords).get(place).cloned()
    }

    /// Remember a password, if it is the right one. `place` can be anything in the archive.
    pub fn log_in(&self, place: &str, password: &str, job: &mut Job) -> Result {
        let (path, place) = self.closed(place, job)?;
        formats::check(&path, Format::of(&path)?, password)?;
        let password = Arc::new(Zeroizing::new(password.to_owned()));
        lock(&self.passwords).insert(place, password);
        Ok(())
    }

    /// The first archive on the way to a place that needs a password: its file, and its place
    fn closed(&self, place: &str, job: &mut Job) -> Result<(PathBuf, PathBuf)> {
        let (file, inside) = split(place)?;
        let root = PathBuf::from(format!("{SCHEME}{}", file.display()));
        let mut last = (file, root.clone());
        for count in 0..=inside.len() {
            let mut place = root.clone();
            place.extend(&inside[..count]);
            let text = place.to_string_lossy().into_owned();
            match self.find(&text, true, job) {
                Ok(found) => {
                    let archive = &found.archive;
                    last = (archive.path.clone(), archive.place.clone());
                    if archive.is_locked && self.password(&archive.place).is_none() {
                        break;
                    }
                }
                // Even the names in it are locked.
                Err(e) if e.word == "login" => {
                    if count > 0 {
                        let found = self.find(&text, false, job)?;
                        let copy = self.copy_of(&found.archive, found.node, &place, job)?;
                        last = (copy, place);
                    }
                    break;
                }
                // It is only a file.
                Err(_) => break,
            }
        }
        Ok(last)
    }
}

/// The file on the disk that a place is in, and where in that it is
fn split(place: &str) -> Result<(PathBuf, Vec<String>)> {
    let gone = || Trouble::new("gone");
    let path = place.strip_prefix(SCHEME).ok_or_else(gone)?;
    let mut file = PathBuf::new();
    let mut parts = Path::new(path).components();
    if parts.next() != Some(Component::RootDir) {
        return Err(gone());
    }
    file.push("/");
    loop {
        let Some(Component::Normal(part)) = parts.next() else {
            return Err(gone());
        };
        file.push(part);
        if !file.metadata()?.is_dir() {
            break;
        }
    }
    // Reading from a device or a pipe could take forever.
    if !file.metadata()?.is_file() {
        return Err(Trouble::unsupported("This isn’t an archive"));
    }
    let name = |part: Component| match part {
        Component::Normal(name) => Ok(name.to_string_lossy().into_owned()),
        _ => Err(gone()),
    };
    let inside = parts.map(name).collect::<Result<_>>()?;
    Ok((file, inside))
}

fn name_of(place: &Path) -> String {
    let name = place.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// Whether we can write a new one in its place
fn can_change(path: &Path, format: Format) -> bool {
    let is_writable = |path: &Path| rustix::fs::access(path, Access::WRITE_OK).is_ok();
    format == Format::Zip
        && is_writable(path)
        && path.parent().is_some_and(is_writable)
        // What comes before it, such as a program, would be lost.
        && open_zip(path).is_ok_and(|zip| zip.offset() == 0)
}

fn private_folder(path: &Path) -> Result {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)?;
    Ok(())
}

/// Where copies of archives in archives are
pub fn cache_folder() -> PathBuf {
    let cache = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
    let cache = cache.filter(|c| c.is_absolute());
    let cache = cache.unwrap_or_else(|| folders::home().join(".cache"));
    let cache = cache.join("byo-os").join("archives");
    cache.join(std::process::id().to_string())
}

/// Remove what others of us have left behind that didn't end by themselves.
pub fn clean_up(own: &Path) {
    let Some(all) = own.parent().and_then(|f| fs::read_dir(f).ok()) else {
        return;
    };
    for entry in all.flatten() {
        let pid = entry.file_name().to_str().and_then(|n| n.parse().ok());
        let Some(pid) = pid.and_then(Pid::from_raw) else {
            continue;
        };
        // Our own is from someone who had the same number before.
        let is_ours = entry.path() == own;
        if is_ours || test_kill_process(pid) == Err(rustix::io::Errno::SRCH) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

pub fn describe_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 999.5 && unit + 1 < UNITS.len() {
        size /= 1000.0;
        unit += 1;
    }
    match unit > 0 && size < 9.95 {
        true => format!("{size:.1} {}", UNITS[unit]),
        false => format!("{size:.0} {}", UNITS[unit]),
    }
}

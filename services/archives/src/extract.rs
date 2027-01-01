//! Getting files out of an archive, into a folder that was made for that.
//!
//! An archive can come from anybody. So nothing is written outside of that folder, whatever the
//! names are, and links only come at the end, so that nothing can be written through them. What
//! would fill the disk is asked about first.

use std::collections::HashMap;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::formats::{self, Format, read_target};
use crate::job::Job;
use crate::names::alternatives;
use crate::tree::{Kind, ROOT, Tree};
use crate::trouble::{Result, Trouble};
use byo_kit::tr;

/// What nobody has to be asked about. Tests would take long with that much.
const HARMLESS: u64 = if cfg!(test) { 1 << 20 } else { 1 << 30 };

/// Text gets 10 or 20 times smaller, but nothing useful much more than that.
const USUAL: u64 = 200;

/// What is left for others on a disk
const RESERVE: u64 = 64 << 20;

/// How often to look how much space there is
const LOOK: u64 = 16 << 20;

/// An archive as it is on the disk
pub struct Source<'a> {
    pub path: &'a Path,
    pub format: Format,
    pub password: Option<&'a str>,
    pub tree: &'a Tree,
    pub bytes: u64,
    /// For people
    pub name: &'a str,
}

/// Something to get out of it, and what it is called then
pub struct Item {
    pub node: usize,
    pub name: String,
}

/// A link, and how many folders it may go up
struct Link {
    path: PathBuf,
    depth: usize,
}

#[derive(Default)]
struct Plan {
    /// Where the content with a number belongs. Several can have the same.
    files: HashMap<usize, Vec<(PathBuf, usize)>>,
    /// Links with a target that has to be read first
    unread: HashMap<usize, Vec<Link>>,
    links: Vec<(Link, String)>,
    /// With the time that they get when nothing in them changes any more
    folders: Vec<(PathBuf, Option<u64>)>,
    size: u64,
    left_out: u64,
}

/// Returns how many things were left out. `to` has to be there, and nobody else may use it.
pub fn extract(source: &Source, items: &[Item], to: &Path, job: &mut Job) -> Result<u64> {
    let result = Extraction { source, to, job }.run(items);
    if result.is_err() {
        // It may be asked for again, and half of it is of no use.
        for item in items {
            let path = to.join(&item.name);
            let _ = fs::remove_dir_all(&path).or_else(|_| fs::remove_file(&path));
        }
    }
    result
}

struct Extraction<'a> {
    source: &'a Source<'a>,
    to: &'a Path,
    job: &'a mut Job,
}

impl Extraction<'_> {
    fn run(&mut self, items: &[Item]) -> Result<u64> {
        let mut plan = Plan::default();
        for item in items {
            let node = &self.source.tree.nodes[item.node];
            if matches!(node.kind, Kind::Link(_)) {
                return Err(Trouble::unsupported(tr!(
                    "This item is only a link to another item"
                )));
            }
            if self.to.join(&item.name).symlink_metadata().is_ok() {
                return Err(Trouble::new("exists"));
            }
            if item.node == ROOT {
                plan.left_out += self.source.tree.left_out;
            }
            // What is the only thing in an archive will be on its own.
            let is_alone = item.node == ROOT && node.children.len() == 1;
            let depth = if is_alone { -1 } else { 0 };
            self.plan(&mut plan, item.node, &item.name, self.to, depth)?;
        }
        self.check_size(plan.size)?;
        self.job.expect(plan.size);
        self.read_all(&mut plan)?;
        for (link, target) in std::mem::take(&mut plan.links) {
            if !stays_inside(&target, link.depth) || make_link(&target, &link.path).is_err() {
                plan.left_out += 1;
            }
        }
        // Apps on a Mac are folders.
        let quarantine = quarantine_of(self.source.path);
        for (folder, time) in plan.folders.iter().rev() {
            if let Some(quarantine) = &quarantine {
                set_quarantine(folder, quarantine);
            }
            set_time(&File::open(folder)?, *time);
        }
        Ok(plan.left_out)
    }

    /// Make the folders, and find out where everything else belongs. `depth` is how many folders
    /// `parent` is inside of what will be moved as one.
    fn plan(
        &mut self,
        plan: &mut Plan,
        node: usize,
        name: &str,
        parent: &Path,
        depth: isize,
    ) -> Result {
        let tree = self.source.tree;
        let this = &tree.nodes[node];
        let path = parent.join(name);
        let link = || {
            let path = path.clone();
            // The link would be all that there is.
            let depth = usize::try_from(depth - 1).ok()?;
            Some(Link { path, depth })
        };
        match &this.kind {
            Kind::File(content) => {
                plan.size = plan.size.saturating_add(this.size.unwrap_or(0));
                let files = plan.files.entry(*content).or_default();
                files.push((path, node));
            }
            Kind::Link(target) => match (link(), target) {
                (None, _) => plan.left_out += 1,
                (Some(link), Ok(target)) => plan.links.push((link, target.clone())),
                (Some(link), Err(content)) => {
                    plan.unread.entry(*content).or_default().push(link);
                }
            },
            Kind::Folder => {
                self.job.go_on(0)?;
                let mode = if this.mode == 0 { 0o777 } else { this.mode };
                // Something has to be put into it.
                let make = |path: &Path| DirBuilder::new().mode(mode | 0o700).create(path);
                let (path, ()) = with_free_name(&path, true, make)?;
                plan.folders.push((path.clone(), this.time));
                for child in &this.children {
                    let name = &tree.nodes[*child].name;
                    self.plan(plan, *child, name, &path, depth + 1)?;
                }
            }
        }
        Ok(())
    }

    fn check_size(&self, size: u64) -> Result {
        if self.free().is_some_and(|free| size > free) {
            return Err(self.full(size));
        }
        match size > self.usual() && !self.job.is_sure {
            true => Err(self.strange(size)),
            false => Ok(()),
        }
    }

    fn usual(&self) -> u64 {
        HARMLESS.max(self.source.bytes.saturating_mul(USUAL))
    }

    fn free(&self) -> Option<u64> {
        let disk = rustix::fs::statvfs(self.to).ok()?;
        Some(
            disk.f_bavail
                .saturating_mul(disk.f_frsize)
                .saturating_sub(RESERVE),
        )
    }

    fn full(&self, size: u64) -> Trouble {
        let size = byo_kit::formats::bytes(size);
        Trouble::with(
            "full",
            tr!("Not enough disk space. The contents need {size}.", size),
        )
    }

    fn strange(&self, size: u64) -> Trouble {
        let (name, size) = (self.source.name, byo_kit::formats::bytes(size));
        let small = byo_kit::formats::bytes(self.source.bytes);
        let text = tr!(
            "“{name}” is only {small}, but its contents need {size} or more. It might have been \
             made to fill the disk.",
            name,
            small,
            size
        );
        Trouble::with("ask", text)
    }

    fn read_all(&mut self, plan: &mut Plan) -> Result {
        if plan.files.is_empty() && plan.unread.is_empty() {
            return Ok(());
        }
        let Source {
            path,
            format,
            password,
            ..
        } = *self.source;
        let quarantine = quarantine_of(path);
        let mut written = 0;
        let mut found = Vec::new();
        let Plan {
            files,
            unread,
            links,
            ..
        } = plan;
        let stop = self.job.stop.clone();
        let wanted = |i: usize| files.contains_key(&i) || unread.contains_key(&i);
        formats::each(path, format, password, &stop, &wanted, &mut |i, data| {
            found.push(i);
            if let Some(places) = unread.get(&i) {
                let target = read_target(data)?;
                links.extend(places.iter().map(|link| {
                    let (path, depth) = (link.path.clone(), link.depth);
                    (Link { path, depth }, target.clone())
                }));
                return Ok(());
            }
            let Some(((first, node), others)) = files.get(&i).and_then(|p| p.split_first()) else {
                return Ok(());
            };
            let first = self.write(first, *node, data, &mut written, quarantine.as_deref())?;
            for (path, node) in others {
                let mut copy = File::open(&first)?;
                self.write(path, *node, &mut copy, &mut written, quarantine.as_deref())?;
            }
            Ok(())
        })?;
        match found.len() == files.len() + unread.len() {
            true => Ok(()),
            // It has changed, or says something else about itself than what is there.
            false => Err(Trouble::damaged()),
        }
    }

    fn write(
        &mut self,
        path: &Path,
        node: usize,
        data: &mut dyn Read,
        written: &mut u64,
        quarantine: Option<&[u8]>,
    ) -> Result<PathBuf> {
        let node = &self.source.tree.nodes[node];
        let mode = if node.mode == 0 { 0o666 } else { node.mode };
        let mut options = OpenOptions::new();
        // Never what is there already, and never through a link
        options.write(true).create_new(true).mode(mode | 0o600);
        let (path, mut file) = with_free_name(path, false, |path| options.open(path))?;
        let mut buffer = vec![0; 128 * 1024];
        loop {
            let count = match data.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => count,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.into()),
            };
            file.write_all(&buffer[..count])?;
            self.job.go_on(count as u64)?;
            let before = *written / LOOK;
            *written += count as u64;
            if *written > self.usual() && !self.job.is_sure {
                return Err(self.strange(*written));
            }
            if *written / LOOK > before && self.free() == Some(0) {
                return Err(self.full(*written));
            }
        }
        set_time(&file, node.time);
        if let Some(quarantine) = quarantine {
            set_quarantine(&path, quarantine);
        }
        Ok(path)
    }
}

/// Some disks take `A` and `a` for the same.
fn with_free_name<T>(
    path: &Path,
    is_folder: bool,
    make: impl Fn(&Path) -> io::Result<T>,
) -> Result<(PathBuf, T)> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    for name in alternatives(&name, is_folder) {
        let path = path.with_file_name(name);
        match make(&path) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            result => return Ok(result.map(|made| (path, made))?),
        }
    }
    Err(Trouble::new("exists"))
}

fn make_link(target: &str, path: &Path) -> Result {
    with_free_name(path, false, |path| std::os::unix::fs::symlink(target, path)).map(|_| ())
}

/// Whether a link in a folder that is `depth` folders deep leads to something next to it. Going up
/// is only fine at the start, as after a name one can't know where one is.
fn stays_inside(target: &str, depth: usize) -> bool {
    let mut up = 0;
    let mut has_names = false;
    for part in Path::new(target).components() {
        match part {
            Component::Normal(_) => has_names = true,
            Component::ParentDir if !has_names => up += 1,
            Component::CurDir => {}
            _ => return false,
        }
    }
    !target.is_empty() && up <= depth
}

/// Not all disks can keep every time, which is no reason to stop.
fn set_time(file: &File, time: Option<u64>) {
    let time = time.and_then(|t| SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(t)));
    if let Some(time) = time {
        let _ = file.set_modified(time);
    }
}

/// On a Mac, files from the Internet are marked, and what is in them has to be, too, or one could
/// start a program from there without being asked.
#[cfg(target_os = "macos")]
const QUARANTINE: &str = "com.apple.quarantine";

#[cfg(target_os = "macos")]
pub fn quarantine_of(path: &Path) -> Option<Vec<u8>> {
    let mut value = vec![0; 1024];
    let length = rustix::fs::getxattr(path, QUARANTINE, &mut value[..]).ok()?;
    value.truncate(length);
    Some(value)
}

#[cfg(target_os = "macos")]
pub fn set_quarantine(path: &Path, value: &[u8]) {
    let flags = rustix::fs::XattrFlags::empty();
    let _ = rustix::fs::setxattr(path, QUARANTINE, value, flags);
}

#[cfg(not(target_os = "macos"))]
pub fn quarantine_of(_: &Path) -> Option<Vec<u8>> {
    None
}

#[cfg(not(target_os = "macos"))]
pub fn set_quarantine(_: &Path, _: &[u8]) {}

#[cfg(test)]
mod tests {
    use super::stays_inside;

    #[test]
    fn where_links_lead_to() {
        for (target, depth) in [
            ("a", 0),
            ("a/b", 0),
            ("../a", 1),
            ("../../a", 2),
            ("./a", 0),
        ] {
            assert!(stays_inside(target, depth), "{target}");
        }
        for (target, depth) in [
            ("", 0),
            ("/etc", 5),
            ("..", 0),
            ("../../a", 1),
            ("a/../..", 5),
        ] {
            assert!(!stays_inside(target, depth), "{target}");
        }
    }
}

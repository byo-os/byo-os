//! All files and folders that were found, in as little memory as possible: 40 bytes for each, and its name.
//!
//! There can be millions of them, so there are no paths, only numbers. The names are behind each other in
//! one piece of memory. What is in a folder is a chain, so that something can be moved to another folder by
//! changing a few numbers.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::ops::{AddAssign, SubAssign};
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

use crate::kinds::{COUNT, Kind};

/// Which file or folder: its place in the list of all
pub type Id = u32;
pub const NONE: Id = Id::MAX;
pub const ROOT: Id = 0;

pub const FOLDER: u16 = 1;
/// We may not look into it, or it couldn't be read.
pub const UNREADABLE: u16 = 1 << 1;
/// It is on another volume, and wasn't looked into.
pub const ELSEWHERE: u16 = 1 << 2;
/// The same folder is at another place, too, and is counted there.
pub const TWICE: u16 = 1 << 3;
/// What is in it isn't on this computer.
pub const CLOUD: u16 = 1 << 4;
/// A file with several names
pub const HARD: u16 = 1 << 5;
pub const SYMLINK: u16 = 1 << 6;
/// Nobody has looked into it yet.
pub const WAITING: u16 = 1 << 7;

/// Among the kinds of what is in a folder: something there couldn't be read.
const HAS_UNREADABLE: u16 = 1 << 15;

/// How much something is
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sums {
    /// Bytes on the disk
    pub allocated: u64,
    /// Bytes that one can read
    pub length: u64,
    pub files: u64,
}

/// Which of the two sizes counts
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Measure {
    #[default]
    Allocated,
    Length,
}

impl Sums {
    pub fn size(&self, measure: Measure) -> u64 {
        match measure {
            Measure::Allocated => self.allocated,
            Measure::Length => self.length,
        }
    }
}

impl AddAssign for Sums {
    fn add_assign(&mut self, other: Self) {
        self.allocated = self.allocated.saturating_add(other.allocated);
        self.length = self.length.saturating_add(other.length);
        self.files += other.files;
    }
}

impl SubAssign for Sums {
    fn sub_assign(&mut self, other: Self) {
        self.allocated = self.allocated.saturating_sub(other.allocated);
        self.length = self.length.saturating_sub(other.length);
        self.files = self.files.saturating_sub(other.files);
    }
}

struct Node {
    /// Where its name begins
    name: u32,
    /// A bit for each kind that it is, or that is in it
    kinds: u16,
    flags: u16,
    parent: Id,
    /// The first one in it, and the next one in the same folder
    first: Id,
    next: Id,
    /// How many files are in it. 1 for a file
    files: u32,
    allocated: u64,
    length: u64,
}

/// A file with several names. Only one of them has its size.
struct Hard {
    size: Sums,
    names: Vec<Id>,
    counted: Id,
}

/// What was found in a folder
#[derive(Debug, Default)]
pub struct Batch {
    pub names: Vec<u8>,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, Copy)]
pub struct Entry {
    /// Where its name begins and ends in `names`
    pub name: (usize, usize),
    pub flags: u16,
    pub kind: Kind,
    pub allocated: u64,
    pub length: u64,
    /// The device and the number on it, for folders, and for files with several names
    pub inode: Option<(u64, u64)>,
}

impl Batch {
    pub fn push(&mut self, name: &[u8], entry: Entry) {
        let start = self.names.len();
        self.names.extend_from_slice(name);
        self.entries.push(Entry {
            name: (start, self.names.len()),
            ..entry
        });
    }
}

pub struct Tree {
    /// The path of the first one
    pub root: PathBuf,
    nodes: Vec<Node>,
    names: Vec<u8>,
    kinds: [Sums; COUNT],
    hards: Vec<Hard>,
    /// Where in `hards` files with several names are
    hard_of: HashMap<Id, u32>,
    by_inode: HashMap<(u64, u64), u32>,
}

impl Tree {
    pub fn new(root: PathBuf) -> Self {
        let mut tree = Self {
            root,
            nodes: Vec::new(),
            names: Vec::new(),
            kinds: [Sums::default(); COUNT],
            hards: Vec::new(),
            hard_of: HashMap::new(),
            by_inode: HashMap::new(),
        };
        // Its name is in the path.
        let name = tree.keep_name(b"");
        tree.nodes.push(Node {
            name,
            kinds: 0,
            flags: FOLDER,
            parent: NONE,
            first: NONE,
            next: NONE,
            files: 0,
            allocated: 0,
            length: 0,
        });
        tree
    }

    fn node(&self, id: Id) -> &Node {
        &self.nodes[id as usize]
    }

    fn node_mut(&mut self, id: Id) -> &mut Node {
        &mut self.nodes[id as usize]
    }

    /// Whether there are still numbers for so many more
    pub fn has_space(&self, batch: &Batch) -> bool {
        // Each name has its length before it.
        let names = self.names.len() + batch.names.len() + 2 * batch.entries.len();
        let nodes = self.nodes.len() + batch.entries.len();
        names < u32::MAX as usize && nodes < NONE as usize
    }

    fn keep_name(&mut self, name: &[u8]) -> u32 {
        let start = self.names.len() as u32;
        // No system has longer names than some hundred bytes.
        let name = &name[..name.len().min(usize::from(u16::MAX))];
        self.names.extend((name.len() as u16).to_le_bytes());
        self.names.extend_from_slice(name);
        start
    }

    // -- What there is ------------------------------------------------------------

    pub fn name(&self, id: Id) -> &[u8] {
        if id == ROOT {
            let name = self.root.file_name();
            return name.unwrap_or(self.root.as_os_str()).as_bytes();
        }
        let start = self.node(id).name as usize;
        let length = u16::from_le_bytes([self.names[start], self.names[start + 1]]);
        &self.names[start + 2..start + 2 + usize::from(length)]
    }

    /// To be read by people
    pub fn title(&self, id: Id) -> String {
        String::from_utf8_lossy(self.name(id)).into_owned()
    }

    pub fn path(&self, id: Id) -> PathBuf {
        let mut names = Vec::new();
        let mut at = id;
        while at != ROOT && at != NONE {
            names.push(self.name(at));
            at = self.node(at).parent;
        }
        let mut path = self.root.clone();
        for name in names.iter().rev() {
            path.push(OsStr::from_bytes(name));
        }
        path
    }

    pub fn parent(&self, id: Id) -> Option<Id> {
        Some(self.node(id).parent).filter(|p| *p != NONE)
    }

    pub fn is(&self, id: Id, flag: u16) -> bool {
        self.node(id).flags & flag != 0
    }

    pub fn is_folder(&self, id: Id) -> bool {
        self.is(id, FOLDER)
    }

    pub fn mark(&mut self, id: Id, flag: u16, is_set: bool) {
        match is_set {
            true => self.node_mut(id).flags |= flag,
            false => self.node_mut(id).flags &= !flag,
        }
        if is_set && flag == UNREADABLE {
            self.add_kinds(id, HAS_UNREADABLE);
        }
    }

    /// Whether something in it couldn't be read, or it itself
    pub fn has_unreadable(&self, id: Id) -> bool {
        self.node(id).kinds & HAS_UNREADABLE != 0
    }

    pub fn has_kind(&self, id: Id, kind: Kind) -> bool {
        self.node(id).kinds & kind.bit() != 0
    }

    /// What kind a file is, or all that is in a folder. `None` if there are several.
    pub fn kind(&self, id: Id) -> Option<Kind> {
        Kind::ALL
            .into_iter()
            .find(|k| k.bit() == self.node(id).kinds & !HAS_UNREADABLE)
    }

    pub fn sums(&self, id: Id) -> Sums {
        let node = self.node(id);
        Sums {
            allocated: node.allocated,
            length: node.length,
            files: u64::from(node.files),
        }
    }

    pub fn size(&self, id: Id, measure: Measure) -> u64 {
        self.sums(id).size(measure)
    }

    pub fn has_children(&self, id: Id) -> bool {
        self.node(id).first != NONE
    }

    pub fn children(&self, id: Id) -> impl Iterator<Item = Id> {
        let one = |id: Id| Some(id).filter(|id| *id != NONE);
        std::iter::successors(one(self.node(id).first), move |at| one(self.node(*at).next))
    }

    /// Something and all that is in it, folders before what is in them
    fn walk(&self, id: Id) -> impl Iterator<Item = Id> {
        std::iter::successors(Some(id), move |at| {
            if self.node(*at).first != NONE {
                return Some(self.node(*at).first);
            }
            let mut at = *at;
            while at != id && self.node(at).next == NONE {
                at = self.node(at).parent;
            }
            (at != id).then(|| self.node(at).next)
        })
    }

    /// Whether `id` is `folder`, or somewhere in it
    pub fn is_inside(&self, id: Id, folder: Id) -> bool {
        self.up(id).any(|at| at == folder)
    }

    /// Something, the folder that it is in, and so on
    pub fn up(&self, id: Id) -> impl Iterator<Item = Id> {
        std::iter::successors(Some(id), |at| self.parent(*at))
    }

    /// Whether it is still where it could be found, and not taken out
    pub fn is_there(&self, id: Id) -> bool {
        (id as usize) < self.nodes.len() && self.is_inside(id, ROOT)
    }

    /// How much of each kind is in a folder
    pub fn kinds(&self, id: Id) -> [Sums; COUNT] {
        if id == ROOT {
            return self.kinds;
        }
        let mut kinds = [Sums::default(); COUNT];
        self.each_file(id, |kind, sums| kinds[kind] += sums);
        kinds
    }

    fn each_file(&self, id: Id, mut f: impl FnMut(usize, Sums)) {
        for at in self.walk(id).filter(|at| !self.is_folder(*at)) {
            f(self.kind(at).unwrap_or(Kind::Other) as usize, self.sums(at));
        }
    }

    pub fn child(&self, folder: Id, name: &[u8]) -> Option<Id> {
        self.children(folder).find(|at| self.name(*at) == name)
    }

    /// What is at a path, if that was found
    pub fn find(&self, path: &Path) -> Option<Id> {
        let rest = path.strip_prefix(&self.root).ok()?;
        let mut names = rest.components();
        names.try_fold(ROOT, |at, name| self.child(at, name.as_os_str().as_bytes()))
    }

    // -- What changes -------------------------------------------------------------

    fn add_kinds(&mut self, id: Id, kinds: u16) {
        let mut at = id;
        while at != NONE && self.node(at).kinds & kinds != kinds {
            self.node_mut(at).kinds |= kinds;
            at = self.node(at).parent;
        }
    }

    /// Change the sums of something and of all folders that it is in.
    fn change_up(&mut self, id: Id, sums: Sums, is_more: bool) {
        let mut at = id;
        while at != NONE {
            let mut new = self.sums(at);
            match is_more {
                true => new += sums,
                false => new -= sums,
            }
            let node = self.node_mut(at);
            node.allocated = new.allocated;
            node.length = new.length;
            node.files = u32::try_from(new.files).unwrap_or(u32::MAX);
            at = node.parent;
        }
    }

    /// Add what was found in a folder. `on_folder` gets those that have to be read next.
    pub fn insert(&mut self, folder: Id, batch: &Batch, mut on_folder: impl FnMut(Id)) {
        let mut all = Sums::default();
        let mut kinds = 0;
        let is_there = self.is_there(folder);
        let mut before = NONE;
        for entry in &batch.entries {
            let id = self.nodes.len() as Id;
            let is_folder = entry.flags & FOLDER != 0;
            let name = self.keep_name(&batch.names[entry.name.0..entry.name.1]);
            let sums = match is_folder {
                true => Sums::default(),
                false => Sums {
                    allocated: entry.allocated,
                    length: entry.length,
                    files: 1,
                },
            };
            let bits = if is_folder { 0 } else { entry.kind.bit() };
            // A file with several names gets its size below.
            let is_hard = entry.flags & HARD != 0;
            let own = match is_hard {
                true => Sums {
                    files: 1,
                    ..Sums::default()
                },
                false => sums,
            };
            self.nodes.push(Node {
                name,
                kinds: bits,
                flags: entry.flags,
                parent: folder,
                first: NONE,
                next: NONE,
                files: own.files as u32,
                allocated: own.allocated,
                length: own.length,
            });
            match before {
                NONE => {
                    let first = std::mem::replace(&mut self.node_mut(folder).first, id);
                    self.node_mut(id).next = first;
                }
                before => {
                    let next = std::mem::replace(&mut self.node_mut(before).next, id);
                    self.node_mut(id).next = next;
                }
            }
            before = id;
            all += own;
            kinds |= bits;
            if is_there && !is_folder {
                self.kinds[entry.kind as usize] += own;
            }
            if let (true, Some(inode)) = (is_hard, entry.inode) {
                self.add_hard(id, inode, Sums { files: 0, ..sums });
            }
            if is_folder && entry.flags & (ELSEWHERE | TWICE | CLOUD) == 0 {
                on_folder(id);
            }
        }
        self.change_up(folder, all, true);
        self.add_kinds(folder, kinds);
    }

    fn add_hard(&mut self, id: Id, inode: (u64, u64), size: Sums) {
        let next = self.hards.len() as u32;
        let at = *self.by_inode.entry(inode).or_insert(next);
        if at == next {
            self.hards.push(Hard {
                size,
                names: Vec::new(),
                counted: NONE,
            });
        }
        self.hard_of.insert(id, at);
        let hard = &mut self.hards[at as usize];
        hard.names.push(id);
        let counted = hard.counted;
        if counted == NONE || !self.is_there(counted) {
            self.count_at(at, id);
        }
    }

    /// The size of a file with several names is that of another one of them now.
    fn count_at(&mut self, hard: u32, to: Id) {
        let hard = &mut self.hards[hard as usize];
        let (size, from) = (hard.size, std::mem::replace(&mut hard.counted, to));
        for (id, is_more) in [(from, false), (to, true)] {
            if id == NONE || from == to {
                continue;
            }
            self.change_up(id, size, is_more);
            if self.is_there(id) {
                let kind = self.kind(id).unwrap_or(Kind::Other) as usize;
                match is_more {
                    true => self.kinds[kind] += size,
                    false => self.kinds[kind] -= size,
                }
            }
        }
    }

    /// Those in a folder that have several names
    fn hard_in(&self, id: Id) -> Vec<Id> {
        self.walk(id).filter(|at| self.is(*at, HARD)).collect()
    }

    /// Take something out, with all that is in it. It can be put back with [`Tree::attach`].
    pub fn detach(&mut self, id: Id) {
        let folder = self.node(id).parent;
        if id == ROOT || folder == NONE {
            return;
        }
        self.take_out(id, folder);
        self.renew_kinds(folder);
    }

    /// What there is in a folder, and in those that it is in, after something has gone
    fn renew_kinds(&mut self, folder: Id) {
        let mut at = folder;
        while at != NONE {
            let kinds = self.children(at).fold(0, |all, c| all | self.node(c).kinds);
            let own = if self.is(at, UNREADABLE) {
                HAS_UNREADABLE
            } else {
                0
            };
            let node = self.node_mut(at);
            node.kinds = kinds | own;
            at = node.parent;
        }
    }

    fn take_out(&mut self, id: Id, folder: Id) {
        // What has another name elsewhere is still on the disk, and counted there now.
        for at in self.hard_in(id) {
            let Some(hard) = self.hard_of.get(&at).copied() else {
                continue;
            };
            let found = &self.hards[hard as usize];
            if found.counted != at {
                continue;
            }
            let mut names = found.names.iter().copied();
            let other = names.find(|o| self.is_there(*o) && !self.is_inside(*o, id));
            if let Some(other) = other {
                self.count_at(hard, other);
            }
        }
        if self.is_there(id) {
            let mut kinds = self.kinds;
            self.each_file(id, |kind, sums| kinds[kind] -= sums);
            self.kinds = kinds;
        }
        let next = self.node(id).next;
        let is_first = self.node(folder).first == id;
        let find = || self.children(folder).find(|at| self.node(*at).next == id);
        let before = if is_first { None } else { find() };
        match before {
            Some(before) => self.node_mut(before).next = next,
            None => self.node_mut(folder).first = next,
        }
        let sums = self.sums(id);
        self.change_up(folder, sums, false);
        let node = self.node_mut(id);
        node.parent = NONE;
        node.next = NONE;
    }

    /// Put something that was taken out into a folder.
    pub fn attach(&mut self, id: Id, folder: Id) {
        if self.node(id).parent != NONE || self.is_inside(folder, id) {
            return;
        }
        let first = std::mem::replace(&mut self.node_mut(folder).first, id);
        let node = self.node_mut(id);
        node.parent = folder;
        node.next = first;
        let kinds = node.kinds;
        let sums = self.sums(id);
        self.change_up(folder, sums, true);
        self.add_kinds(folder, kinds);
        if !self.is_there(id) {
            return;
        }
        let mut all = self.kinds;
        self.each_file(id, |kind, sums| all[kind] += sums);
        self.kinds = all;
        // Those that nobody else counts any more
        for at in self.hard_in(id) {
            if let Some(hard) = self.hard_of.get(&at).copied() {
                let counted = self.hards[hard as usize].counted;
                if counted == NONE || !self.is_there(counted) {
                    self.count_at(hard, at);
                }
            }
        }
    }

    pub fn rename(&mut self, id: Id, name: &[u8]) {
        if id != ROOT && self.name(id) != name && self.names.len() + name.len() < u32::MAX as usize
        {
            let name = self.keep_name(name);
            self.node_mut(id).name = name;
        }
    }

    /// Forget what is in a folder, as it is read again. The memory for it isn't used again.
    pub fn clear(&mut self, folder: Id) {
        while self.node(folder).first != NONE {
            let child = self.node(folder).first;
            for id in self.hard_in(child) {
                self.forget_hard(id);
            }
            self.take_out(child, folder);
        }
        self.node_mut(folder).flags &= !(UNREADABLE | WAITING);
        self.renew_kinds(folder);
    }

    fn forget_hard(&mut self, id: Id) {
        let Some(at) = self.hard_of.remove(&id) else {
            return;
        };
        let hard = &self.hards[at as usize];
        let is_counted = hard.counted == id;
        let other = hard.names.iter().copied();
        let other = other.filter(|o| *o != id).find(|o| self.is_there(*o));
        if is_counted && let Some(other) = other {
            self.count_at(at, other);
        }
        let hard = &mut self.hards[at as usize];
        hard.names.retain(|o| *o != id);
        if hard.counted == id {
            // It keeps its size until it is taken out itself.
            hard.counted = NONE;
        }
    }

    /// The folder at a path, which is made if only the one that it is in was found
    pub fn folder_at(&mut self, path: &Path) -> Option<Id> {
        let rest = path.strip_prefix(&self.root).ok()?.to_owned();
        let mut at = ROOT;
        for name in rest.components() {
            let name = name.as_os_str().as_bytes();
            at = match self.child(at, name) {
                Some(id) if self.is_folder(id) => id,
                Some(_) => return None,
                None => {
                    let mut batch = Batch::default();
                    batch.push(name, Entry::folder());
                    let mut new = NONE;
                    self.insert(at, &batch, |id| new = id);
                    new
                }
            };
        }
        Some(at)
    }
}

impl Entry {
    /// Its name comes with [`Batch::push`].
    pub fn folder() -> Self {
        Self {
            name: (0, 0),
            flags: FOLDER,
            kind: Kind::Other,
            allocated: 0,
            length: 0,
            inode: None,
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn file(kind: Kind, allocated: u64) -> Entry {
        Entry {
            flags: 0,
            kind,
            allocated,
            length: allocated / 2,
            ..Entry::folder()
        }
    }

    fn hard(number: u64, allocated: u64) -> Entry {
        Entry {
            flags: HARD,
            inode: Some((1, number)),
            ..file(Kind::Other, allocated)
        }
    }

    /// Put these into a folder. Returns the folders among them.
    pub fn add(tree: &mut Tree, folder: Id, entries: &[(&str, Entry)]) -> Vec<Id> {
        let mut batch = Batch::default();
        for (name, entry) in entries {
            batch.push(name.as_bytes(), *entry);
        }
        let mut folders = Vec::new();
        tree.insert(folder, &batch, |id| folders.push(id));
        folders
    }

    fn names(tree: &Tree, id: Id) -> Vec<String> {
        tree.children(id).map(|c| tree.title(c)).collect()
    }

    #[test]
    fn sums_and_paths() {
        let mut tree = Tree::new("/home/ana".into());
        let folder = Entry::folder();
        let all = [
            ("a", folder),
            ("b.png", file(Kind::Images, 100)),
            ("c", folder),
        ];
        let folders = add(&mut tree, ROOT, &all);
        assert_eq!(names(&tree, ROOT), ["a", "b.png", "c"]);
        let song = file(Kind::Audio, 40);
        let inner = add(&mut tree, folders[0], &[("in", folder), ("x.mp3", song)]);
        add(&mut tree, inner[0], &[("y.mp3", song)]);
        assert_eq!(tree.size(ROOT, Measure::Allocated), 180);
        assert_eq!(tree.size(folders[0], Measure::Length), 40);
        assert_eq!(tree.sums(ROOT).files, 3);
        assert_eq!(tree.kinds(ROOT)[Kind::Audio as usize].allocated, 80);
        assert_eq!(tree.kinds(inner[0])[Kind::Audio as usize].files, 1);
        assert!(tree.has_kind(ROOT, Kind::Audio) && !tree.has_kind(folders[0], Kind::Images));
        assert_eq!(tree.kind(folders[0]), Some(Kind::Audio));
        assert_eq!(tree.kind(ROOT), None);
        let path = Path::new("/home/ana/a/in/y.mp3");
        let found = tree.find(path).unwrap();
        assert_eq!(tree.path(found), path);
        assert_eq!(tree.title(ROOT), "ana");
        assert_eq!(tree.find(Path::new("/home/ana")), Some(ROOT));
        assert_eq!(tree.find(Path::new("/home/ana/a/no")), None);
        assert_eq!(tree.find(Path::new("/home/bea")), None);
        assert_eq!(size_of::<Node>(), 40);
    }

    #[test]
    fn taking_out_and_putting_back() {
        let mut tree = Tree::new("/x".into());
        let folder = Entry::folder();
        let song = file(Kind::Audio, 40);
        let all = [("a", folder), ("m", song), ("trash", folder)];
        let folders = add(&mut tree, ROOT, &all);
        add(&mut tree, folders[0], &[("x", song), ("y", song)]);
        tree.detach(folders[0]);
        assert_eq!(names(&tree, ROOT), ["m", "trash"]);
        assert_eq!(tree.sums(ROOT).allocated, 40);
        assert_eq!(tree.kinds(ROOT)[Kind::Audio as usize].files, 1);
        assert!(!tree.is_there(folders[0]));
        tree.rename(folders[0], b"a 2");
        let trash = tree.folder_at(Path::new("/x/trash/files")).unwrap();
        tree.attach(folders[0], trash);
        assert_eq!(tree.sums(ROOT).allocated, 120);
        assert_eq!(tree.sums(folders[1]).files, 2);
        assert!(tree.find(Path::new("/x/trash/files/a 2/y")).is_some());
        // Not into itself
        tree.detach(folders[0]);
        tree.attach(folders[0], folders[0]);
        assert_eq!(tree.sums(ROOT).allocated, 40);
        assert_eq!(tree.kinds(ROOT)[Kind::Audio as usize].allocated, 40);
        // The one in the middle, and the last one
        let m = tree.find(Path::new("/x/m")).unwrap();
        tree.detach(m);
        tree.detach(folders[1]);
        assert!(!tree.has_children(ROOT));
        assert_eq!(tree.sums(ROOT), Sums::default());
    }

    #[test]
    fn files_with_several_names_count_once() {
        let mut tree = Tree::new("/x".into());
        let folders = add(
            &mut tree,
            ROOT,
            &[("a", Entry::folder()), ("b", Entry::folder())],
        );
        add(
            &mut tree,
            folders[0],
            &[("1", hard(7, 100)), ("2", hard(7, 100))],
        );
        add(
            &mut tree,
            folders[1],
            &[("3", hard(7, 100)), ("4", hard(8, 5))],
        );
        assert_eq!(tree.sums(ROOT).allocated, 105);
        assert_eq!(tree.sums(ROOT).files, 4);
        assert_eq!(tree.sums(folders[0]).allocated, 100);
        // Without the first folder, it is still on the disk.
        tree.detach(folders[0]);
        assert_eq!(tree.sums(ROOT).allocated, 105);
        assert_eq!(tree.sums(folders[1]).allocated, 105);
        assert_eq!(tree.sums(folders[0]).allocated, 0);
        tree.attach(folders[0], ROOT);
        assert_eq!(tree.sums(ROOT).allocated, 105);
        assert_eq!(tree.kinds(ROOT)[Kind::Other as usize].allocated, 105);
        // Without both, nothing is left, and the one that comes back first has it.
        tree.detach(folders[0]);
        tree.detach(folders[1]);
        assert_eq!(tree.sums(ROOT), Sums::default());
        tree.attach(folders[0], ROOT);
        assert_eq!(tree.sums(ROOT).allocated, 100);
        assert_eq!(tree.kinds(ROOT)[Kind::Other as usize].allocated, 100);
        tree.attach(folders[1], ROOT);
        assert_eq!(tree.sums(ROOT).allocated, 105);
    }

    #[test]
    fn reading_again() {
        let mut tree = Tree::new("/x".into());
        let folders = add(
            &mut tree,
            ROOT,
            &[("a", Entry::folder()), ("b", Entry::folder())],
        );
        add(
            &mut tree,
            folders[0],
            &[("1", hard(7, 100)), ("m", file(Kind::Audio, 3))],
        );
        add(&mut tree, folders[1], &[("2", hard(7, 100))]);
        tree.mark(folders[0], UNREADABLE, true);
        assert!(tree.has_unreadable(ROOT));
        tree.clear(folders[0]);
        assert!(!tree.has_children(folders[0]) && !tree.has_unreadable(folders[0]));
        assert_eq!(tree.sums(folders[0]), Sums::default());
        assert_eq!(tree.sums(folders[1]).allocated, 100);
        assert_eq!(tree.kinds(ROOT)[Kind::Audio as usize], Sums::default());
        add(&mut tree, folders[0], &[("1", hard(7, 100))]);
        assert_eq!(tree.sums(ROOT).allocated, 100);
        assert_eq!(tree.sums(ROOT).files, 2);
        tree.clear(ROOT);
        assert_eq!(tree.sums(ROOT), Sums::default());
        add(&mut tree, ROOT, &[("1", hard(7, 100))]);
        assert_eq!(tree.sums(ROOT).allocated, 100);
        assert_eq!(tree.kinds(ROOT)[Kind::Other as usize].allocated, 100);
    }
}

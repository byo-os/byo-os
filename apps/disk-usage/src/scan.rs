//! Reading folders, with several threads at once. What they have found is in the tree at once, which whoever
//! draws it can look at meanwhile.

use std::collections::HashSet;
use std::io;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use crate::kinds::{Kind, Kinds};
use crate::system::{Rules, Verdict};
use crate::tree::{
    Batch, CLOUD, ELSEWHERE, Entry, FOLDER, HARD, Id, ROOT, SYMLINK, TWICE, Tree, UNREADABLE,
    WAITING,
};

/// How many threads read. More don't help, as they wait for each other.
const MOST: usize = 8;

pub struct State {
    pub tree: Tree,
    /// It is another one whenever something is different.
    pub version: u64,
    pub is_over: bool,
    /// It was stopped before all was read.
    pub is_partial: bool,
    /// The folders that have to be read. The last one is the next, so there are never too many.
    waiting: Vec<Id>,
    /// How many are being read now
    busy: usize,
    /// Folders that were found already
    seen: HashSet<(u64, u64)>,
}

pub struct Scan {
    state: Mutex<State>,
    wake: Condvar,
    /// Another number for each time that something is read. Threads that are from before have to end.
    run: AtomicU64,
    crosses: bool,
}

impl Scan {
    /// Begin to read a folder. It says nothing when it is done, see [`State::is_over`].
    pub fn start(root: PathBuf, crosses: bool) -> Arc<Self> {
        let scan = Arc::new(Self {
            state: Mutex::new(State {
                tree: Tree::new(root),
                version: 0,
                is_over: false,
                is_partial: false,
                waiting: Vec::new(),
                busy: 0,
                seen: HashSet::new(),
            }),
            wake: Condvar::new(),
            run: AtomicU64::new(0),
            crosses,
        });
        scan.again(ROOT);
        scan
    }

    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Read a folder once more. Everything else stays.
    pub fn again(self: &Arc<Self>, folder: Id) {
        let mut state = self.lock();
        let run = self.run.fetch_add(1, Ordering::Relaxed) + 1;
        match folder {
            // Nothing of the old one is needed, not even its memory. Numbers mean something else then.
            ROOT => state.tree = Tree::new(state.tree.root.clone()),
            folder => state.tree.clear(folder),
        }
        state.tree.mark(folder, WAITING, true);
        state.waiting = vec![folder];
        state.busy = 0;
        state.seen.clear();
        state.is_over = false;
        // What was missing elsewhere still is.
        state.is_partial &= folder != ROOT;
        state.version += 1;
        drop(state);
        let count = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(2, MOST));
        let scan = self.clone();
        std::thread::spawn(move || {
            // Even this can take long if a server doesn't answer.
            let Some(rules) = scan.prepare(run) else {
                return;
            };
            let rules = Arc::new(rules);
            for _ in 1..count {
                let (scan, rules) = (scan.clone(), rules.clone());
                std::thread::spawn(move || scan.work(run, &rules));
            }
            scan.work(run, &rules);
        });
    }

    /// Find out where it really is, and what it may look at.
    fn prepare(&self, run: u64) -> Option<Rules> {
        let root = self.lock().tree.root.clone();
        let real = std::fs::canonicalize(&root);
        let rules = real.and_then(|real| Ok((Rules::new(&real, self.crosses)?, real)));
        let mut state = self.lock();
        if self.is_old(run) {
            return None;
        }
        match rules {
            Ok((rules, real)) => {
                state.tree.root = real;
                Some(rules)
            }
            Err(e) => {
                tracing::info!("can't read {}: {e}", root.display());
                for id in std::mem::take(&mut state.waiting) {
                    state.tree.mark(id, WAITING, false);
                    state.tree.mark(id, UNREADABLE, true);
                }
                state.is_over = true;
                state.version += 1;
                None
            }
        }
    }

    /// End it. What was found stays.
    pub fn stop(&self) {
        let mut state = self.lock();
        self.run.fetch_add(1, Ordering::Relaxed);
        if !state.is_over {
            state.is_over = true;
            state.is_partial = true;
            state.version += 1;
        }
        state.waiting = Vec::new();
        state.seen = HashSet::new();
        self.wake.notify_all();
    }

    fn is_old(&self, run: u64) -> bool {
        self.run.load(Ordering::Relaxed) != run
    }

    fn work(&self, run: u64, rules: &Rules) {
        let mut kinds = Kinds::default();
        let mut state = self.lock();
        loop {
            // Once it is another one, nothing here is ours any more.
            if self.is_old(run) || state.is_over {
                return;
            }
            let Some(folder) = state.waiting.pop() else {
                if state.busy == 0 {
                    state.is_over = true;
                    state.seen = HashSet::new();
                    state.version += 1;
                    self.wake.notify_all();
                    return;
                }
                state = self
                    .wake
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
                continue;
            };
            state.busy += 1;
            let path = state.tree.path(folder);
            drop(state);
            let found = read(&path, rules, &mut kinds, || self.is_old(run));
            state = self.lock();
            if self.is_old(run) {
                return;
            }
            state.busy -= 1;
            state.keep(folder, found);
            // Some may wait for more to do, or for the end.
            self.wake.notify_all();
        }
    }
}

impl State {
    fn keep(&mut self, folder: Id, found: io::Result<Batch>) {
        self.version += 1;
        self.tree.mark(folder, WAITING, false);
        let mut batch = match found {
            Ok(batch) if self.tree.has_space(&batch) => batch,
            Ok(_) => {
                self.is_partial = true;
                return self.tree.mark(folder, WAITING, true);
            }
            Err(_) => return self.tree.mark(folder, UNREADABLE, true),
        };
        for entry in &mut batch.entries {
            let is_read = entry.flags & (FOLDER | ELSEWHERE | TWICE | CLOUD) == FOLDER;
            // Some volumes have no numbers for their files.
            let inode = entry.inode.filter(|(_, number)| *number != 0 && is_read);
            if inode.is_some_and(|inode| !self.seen.insert(inode)) {
                entry.flags |= TWICE;
            }
        }
        let waiting = &mut self.waiting;
        let mut new = Vec::new();
        self.tree.insert(folder, &batch, |id| new.push(id));
        // The first one is the next.
        waiting.extend(new.iter().rev());
        for id in new {
            self.tree.mark(id, WAITING, true);
        }
    }
}

/// What is in a folder. This never follows a link.
fn read(
    path: &Path,
    rules: &Rules,
    kinds: &mut Kinds,
    is_old: impl Fn() -> bool,
) -> io::Result<Batch> {
    let mut batch = Batch::default();
    for (i, file) in std::fs::read_dir(path)?.enumerate() {
        // Some folders have millions of files.
        if i % 1024 == 1023 && is_old() {
            break;
        }
        // It would say the same again and again.
        let Ok(file) = file else {
            break;
        };
        let name = file.file_name();
        let name = name.as_bytes();
        // It can be gone by now.
        let Ok(info) = file.metadata() else {
            continue;
        };
        let inode = Some((info.dev(), info.ino()));
        if info.is_dir() {
            let flags = match rules.judge(path, name, &info) {
                Verdict::Read => FOLDER,
                Verdict::Elsewhere => FOLDER | ELSEWHERE,
                Verdict::Twice => FOLDER | TWICE,
                Verdict::Cloud => FOLDER | CLOUD,
            };
            let folder = Entry {
                flags,
                inode,
                ..Entry::folder()
            };
            batch.push(name, folder);
            continue;
        }
        let is_link = info.is_symlink();
        let is_hard = info.is_file() && info.nlink() > 1 && info.ino() != 0;
        let kind = match info.is_file() {
            #[cfg(target_os = "wasi")]
            true => kinds.of(name, false),
            #[cfg(not(target_os = "wasi"))]
            true => kinds.of(name, info.mode() & 0o111 != 0),
            false => Kind::Other,
        };
        let file = Entry {
            flags: if is_link { SYMLINK } else { 0 } | if is_hard { HARD } else { 0 },
            kind,
            // Always in units of 512 bytes, whatever those of the volume are
            #[cfg(target_os = "wasi")]
            allocated: info.len(),
            #[cfg(not(target_os = "wasi"))]
            allocated: info.blocks().saturating_mul(512),
            length: if info.is_file() || is_link {
                info.len()
            } else {
                0
            },
            inode: inode.filter(|_| is_hard),
            ..Entry::folder()
        };
        batch.push(name, file);
    }
    Ok(batch)
}

#[cfg(test)]
pub mod tests {
    use std::fs;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::tree::Measure;

    /// A folder for a test, which goes with it
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("byo-usage-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            // Where it really is, as `/tmp` is a link on a Mac.
            Self(fs::canonicalize(path).unwrap())
        }

        pub fn write(&self, name: &str, length: usize) {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, vec![1; length]).unwrap();
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    pub fn wait(scan: &Scan) {
        let start = Instant::now();
        while !scan.lock().is_over {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "it takes too long"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn everything_is_found_once() {
        let folder = Folder::new("scan");
        folder.write("a/b/song.mp3", 1000);
        folder.write("a/film.mp4", 3000);
        folder.write("one", 10);
        for i in 0..200 {
            folder.write(&format!("many/{i}/x.txt"), 1);
        }
        fs::hard_link(folder.0.join("a/film.mp4"), folder.0.join("many/again.mp4")).unwrap();
        // A link to where it is itself
        std::os::unix::fs::symlink(&folder.0, folder.0.join("a/loop")).unwrap();
        let scan = Scan::start(folder.0.clone(), false);
        wait(&scan);
        let state = scan.lock();
        let tree = &state.tree;
        let link = fs::symlink_metadata(folder.0.join("a/loop")).unwrap().len();
        assert_eq!(tree.size(ROOT, Measure::Length), 4210 + link);
        assert_eq!(tree.sums(ROOT).files, 205);
        assert_eq!(tree.kinds(ROOT)[Kind::Videos as usize].length, 3000);
        assert!(!state.is_partial && !tree.has_unreadable(ROOT));
        assert!(tree.children(ROOT).all(|id| !tree.is(id, WAITING)));
        let found = tree.find(&folder.0.join("a/loop")).unwrap();
        assert!(tree.is(found, SYMLINK) && !tree.is_folder(found));
    }

    #[test]
    fn a_folder_again() {
        let folder = Folder::new("again");
        folder.write("a/x", 100);
        folder.write("b/y", 7);
        let scan = Scan::start(folder.0.clone(), false);
        wait(&scan);
        folder.write("a/in/z", 50);
        folder.write("b/new", 1000);
        let a = scan.lock().tree.find(&folder.0.join("a")).unwrap();
        scan.again(a);
        wait(&scan);
        assert_eq!(scan.lock().tree.size(ROOT, Measure::Length), 157);
        // A thread that isn't needed any more changes nothing.
        scan.again(ROOT);
        scan.stop();
        let version = scan.lock().version;
        std::thread::sleep(Duration::from_millis(30));
        let state = scan.lock();
        assert!(state.is_over && state.version == version);
    }

    #[test]
    fn nothing_there() {
        let scan = Scan::start("/there/is/no/such/folder".into(), false);
        wait(&scan);
        let state = scan.lock();
        assert!(state.tree.is(ROOT, UNREADABLE) && !state.tree.is(ROOT, WAITING));
    }
}

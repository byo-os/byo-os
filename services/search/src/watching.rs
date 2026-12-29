//! Hears of changes while they happen. That is only a hint: some are missed, such as those that other computers make, so
//! all folders are looked at from time to time as well.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub enum Hint {
    /// Something is new, different or gone.
    Entry(PathBuf),
    Moved {
        from: PathBuf,
        to: PathBuf,
    },
    /// Too much has happened to say what.
    Everything,
}

pub use system::Watcher;

#[cfg(target_os = "linux")]
mod system {
    use std::collections::HashMap;
    use std::ffi::{CStr, OsStr};
    use std::io;
    use std::mem::MaybeUninit;
    use std::os::fd::OwnedFd;
    use std::os::unix::ffi::OsStrExt as _;
    use std::sync::{Arc, Mutex, MutexGuard};

    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};

    use super::*;

    #[derive(Default)]
    struct Watched {
        paths: HashMap<i32, PathBuf>,
        numbers: HashMap<PathBuf, i32>,
    }

    /// One watch for each folder. The kernel has only so many for all programs of a person, so we take at most half of them.
    pub struct Watcher {
        fd: Arc<OwnedFd>,
        watched: Arc<Mutex<Watched>>,
        most: usize,
    }

    fn lock(watched: &Mutex<Watched>) -> MutexGuard<'_, Watched> {
        watched.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn most() -> usize {
        let text = std::fs::read_to_string("/proc/sys/fs/inotify/max_user_watches");
        let number = text.ok().and_then(|t| t.trim().parse::<usize>().ok());
        number.unwrap_or(8192) / 2
    }

    impl Watcher {
        pub fn new(_root: &Path, tell: impl Fn(Hint) + Send + 'static) -> Option<Self> {
            let fd = inotify::init(CreateFlags::CLOEXEC);
            let fd = fd
                .inspect_err(|e| tracing::warn!("can't see when files change: {e}"))
                .ok()?;
            let watcher = Self {
                fd: Arc::new(fd),
                watched: Arc::default(),
                most: most(),
            };
            let (fd, watched) = (watcher.fd.clone(), watcher.watched.clone());
            std::thread::spawn(move || {
                if let Err(e) = listen(&fd, &watched, tell) {
                    tracing::warn!("no longer seeing when files change: {e}");
                }
            });
            Some(watcher)
        }

        #[must_use]
        pub fn with_most(mut self, most: usize) -> Self {
            self.most = most;
            self
        }

        /// Returns whether we hear of changes in a folder now. What is in the folders in it needs its own.
        pub fn add(&self, folder: &Path) -> bool {
            let mut watched = lock(&self.watched);
            if watched.numbers.contains_key(folder) {
                return true;
            }
            if watched.numbers.len() >= self.most {
                return false;
            }
            let flags = WatchFlags::CLOSE_WRITE
                | WatchFlags::MOVED_FROM
                | WatchFlags::MOVED_TO
                | WatchFlags::CREATE
                | WatchFlags::DELETE
                | WatchFlags::ONLYDIR
                | WatchFlags::DONT_FOLLOW
                | WatchFlags::EXCL_UNLINK;
            let Ok(number) = inotify::add_watch(&*self.fd, folder, flags) else {
                return false;
            };
            // It is the same folder as before, with another name.
            if let Some(old) = watched.paths.insert(number, folder.to_owned()) {
                watched.numbers.remove(&old);
            }
            watched.numbers.insert(folder.to_owned(), number);
            true
        }

        /// A folder is gone, or doesn't matter any more, and so are those in it.
        pub fn forget(&self, folder: &Path) {
            let mut watched = lock(&self.watched);
            let gone: Vec<(PathBuf, i32)> = watched
                .numbers
                .extract_if(|p, _| p.starts_with(folder))
                .collect();
            for (_, number) in gone {
                watched.paths.remove(&number);
                // If it was deleted, that has happened already.
                let _ = inotify::remove_watch(&*self.fd, number);
            }
        }

        /// The watches stay with the folder.
        pub fn renamed(&self, from: &Path, to: &Path) {
            let mut watched = lock(&self.watched);
            let moved: Vec<(PathBuf, i32)> = watched
                .numbers
                .extract_if(|p, _| p.starts_with(from))
                .collect();
            for (path, number) in moved {
                let Ok(rest) = path.strip_prefix(from) else {
                    continue;
                };
                // Joining nothing would add a slash.
                let new = if rest.as_os_str().is_empty() {
                    to.to_owned()
                } else {
                    to.join(rest)
                };
                watched.paths.insert(number, new.clone());
                watched.numbers.insert(new, number);
            }
        }
    }

    fn listen(fd: &OwnedFd, watched: &Mutex<Watched>, tell: impl Fn(Hint)) -> io::Result<()> {
        let mut buffer = vec![MaybeUninit::uninit(); 64 * 1024];
        let mut reader = inotify::Reader::new(fd, &mut buffer);
        // What was moved away. Where to comes right after it, unless we don't watch that.
        let mut moved: Option<(u32, PathBuf)> = None;
        loop {
            if moved.is_some() && reader.is_buffer_empty() {
                let time = Timespec {
                    tv_sec: 0,
                    tv_nsec: 50_000_000,
                };
                let has_more = poll(&mut [PollFd::new(fd, PollFlags::IN)], Some(&time));
                if has_more.is_ok_and(|n| n == 0)
                    && let Some((_, from)) = moved.take()
                {
                    tell(Hint::Entry(from));
                }
            }
            let event = match reader.next() {
                Ok(event) => event,
                Err(rustix::io::Errno::INTR) => continue,
                Err(e) => return Err(e.into()),
            };
            let flags = event.events();
            if flags.contains(ReadFlags::QUEUE_OVERFLOW) {
                moved = None;
                tell(Hint::Everything);
                continue;
            }
            if flags.contains(ReadFlags::IGNORED) {
                let mut watched = lock(watched);
                if let Some(path) = watched.paths.remove(&event.wd()) {
                    watched.numbers.remove(&path);
                }
                continue;
            }
            let folder = lock(watched).paths.get(&event.wd()).cloned();
            let name = event
                .file_name()
                .map(CStr::to_bytes)
                .filter(|n| !n.is_empty());
            let (Some(folder), Some(name)) = (folder, name) else {
                continue;
            };
            let path = folder.join(OsStr::from_bytes(name));
            let before = moved.take();
            if flags.contains(ReadFlags::MOVED_TO)
                && let Some((cookie, from)) = &before
                && *cookie == event.cookie()
            {
                tell(Hint::Moved {
                    from: from.clone(),
                    to: path,
                });
                continue;
            }
            if let Some((_, from)) = before {
                tell(Hint::Entry(from));
            }
            match flags.contains(ReadFlags::MOVED_FROM) {
                true => moved = Some((event.cookie(), path)),
                false => tell(Hint::Entry(path)),
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use std::fs;
        use std::sync::mpsc::channel;
        use std::time::Duration;

        use super::*;

        #[test]
        fn what_happens() {
            let root = crate::db::tests::folder("watching");
            fs::create_dir_all(root.join("a/b")).unwrap();
            let (sender, hints) = channel();
            let tell = move |hint| drop(sender.send(hint));
            let Some(watcher) = Watcher::new(&root, tell) else {
                eprintln!("skipped, as there are no watches left");
                return;
            };
            let watcher = watcher.with_most(2);
            assert!(watcher.add(&root) && watcher.add(&root.join("a")));
            assert!(watcher.add(&root) && !watcher.add(&root.join("a/b")));
            let next = || hints.recv_timeout(Duration::from_secs(10)).unwrap();
            fs::write(root.join("a/file"), "x").unwrap();
            // It is new, and then it is finished.
            assert_eq!(next(), Hint::Entry(root.join("a/file")));
            assert_eq!(next(), Hint::Entry(root.join("a/file")));
            fs::rename(root.join("a"), root.join("c")).unwrap();
            let moved = Hint::Moved {
                from: root.join("a"),
                to: root.join("c"),
            };
            assert_eq!(next(), moved);
            watcher.renamed(&root.join("a"), &root.join("c"));
            // To where nobody looks
            fs::rename(root.join("c/file"), root.join("c/b/file")).unwrap();
            assert_eq!(next(), Hint::Entry(root.join("c/file")));
            watcher.forget(&root.join("c"));
            assert!(watcher.add(&root.join("c/b")));
            fs::remove_dir_all(root).unwrap();
        }
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::sync::Mutex;

    use byo_kit::watch::Watch;

    use super::*;

    /// The system tells about a folder with all that is in it.
    pub struct Watcher {
        _watch: Mutex<Watch>,
    }

    impl Watcher {
        pub fn new(root: &Path, tell: impl Fn(Hint) + Send + 'static) -> Option<Self> {
            let mut watch = Watch::new(move |paths| match paths.is_empty() {
                true => tell(Hint::Everything),
                false => paths.into_iter().map(Hint::Entry).for_each(&tell),
            })?;
            watch.tree(root);
            Some(Self {
                _watch: Mutex::new(watch),
            })
        }

        #[must_use]
        pub fn with_most(self, _: usize) -> Self {
            self
        }

        pub fn add(&self, _: &Path) -> bool {
            true
        }

        pub fn forget(&self, _: &Path) {}

        pub fn renamed(&self, _: &Path, _: &Path) {}
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod system {
    use super::*;

    pub struct Watcher;

    impl Watcher {
        pub fn new(_: &Path, _: impl Fn(Hint) + Send + 'static) -> Option<Self> {
            None
        }

        #[must_use]
        pub fn with_most(self, _: usize) -> Self {
            self
        }

        pub fn add(&self, _: &Path) -> bool {
            false
        }

        pub fn forget(&self, _: &Path) {}

        pub fn renamed(&self, _: &Path, _: &Path) {}
    }
}

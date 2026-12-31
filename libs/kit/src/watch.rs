//! Hearing of it when something in a folder changes. Only for programs that want the feature `watch`, as it needs a crate.
//! In a browser, only the program itself changes its files, so there is nothing to hear.

#[cfg(target_os = "wasi")]
pub use nothing::Watch;
#[cfg(not(target_os = "wasi"))]
pub use system::Watch;

#[cfg(target_os = "wasi")]
mod nothing {
    use std::path::{Path, PathBuf};

    pub struct Watch(());

    impl Watch {
        pub fn new(_tell: impl FnMut(Vec<PathBuf>) + Send + 'static) -> Option<Self> {
            None
        }

        pub fn folder(&mut self, _path: &Path) {}

        pub fn tree(&mut self, _path: &Path) {}

        pub fn forget(&mut self, _path: &Path) {}
    }
}

#[cfg(not(target_os = "wasi"))]
mod system {
    use std::path::{Path, PathBuf};

    use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher as _};

    /// It is over once this is gone.
    pub struct Watch(RecommendedWatcher);

    impl Watch {
        /// Nothing is watched yet. `tell` gets the paths that have changed, or none if nobody knows which. It is called from
        /// another thread.
        pub fn new(mut tell: impl FnMut(Vec<PathBuf>) + Send + 'static) -> Option<Self> {
            let watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
                // Reading is no change, and we do it ourselves.
                if let Ok(event) = event
                    && !event.kind.is_access()
                {
                    tell(event.paths);
                }
            });
            watcher
                .inspect_err(|e| tracing::warn!("can't see when folders change: {e}"))
                .ok()
                .map(Self)
        }

        /// What is in a folder, but not in the folders in it. One that isn't there can't be watched.
        pub fn folder(&mut self, path: &Path) {
            self.add(path, RecursiveMode::NonRecursive);
        }

        /// A folder with all that is in it
        pub fn tree(&mut self, path: &Path) {
            self.add(path, RecursiveMode::Recursive);
        }

        fn add(&mut self, path: &Path, mode: RecursiveMode) {
            let Err(e) = self.0.watch(path, mode) else {
                return;
            };
            // Many have folders that aren't there.
            match path.is_dir() {
                true => tracing::warn!("can't watch {}: {e}", path.display()),
                false => tracing::debug!("can't watch {}: {e}", path.display()),
            }
        }

        pub fn forget(&mut self, path: &Path) {
            let _ = self.0.unwatch(path);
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
    fn what_changes() {
        let folder = std::env::temp_dir().join(format!("byo-kit-watch-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        // On a Mac, the folder for this is a link.
        let folder = folder.canonicalize().unwrap();
        let (sender, changes) = channel();
        let mut watch = Watch::new(move |paths| drop(sender.send(paths))).unwrap();
        watch.folder(&folder.join("not there"));
        watch.folder(&folder);
        let file = folder.join("a");
        fs::write(&file, "x").unwrap();
        let paths = changes.recv_timeout(Duration::from_secs(20)).unwrap();
        assert_eq!(paths, [file]);
        drop(watch);
        fs::remove_dir_all(folder).unwrap();
    }
}

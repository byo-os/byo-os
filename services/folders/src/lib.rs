//! Folders with members, who each choose whether to open them from afar or to keep them on their device. See `FOLDERS.md`.

pub mod afar;
pub mod config;
pub mod leave;
pub mod manager;
pub mod places;
pub mod service;
pub mod store;
pub mod sync;

#[cfg(test)]
pub mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A folder that is gone after the test
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Self {
            Self::within(&std::env::temp_dir(), name)
        }

        pub fn within(base: &Path, name: &str) -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let next = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("byo-folders-{name}-{}-{next}", std::process::id());
            let path = base.join(name);
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path.canonicalize().unwrap())
        }

        pub fn at(&self, path: &str) -> PathBuf {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            path
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

//! Writing files so that whoever reads one finds either the old or the new one, even if the power fails.

use std::fs::{self, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;

/// Write a file that belongs to a program: what it remembers, or what it has fetched. Others can't read it. Its folder is
/// made if it isn't there.
pub fn store(path: &Path, data: impl AsRef<[u8]>) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    replace(path, data.as_ref(), 0o600, None)
}

/// Write a file of the person, in a folder that is there. Whoever could read it before still can, and links to it stay links.
pub fn write(path: &Path, data: impl AsRef<[u8]>) -> io::Result<()> {
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let old = fs::metadata(&path).ok().map(|i| i.permissions());
    replace(&path, data.as_ref(), 0o666, old)
}

fn replace(path: &Path, data: &[u8], mode: u32, old: Option<Permissions>) -> io::Result<()> {
    let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let name = name.to_string_lossy();
    let new = path.with_file_name(format!(".{name}.{}.new", std::process::id()));
    // One that is left from a crash could have other permissions.
    let _ = fs::remove_file(&new);
    let mut options = OpenOptions::new();
    let mut file = options.write(true).create_new(true).mode(mode).open(&new)?;
    let mut write = || {
        if let Some(old) = &old {
            // Not every disk has them.
            let _ = file.set_permissions(old.clone());
        }
        file.write_all(data)?;
        file.sync_all()?;
        fs::rename(&new, path)
    };
    write().inspect_err(|_| {
        let _ = fs::remove_file(&new);
    })
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    use std::path::PathBuf;

    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("byo-kit-files-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn names(&self) -> Vec<String> {
            let all = fs::read_dir(&self.0).unwrap().flatten();
            let mut all: Vec<_> = all
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            all.sort();
            all
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn files_of_programs() {
        let folder = Folder::new("store");
        let path = folder.0.join("new/a.txt");
        store(&path, "one").unwrap();
        store(&path, b"two").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        assert_eq!(mode(&path), 0o600);
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn files_of_people() {
        let folder = Folder::new("write");
        let (path, link) = (folder.0.join("a.txt"), folder.0.join("link"));
        write(&path, "one").unwrap();
        fs::set_permissions(&path, Permissions::from_mode(0o640)).unwrap();
        symlink("a.txt", &link).unwrap();
        write(&link, "two").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        assert_eq!(mode(&path), 0o640);
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        // A folder that is gone may be on a disk that isn't there now.
        assert!(write(&folder.0.join("gone/a.txt"), "x").is_err());
        assert_eq!(folder.names(), ["a.txt", "link"]);
        // One can't put a file where a folder is, and nothing is left behind.
        fs::create_dir(folder.0.join("b")).unwrap();
        assert!(write(&folder.0.join("b"), "x").is_err());
        assert_eq!(folder.names(), ["a.txt", "b", "link"]);
    }
}

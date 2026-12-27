//! A folder for sockets that only we can look into.

use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

/// The names of sockets can't be longer than about 100 bytes, and `ssh` adds a few of its own to them.
const LONGEST: usize = 50;

/// `name` in the folder that the system has for such things, or else in `/tmp`, such as on a Mac
pub fn private(name: &str) -> io::Result<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let runtime = runtime.filter(|r| r.is_absolute() && r.is_dir());
    let path = match runtime.map(|r| r.join(name)) {
        Some(path) if path.as_os_str().len() <= LONGEST => path,
        // SAFETY: This only returns a number.
        _ => PathBuf::from(format!("/tmp/{name}-{}", unsafe { libc::geteuid() })),
    };
    make(&path)?;
    Ok(path)
}

/// Make a folder that nobody else can look into. If there is one that isn't like that, someone else may have
/// put it there.
pub fn make(path: &Path) -> io::Result<()> {
    match std::fs::DirBuilder::new().mode(0o700).create(path) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    let found = std::fs::symlink_metadata(path)?;
    // SAFETY: As above.
    let is_own = found.uid() == unsafe { libc::geteuid() };
    match found.is_dir() && is_own && found.mode() & 0o077 == 0 {
        true => Ok(()),
        false => Err(io::Error::other(format!(
            "{} belongs to someone else, or others can open it",
            path.display()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn only_folders_of_our_own() {
        let path = std::env::temp_dir().join(format!("byo-private-{}", std::process::id()));
        make(&path).unwrap();
        make(&path).unwrap();
        std::fs::set_permissions(&path, PermissionsExt::from_mode(0o755)).unwrap();
        assert!(make(&path).is_err());
        let link = path.with_extension("link");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(make(&link).is_err());
        std::fs::remove_file(link).unwrap();
        std::fs::remove_dir(path).unwrap();
    }
}

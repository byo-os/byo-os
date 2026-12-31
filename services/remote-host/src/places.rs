//! Where the parts of this find each other. It doesn't depend on variables that are different when someone comes over SSH, such as
//! `XDG_RUNTIME_DIR`.

use std::fs::DirBuilder;
use std::io;
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};

use byo_kit::folders;
use byo_remote_frames::messages::Kind;

/// A folder that nobody else may look into. Whoever can connect to what is in it can control the computer.
pub fn folder() -> io::Result<PathBuf> {
    let path = folders::home().join(".local/share/byo-os/remote");
    make(&path)?;
    Ok(path)
}

fn make(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match DirBuilder::new().mode(0o700).create(path) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    let found = std::fs::symlink_metadata(path)?;
    // SAFETY: It can't fail.
    let user = unsafe { libc::geteuid() };
    if !found.is_dir() || found.uid() != user {
        return Err(io::Error::other(format!("{} isn't ours", path.display())));
    }
    if found.mode() & 0o077 != 0 {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

pub fn socket(folder: &Path, kind: Kind) -> PathBuf {
    folder.join(match kind {
        Kind::Session => "session",
        Kind::Share => "share",
    })
}

/// Where the compositor of a session waits for whoever is connected to that
pub fn compositor(folder: &Path) -> PathBuf {
    folder.join("compositor")
}

/// Wait for connections there, instead of one before that has ended.
pub fn listen(path: &Path) -> io::Result<UnixListener> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    UnixListener::bind(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_else_may_look() {
        let name = format!("byo-remote-host-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir(&folder).unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        make(&folder).unwrap();
        assert_eq!(folder.metadata().unwrap().mode() & 0o777, 0o700);
        let path = socket(&folder, Kind::Share);
        drop(listen(&path).unwrap());
        // It is still there, but nobody listens.
        listen(&path).unwrap();
        std::fs::remove_dir_all(folder).unwrap();
    }
}

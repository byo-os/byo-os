//! Where the socket is, and one-time tokens for it.

use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use byo_kit::folders;

/// The names of sockets can't be longer, and there are other names after it.
const LONGEST: usize = 60;

/// A folder that only this person can look into, and which is gone after a restart
pub fn private() -> io::Result<PathBuf> {
    let own = rustix::process::getuid().as_raw();
    let of_session = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let of_session = of_session.filter(|f| f.is_absolute() && f.as_os_str().len() <= LONGEST);
    let folder = match of_session {
        Some(folder) => folder.join("byo-devices"),
        None => PathBuf::from(format!("/tmp/byo-devices-{own}")),
    };
    check(&folder, own)?;
    Ok(folder)
}

/// Make it, and see that it is really ours: anyone can make things in `/tmp`.
pub fn check(folder: &Path, own: u32) -> io::Result<()> {
    folders::keep_private(folder)?;
    let about = std::fs::symlink_metadata(folder)?;
    let is_ours = about.is_dir() && about.uid() == own && about.mode() & 0o077 == 0;
    match is_ours {
        true => Ok(()),
        false => Err(io::Error::other(format!(
            "{} belongs to someone else",
            folder.display()
        ))),
    }
}

/// Nobody can guess it. `None` if the system has no random numbers.
pub fn token() -> Option<String> {
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).ok()?;
    Some(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_of_others_are_not_used() {
        let own = rustix::process::getuid().as_raw();
        let base = std::env::temp_dir().join(format!("byo-devices-test-{}", std::process::id()));
        check(&base, own).unwrap();
        assert!(check(&base, own + 1).is_err());
        let link = base.join("link");
        std::os::unix::fs::symlink(&base, &link).unwrap();
        assert!(check(&link, own).is_err());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn tokens_differ() {
        let (a, b) = (token().unwrap(), token().unwrap());
        assert_eq!(a.len(), 48);
        assert_ne!(a, b);
    }
}

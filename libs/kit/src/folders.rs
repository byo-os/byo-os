//! Folders that mean the same to all programs.

use std::fs::{self, DirBuilder, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

pub fn home() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    home.filter(|h| h.is_absolute())
        .unwrap_or_else(|| "/".into())
}

/// Folders of the user with a meaning, as in `user-dirs.dirs`, and what they are for: the `role` of
/// [`crate::types::folder_for`]
pub fn special() -> Vec<(PathBuf, &'static str)> {
    const ALL: [(&str, &str, &str); 7] = [
        ("DESKTOP", "Desktop", "desktop"),
        ("DOCUMENTS", "Documents", "documents"),
        ("DOWNLOAD", "Downloads", "downloads"),
        ("PICTURES", "Pictures", "pictures"),
        ("MUSIC", "Music", "music"),
        ("VIDEOS", "Videos", "videos"),
        ("PUBLICSHARE", "Public", "public"),
    ];
    let home = home();
    let config = config();
    let names = fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
    let folders = ALL.map(|(key, default, role)| {
        let start = format!("XDG_{key}_DIR=\"");
        let set = names.lines().find_map(|l| l.trim().strip_prefix(&start));
        let set = set.and_then(|l| l.strip_suffix('"'));
        let path = match set.map(|s| (s, s.strip_prefix("$HOME/"))) {
            Some((_, Some(inside))) => home.join(inside),
            Some((path, _)) if path.starts_with('/') => path.into(),
            _ => home.join(default),
        };
        (path, role)
    });
    // Those that people don't want are set to the home folder.
    folders.into_iter().filter(|(p, _)| *p != home).collect()
}

/// The folder in a variable, or else one at home. A path that isn't a whole one doesn't count.
fn of_user(variable: &str, usual: &str) -> PathBuf {
    let set = std::env::var_os(variable).map(PathBuf::from);
    let set = set.filter(|p| p.is_absolute());
    set.unwrap_or_else(|| home().join(usual))
}

/// Where settings of programs are. Ours are in `byo-os`, also in the next three.
pub fn config() -> PathBuf {
    of_user("XDG_CONFIG_HOME", ".config")
}

/// Where programs keep what has to stay
pub fn data() -> PathBuf {
    of_user("XDG_DATA_HOME", ".local/share")
}

/// What they remember, but nobody would miss on another computer
pub fn state() -> PathBuf {
    of_user("XDG_STATE_HOME", ".local/state")
}

/// Where they have what can be made or fetched again
pub fn cache() -> PathBuf {
    of_user("XDG_CACHE_HOME", ".cache")
}

/// Make a folder that only this person can look into, if it isn't there yet.
pub fn make_private(folder: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(folder)
}

/// The same, and nobody else can look into one that is there already. A link isn't followed for that, as whoever made it
/// may share the folder that it leads to.
pub fn keep_private(folder: &Path) -> io::Result<()> {
    make_private(folder)?;
    let old = fs::symlink_metadata(folder)?;
    let mode = old.permissions().mode();
    match old.is_dir() && mode & 0o077 != 0 {
        true => fs::set_permissions(folder, Permissions::from_mode(mode & 0o700)),
        false => Ok(()),
    }
}

/// Where what was deleted at home is.
pub fn trash_folder() -> PathBuf {
    if cfg!(target_os = "macos") {
        return home().join(".Trash");
    }
    data().join("Trash")
}

/// Its files, of which the names can be different from before.
pub fn trash_files() -> PathBuf {
    match cfg!(target_os = "macos") {
        true => trash_folder(),
        false => trash_folder().join("files"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_else_can_look_into_them() {
        let all = std::env::temp_dir().join(format!("byo-kit-folders-{}", std::process::id()));
        let _ = fs::remove_dir_all(&all);
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        keep_private(&all.join("new/own")).unwrap();
        assert_eq!(mode(&all.join("new/own")), 0o700);
        let old = all.join("old");
        fs::create_dir(&old).unwrap();
        fs::set_permissions(&old, Permissions::from_mode(0o755)).unwrap();
        let link = all.join("link");
        std::os::unix::fs::symlink("old", &link).unwrap();
        keep_private(&link).unwrap();
        make_private(&old).unwrap();
        assert_eq!(mode(&old), 0o755);
        keep_private(&old).unwrap();
        assert_eq!(mode(&old), 0o700);
        fs::remove_dir_all(all).unwrap();
    }
}

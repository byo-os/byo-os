//! Folders that mean the same to all programs.

use std::path::PathBuf;

pub fn home() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    home.filter(|h| h.is_absolute())
        .unwrap_or_else(|| "/".into())
}

/// Folders of the user with a meaning, as in `user-dirs.dirs`.
pub fn special() -> Vec<(PathBuf, &'static str)> {
    const ALL: [(&str, &str, &str); 7] = [
        ("DESKTOP", "Desktop", "user-desktop"),
        ("DOCUMENTS", "Documents", "folder-documents"),
        ("DOWNLOAD", "Downloads", "folder-download"),
        ("PICTURES", "Pictures", "folder-pictures"),
        ("MUSIC", "Music", "folder-music"),
        ("VIDEOS", "Videos", "folder-videos"),
        ("PUBLICSHARE", "Public", "folder-publicshare"),
    ];
    let home = home();
    let config = config();
    let names = std::fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
    let folders = ALL.map(|(key, default, icon)| {
        let start = format!("XDG_{key}_DIR=\"");
        let set = names.lines().find_map(|l| l.trim().strip_prefix(&start));
        let set = set.and_then(|l| l.strip_suffix('"'));
        let path = match set.map(|s| (s, s.strip_prefix("$HOME/"))) {
            Some((_, Some(inside))) => home.join(inside),
            Some((path, _)) if path.starts_with('/') => path.into(),
            _ => home.join(default),
        };
        (path, icon)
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

/// Where settings of programs are. Ours are in `byo-os`, also in the next two.
pub fn config() -> PathBuf {
    of_user("XDG_CONFIG_HOME", ".config")
}

/// Where programs keep what has to stay
pub fn data() -> PathBuf {
    of_user("XDG_DATA_HOME", ".local/share")
}

/// Where they have what can be made or fetched again
pub fn cache() -> PathBuf {
    of_user("XDG_CACHE_HOME", ".cache")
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

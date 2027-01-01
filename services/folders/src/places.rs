//! Which folders can be shared or synchronized at all. Some have things in them that nobody else may see or change, also if
//! someone chooses them by mistake.

use byo_kit::tr;
use std::path::{Path, PathBuf};

/// Where the system keeps its own things
const SYSTEM: [&str; 9] = [
    "/bin", "/boot", "/dev", "/etc", "/proc", "/run", "/sys", "/System", "/Library",
];

/// The folder without links, or why it can't be one, for people
pub fn check(path: &Path, home: &Path) -> Result<PathBuf, String> {
    let path = path
        .canonicalize()
        .map_err(|_| tr!("This folder doesn’t exist."))?;
    if !path.is_dir() {
        return Err(tr!("This isn’t a folder.").into());
    }
    let home = home.canonicalize().unwrap_or_else(|_| home.to_owned());
    if home.starts_with(&path) {
        return Err(tr!(
            "Your home folder has private files of apps in it. Choose a folder in it."
        )
        .into());
    }
    if let Ok(inside) = path.strip_prefix(&home) {
        let first = inside.iter().next().unwrap_or_default().to_string_lossy();
        // On a Mac, some of these are only there if the disk doesn't care about case.
        if first.starts_with('.')
            || (cfg!(target_os = "macos") && first.eq_ignore_ascii_case("library"))
        {
            return Err(tr!("This folder has private files of apps in it.").into());
        }
    } else if SYSTEM.iter().any(|s| path.starts_with(s)) {
        return Err(tr!("This folder belongs to the system.").into());
    }
    if path.to_str().is_none_or(|p| p.contains(['\n', '\0'])) {
        return Err(
            tr!("The path of this folder has characters in it that aren’t supported.").into(),
        );
    }
    Ok(path)
}

/// What others synchronize already would be synchronized twice.
pub fn check_not_synchronized(path: &Path) -> Result<(), String> {
    let is_other = |folder: &Path| {
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        name == "Mobile Documents" || name == "CloudStorage" || folder.join(".dropbox").exists()
    };
    match path.ancestors().any(is_other) {
        true => Err(tr!("Another service already synchronizes this folder.").into()),
        false => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::tests::Folder;

    #[test]
    fn only_harmless_ones() {
        let folder = Folder::new("places");
        let home = folder.at("home");
        for name in ["Photos/2026", ".ssh/keys"] {
            fs::create_dir_all(home.join(name)).unwrap();
        }
        fs::write(home.join("a.txt"), "").unwrap();
        std::os::unix::fs::symlink(home.join(".ssh"), home.join("nice")).unwrap();
        let is_fine = |path: &str| check(&home.join(path), &home).is_ok();
        assert!(is_fine("Photos") && is_fine("Photos/2026"));
        for wrong in [
            "",
            "..",
            "/",
            ".ssh",
            ".ssh/keys",
            "nice",
            "a.txt",
            "no",
            "/etc",
            "/proc/self",
        ] {
            assert!(!is_fine(wrong), "{wrong}");
        }
    }
}

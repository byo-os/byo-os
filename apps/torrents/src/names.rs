//! Names of files in torrents. Whoever made a torrent can write anything there, so no path may lead out of the
//! folder that it is saved in. Transmission takes care of that itself, but it is checked here as well.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The longest name that common file systems have
const LONGEST: usize = 255;

/// So many files are looked at before deciding that a folder isn't only from us.
const MOST: usize = 200_000;

/// What Transmission adds to files that aren't complete
const PART: &str = ".part";

/// Whether this is a relative path that stays below where it starts
pub fn is_safe(name: &str) -> bool {
    let is_part = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part.len() <= LONGEST
            && !part.chars().any(char::is_control)
    };
    name.split('/').all(is_part)
}

/// For showing: some characters change the direction of what comes after them, so that `gpj.exe` looks like
/// `exe.jpg`.
pub fn shown(name: &str) -> String {
    let is_trick = |c: char| matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    name.chars()
        .map(|c| match c {
            c if c.is_control() || is_trick(c) => '\u{fffd}',
            c => c,
        })
        .collect()
}

/// Where a file of a torrent is, if that really is in the folder. A symbolic link on the way could lead
/// anywhere, too.
pub fn inside(folder: &Path, name: &str) -> Option<PathBuf> {
    if !folder.is_absolute() || !is_safe(name) {
        return None;
    }
    let mut path = folder.to_owned();
    let parts: Vec<_> = name.split('/').collect();
    let (last, before) = parts.split_last()?;
    for part in before {
        path.push(part);
        if fs::symlink_metadata(&path).is_ok_and(|m| m.is_symlink()) {
            return None;
        }
    }
    path.push(last);
    Some(path)
}

fn exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

fn with_part(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(PART);
    name.into()
}

/// The file as it is now, complete or not
pub fn existing(folder: &Path, name: &str) -> Option<PathBuf> {
    let path = inside(folder, name)?;
    let part = with_part(&path);
    [path, part].into_iter().find(|p| exists(p))
}

/// What belongs to a torrent: its folder, if nothing else is in that, or else only its files.
pub fn what_to_trash(folder: &Path, names: &[String]) -> Vec<PathBuf> {
    let files: Vec<_> = names.iter().filter_map(|n| existing(folder, n)).collect();
    let tops = names.iter().filter_map(|n| n.split_once('/'));
    let tops: BTreeSet<_> = tops.map(|(top, _)| top).collect();
    let own: HashSet<_> = files.iter().cloned().collect();
    let mut whole = Vec::new();
    for top in tops {
        let is_folder = |p: &PathBuf| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir());
        let Some(path) = inside(folder, top).filter(is_folder) else {
            continue;
        };
        if has_only(&path, &own).unwrap_or(false) {
            whole.push(path);
        }
    }
    let is_left = |p: &PathBuf| !whole.iter().any(|w| p.starts_with(w));
    let mut all: Vec<_> = files.into_iter().filter(is_left).collect();
    all.extend(whole);
    all
}

fn has_only(folder: &Path, own: &HashSet<PathBuf>) -> io::Result<bool> {
    let mut folders = vec![folder.to_owned()];
    let mut count = 0;
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            count += 1;
            // It has no value of its own.
            if entry.file_name() == ".DS_Store" {
                continue;
            }
            if entry.file_type()?.is_dir() {
                folders.push(entry.path());
            } else if !own.contains(&entry.path()) {
                return Ok(false);
            }
            if count > MOST {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_leaves_the_folder() {
        for name in ["a", "a b/c.txt", "..a/b..", "ü/…", "a\\..\\b"] {
            assert!(is_safe(name), "{name}");
        }
        let long = "x".repeat(256);
        for name in [
            "",
            "/etc/passwd",
            "..",
            "a/../../b",
            "a//b",
            "a/",
            "./a",
            "a/.",
            "a\0b",
            "a\nb",
            &*long,
        ] {
            assert!(!is_safe(name), "{name:?}");
            assert_eq!(inside(Path::new("/tmp"), name), None);
        }
        assert_eq!(inside(Path::new("Downloads"), "a"), None);
        assert_eq!(shown("a\u{202e}gpj.exe"), "a\u{fffd}gpj.exe");
    }

    #[test]
    fn only_what_is_of_the_torrent() {
        let folder =
            std::env::temp_dir().join(format!("byo-torrents-names-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("t/deep")).unwrap();
        fs::create_dir_all(folder.join("other")).unwrap();
        let write = |name: &str| fs::write(folder.join(name), "x").unwrap();
        write("t/a");
        write("t/deep/b.part");
        write("one.iso");
        let names = ["t/a", "t/deep/b", "t/never", "../t/a"].map(str::to_owned);
        assert_eq!(what_to_trash(&folder, &names), [folder.join("t")]);
        assert_eq!(
            what_to_trash(&folder, &["one.iso".to_owned()]),
            [folder.join("one.iso")]
        );
        // Someone has put something else there.
        write("t/deep/mine");
        let files = [folder.join("t/a"), folder.join("t/deep/b.part")];
        assert_eq!(what_to_trash(&folder, &names), files);
        // It isn't where it seems to be.
        std::os::unix::fs::symlink(folder.join("other"), folder.join("link")).unwrap();
        write("other/a");
        assert_eq!(
            what_to_trash(&folder, &["link/a".to_owned()]),
            [] as [PathBuf; 0]
        );
        fs::remove_dir_all(&folder).unwrap();
    }
}

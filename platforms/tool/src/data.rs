//! Puts files into the folder of an app.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::Result;
use crate::apps::{folders, name_of};

/// How files get to another place
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// They take no space, but the folder only works on this computer.
    Link,
    Copy,
}

/// All files that `from` is about, and where they belong. A `*` in one part of the path is any name, and the same one in `to`.
pub fn matching(root: &Path, from: &str, to: &str) -> Vec<(PathBuf, String)> {
    let parts: Vec<&str> = from.split('/').collect();
    let Some(at) = parts.iter().position(|p| p.contains('*')) else {
        let path = root.join(from);
        let is_there = path.exists();
        return is_there
            .then(|| (path, to.to_owned()))
            .into_iter()
            .collect();
    };
    let (start, end) = parts[at].split_once('*').unwrap_or_default();
    let rest = parts[at + 1..].join("/");
    let all = folders(&root.join(parts[..at].join("/"))).unwrap_or_default();
    let found = all.into_iter().filter_map(|path| {
        let name = name_of(&path);
        let name = name.strip_prefix(start)?.strip_suffix(end)?;
        let path = if rest.is_empty() {
            path
        } else {
            path.join(&rest)
        };
        path.exists().then(|| (path, to.replace('*', name)))
    });
    found.collect()
}

/// The files with translations of these crates, and where they belong
pub fn translations(root: &Path, crates: &BTreeSet<String>) -> Vec<(PathBuf, String)> {
    let of_all = ["common", "apps", "components"].map(str::to_owned);
    let all = crates.iter().chain(&of_all);
    let files = all.map(|name| format!("assets/locale/*/{name}.po"));
    let files = files.chain(["assets/locale/names".to_owned()]);
    let found = files.flat_map(|from| matching(root, &from, &format!("byo-os/{from}")));
    found.collect()
}

pub fn put(from: &Path, to: &Path, way: Way) -> Result<()> {
    let wrong = |e| format!("{} can’t get to {}: {e}", from.display(), to.display());
    if let Some(folder) = to.parent() {
        crate::make_folder(folder)?;
    }
    // On Windows, only some people may make links.
    #[cfg(unix)]
    if way == Way::Link {
        return std::os::unix::fs::symlink(from, to).map_err(wrong);
    }
    let _ = way;
    if !from.is_dir() {
        return std::fs::copy(from, to).map(drop).map_err(wrong);
    }
    crate::make_folder(to)?;
    for path in folders(from)? {
        put(&path, &to.join(name_of(&path)), Way::Copy)?;
    }
    Ok(())
}

/// Put a program somewhere. It must not be a symbolic link, as programs look for files next to themselves.
pub fn put_program(from: &Path, to: &Path, way: Way) -> Result<()> {
    if let Some(folder) = to.parent() {
        crate::make_folder(folder)?;
    }
    // The same file by another name, if both are on the same disk
    if way == Way::Link && std::fs::hard_link(from, to).is_ok() {
        return Ok(());
    }
    put(from, to, Way::Copy)
}

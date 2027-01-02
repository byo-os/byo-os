//! Puts files into the folder of an app.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::apps::{folders, name_of};
use crate::{Result, relocations};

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
        // Programs in a sandbox can’t follow a link out of their folder, but read translations themselves.
        if from.is_file() && std::fs::hard_link(from, to).is_ok() {
            return Ok(());
        }
        return std::os::unix::fs::symlink(from, to).map_err(wrong);
    }
    let _ = way;
    if !from.is_dir() {
        return std::fs::copy(from, to).map(drop).map_err(wrong);
    }
    let root = from.canonicalize().map_err(wrong)?;
    put_folder(&root, &root, to)
}

/// What the list of other names for files is called, see `libs/kit/src/links.rs`
pub const LINKS: &str = "links.txt";

/// Copy a folder inside `root`, which is a real path. Links to files in there are only written down, as not every system can have them,
/// and there are more of them than files in themes of icons.
fn put_folder(root: &Path, from: &Path, to: &Path) -> Result<()> {
    crate::make_folder(to)?;
    let mut links = String::new();
    for path in folders(from)? {
        let name = name_of(&path);
        if path.is_symlink()
            && let Ok(real) = path.canonicalize()
            && real.is_file()
            && real.starts_with(root)
        {
            links += &format!("{name}\t{}\n", way_to(from, &real));
        } else if path.is_dir() {
            put_folder(root, &path, &to.join(name))?;
        } else {
            put(&path, &to.join(name), Way::Copy)?;
        }
    }
    match links.is_empty() {
        true => Ok(()),
        false => crate::write(&to.join(LINKS), links),
    }
}

/// How one gets from a folder to a file, with `/` everywhere
fn way_to(folder: &Path, file: &Path) -> String {
    let same = folder.components().zip(file.components());
    let same = same.take_while(|(a, b)| a == b).count();
    let up = folder.components().skip(same).map(|_| "..".to_owned());
    let down = file.components().skip(same);
    let down = down.map(|c| c.as_os_str().to_string_lossy().into_owned());
    up.chain(down).collect::<Vec<_>>().join("/")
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
    put(from, to, Way::Copy)?;
    if to.extension().is_some_and(|e| e == "exe") {
        let mut data = std::fs::read(to).map_err(|e| format!("{}: {e}", to.display()))?;
        if relocations::repair(&mut data) > 0 {
            crate::write(to, data)?;
        }
    }
    Ok(())
}

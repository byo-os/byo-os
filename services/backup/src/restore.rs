//! Puts what was restored where it belongs. restic itself would write over what is there, so it only gets an empty folder on the
//! same disk, and this moves the files from there. Nothing that is here is ever lost by that.

use std::ffi::OsStr;
use std::io::BufRead as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::{fs, io};

use byo_kit::{files, folders};

/// What the programs of BYO/OS remember about the computer that they run on, such as the keys of a connected device. On another
/// one, they would be wrong, and what they remember there would be gone.
const OF_COMPUTER: &str = ".local/state/byo-os";

/// How the folders begin that files are in for a moment
const START: &str = ".byo-restore-";

/// What to do if there is another file by the same name
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum If {
    /// The restored one gets another name, such as “Letter 2.txt”.
    Beside,
    /// The same, except for settings: those that are here get another name. This is for a new computer, where nobody has
    /// changed anything in them.
    NewComputer,
}

#[derive(Debug, Default, PartialEq)]
pub struct Counts {
    pub restored: u64,
    /// These were the same as here.
    pub same: u64,
    /// They have another name now.
    pub renamed: u64,
    /// Settings that count now. Those that were here have another name.
    pub replaced: u64,
}

/// A folder next to where something goes. It is gone when this is.
pub struct Staging(PathBuf);

impl Staging {
    pub fn new(folder: &Path) -> io::Result<Self> {
        clean(folder);
        let path = folder.join(format!("{START}{}", std::process::id()));
        let path = match fs::symlink_metadata(&path) {
            Ok(_) => files::free(folder, path.file_name().unwrap_or(OsStr::new(START))),
            Err(_) => path,
        };
        folders::make_private(&path)?;
        Ok(Self(path))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        remove(&self.0);
    }
}

/// Folders in a backup may be read-only, so nobody could remove what is in them.
fn remove(folder: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    let is_there = fs::symlink_metadata(folder).is_ok_and(|m| m.is_dir());
    if !is_there || fs::remove_dir_all(folder).is_ok() {
        return;
    }
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        let _ = fs::set_permissions(&folder, fs::Permissions::from_mode(0o700));
        let all = fs::read_dir(&folder).into_iter().flatten().flatten();
        folders.extend(
            all.filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| e.path()),
        );
    }
    if let Err(e) = fs::remove_dir_all(folder) {
        tracing::warn!("can't remove {}: {e}", folder.display());
    }
}

/// Remove what one that has crashed left there.
fn clean(folder: &Path) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let id = name
            .to_str()
            .and_then(|n| n.strip_prefix(START)?.split(' ').next()?.parse().ok());
        let id = id.and_then(rustix::process::Pid::from_raw);
        let is_gone = id.is_some_and(|id| {
            rustix::process::test_kill_process(id) == Err(rustix::io::Errno::SRCH)
        });
        if is_gone && entry.file_type().is_ok_and(|t| t.is_dir()) {
            remove(&entry.path());
        }
    }
}

/// Move something to a path, or to a name that is free there. Returns where it is. Nothing is replaced, also not what someone
/// makes in this moment.
fn rename_free(from: &Path, to: &Path) -> io::Result<PathBuf> {
    let (Some(folder), Some(name)) = (to.parent(), to.file_name()) else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let is_folder = fs::symlink_metadata(from)?.is_dir();
    for name in files::names(name, is_folder) {
        let to = folder.join(name);
        match files::rename(from, &to) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            result => return result.map(|()| to),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// How many files something is that isn't here yet
fn files_in(path: &Path) -> u64 {
    let (mut count, mut all) = (0, vec![path.to_owned()]);
    while let Some(path) = all.pop() {
        match fs::symlink_metadata(&path) {
            Ok(about) if about.is_dir() => {
                all.extend(
                    fs::read_dir(&path)
                        .into_iter()
                        .flatten()
                        .flatten()
                        .map(|e| e.path()),
                );
            }
            Ok(_) => count += 1,
            Err(_) => {}
        }
    }
    count
}

/// Compare two files of the same size.
fn has_same_content(one: &Path, other: &Path) -> io::Result<bool> {
    let open = |path| fs::File::open(path).map(io::BufReader::new);
    let (mut one, mut other) = (open(one)?, open(other)?);
    loop {
        let (here, there) = (one.fill_buf()?, other.fill_buf()?);
        let length = here.len().min(there.len());
        if length == 0 {
            return Ok(here.len() == there.len());
        }
        if here[..length] != there[..length] {
            return Ok(false);
        }
        one.consume(length);
        other.consume(length);
    }
}

/// Move something from the staging folder. Folders become one with those that are here. Returns where it is now.
pub fn settle(
    from: &Path,
    to: &Path,
    is_settings: bool,
    counts: &mut Counts,
) -> io::Result<PathBuf> {
    // Links are what they are. They are never followed.
    let (new, old) = (fs::symlink_metadata(from)?, fs::symlink_metadata(to));
    let Ok(old) = old else {
        let to = rename_free(from, to)?;
        counts.restored += files_in(&to);
        return Ok(to);
    };
    if new.is_dir() && old.is_dir() {
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            settle(
                &entry.path(),
                &to.join(entry.file_name()),
                is_settings,
                counts,
            )?;
        }
        return Ok(to.to_owned());
    }
    let about = |m: &fs::Metadata| (m.len(), m.mtime(), m.mtime_nsec());
    let is_same = new.is_file()
        && old.is_file()
        && new.len() == old.len()
        && (about(&new) == about(&old) || has_same_content(from, to).unwrap_or_default());
    if is_same {
        counts.same += 1;
        return Ok(to.to_owned());
    }
    let to = if is_settings {
        let mut name = to.file_name().unwrap_or_default().to_owned();
        name.push(".before-restore");
        rename_free(to, &to.with_file_name(name))?;
        counts.replaced += 1;
        rename_free(from, to)?
    } else {
        counts.renamed += 1;
        rename_free(from, to)?
    };
    Ok(to)
}

/// Move all that is in the staging folder into another one.
pub fn settle_all(from: &Path, to: &Path, how: If, counts: &mut Counts) -> io::Result<()> {
    if how == If::NewComputer {
        remove(&from.join(OF_COMPUTER));
    }
    for entry in fs::read_dir(from)? {
        let name = entry?.file_name();
        let is_hidden = name.as_encoded_bytes().starts_with(b".") || name == "Library";
        let is_settings = how == If::NewComputer && is_hidden;
        settle(&from.join(&name), &to.join(&name), is_settings, counts)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(path: PathBuf) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn nothing_is_replaced() {
        let folder = Folder::new("restore");
        let home = folder.path();
        write(&home.join("docs/a.txt"), "new");
        write(&home.join("docs/keep.txt"), "keep");
        std::os::unix::fs::symlink(home.join("docs"), home.join("link")).unwrap();
        let staging = Staging::new(home).unwrap();
        let from = staging.path().to_owned();
        write(&from.join("docs/a.txt"), "old");
        write(&from.join("docs/deep/b.txt"), "b");
        write(&from.join("link/c.txt"), "c");
        let mut counts = Counts::default();
        settle_all(&from, home, If::Beside, &mut counts).unwrap();
        drop(staging);
        assert!(!from.exists());
        assert_eq!(read(home.join("docs/a.txt")), "new");
        assert_eq!(read(home.join("docs/keep.txt")), "keep");
        assert_eq!(read(home.join("docs/deep/b.txt")), "b");
        // It isn't followed.
        assert!(!home.join("docs/c.txt").exists());
        assert_eq!(
            counts,
            Counts {
                restored: 1,
                same: 0,
                renamed: 2,
                replaced: 0
            }
        );
        assert_eq!(home.join("docs").read_dir().unwrap().count(), 4);
    }

    #[test]
    fn the_same_file() {
        let folder = Folder::new("restore-same");
        let home = folder.path();
        write(&home.join("a"), "a");
        let staging = Staging::new(home).unwrap();
        write(&staging.path().join("a"), "a");
        let time = fs::metadata(home.join("a")).unwrap().modified().unwrap();
        let file = fs::File::options()
            .write(true)
            .open(staging.path().join("a"))
            .unwrap();
        file.set_modified(time).unwrap();
        let mut counts = Counts::default();
        let to = settle(
            &staging.path().join("a"),
            &home.join("a"),
            false,
            &mut counts,
        )
        .unwrap();
        assert_eq!((to, counts.same), (home.join("a"), 1));
    }

    #[test]
    fn on_a_new_computer() {
        let folder = Folder::new("restore-new");
        let home = folder.path();
        write(&home.join(".config/a.toml"), "fresh");
        write(&home.join("a.txt"), "mine");
        let keys = ".local/state/byo-os/devices/keys";
        write(&home.join(keys), "of this device");
        write(&home.join(".local/share/a/same"), "same");
        let staging = Staging::new(home).unwrap();
        write(&staging.path().join(keys), "of the lost one");
        write(&staging.path().join(".local/share/a/b"), "");
        let same = staging.path().join(".local/share/a/same");
        write(&same, "same");
        let long_ago = std::time::UNIX_EPOCH;
        fs::File::options()
            .write(true)
            .open(&same)
            .unwrap()
            .set_modified(long_ago)
            .unwrap();
        write(&staging.path().join(".local/share/a/c"), "");
        write(&staging.path().join(".config/a.toml"), "from before");
        write(&staging.path().join("a.txt"), "from before");
        let mut counts = Counts::default();
        settle_all(staging.path(), home, If::NewComputer, &mut counts).unwrap();
        assert_eq!(read(home.join(".config/a.toml")), "from before");
        assert_eq!(read(home.join(".config/a.toml.before-restore")), "fresh");
        assert_eq!(read(home.join("a.txt")), "mine");
        // Otherwise, it would pretend to be the lost one.
        assert_eq!(read(home.join(keys)), "of this device");
        let expected = Counts {
            restored: 2,
            same: 1,
            renamed: 1,
            replaced: 1,
        };
        assert_eq!(counts, expected);
    }
}

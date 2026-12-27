//! Files with what was in another version: those that are only shown, and those that people want back.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{Error, ErrorKind, Result, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// Where files are that are only there to be looked at. It is ours alone, and empty at the start.
pub struct Copies(PathBuf);

impl Copies {
    pub fn new() -> Self {
        let cache = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
        let cache = cache.filter(|c| c.is_absolute());
        let cache = cache.unwrap_or_else(|| byo_kit::folders::home().join(".cache"));
        Self::at(cache.join("byo-os/versions"))
    }

    pub fn at(folder: PathBuf) -> Self {
        let copies = Self(folder);
        copies.clear();
        copies
    }

    pub fn folder(&self) -> &Path {
        &self.0
    }

    pub fn clear(&self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Put something into the folder of copies, under its own name, so that others see what kind of file it is. `about` is
/// anything that says which version it is.
pub fn keep(folder: &Path, about: &str, name: &Path, content: &[u8]) -> Result<PathBuf> {
    let mut hash = DefaultHasher::new();
    (about, name).hash(&mut hash);
    let folder = folder.join(format!("{:016x}", hash.finish()));
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&folder)?;
    let name = name.file_name().ok_or(ErrorKind::InvalidInput)?;
    let path = folder.join(name);
    // A version is always the same.
    if std::fs::metadata(&path).is_ok_and(|m| m.len() == content.len() as u64) {
        return Ok(path);
    }
    write_new(&folder.join(".new"), content, 0o600)?;
    std::fs::rename(folder.join(".new"), &path)?;
    Ok(path)
}

fn write_new(path: &Path, content: &[u8], mode: u32) -> Result<()> {
    let mut options = std::fs::OpenOptions::new();
    let mut file = options.write(true).create_new(true).mode(mode).open(path)?;
    let written = file.write_all(content).and_then(|()| file.sync_all());
    if written.is_err() {
        let _ = std::fs::remove_file(path);
    }
    written
}

/// Have a file be as it was. All of it is there before the old one goes.
pub fn replace(path: &Path, content: &[u8]) -> Result<()> {
    let old = match std::fs::symlink_metadata(path) {
        Ok(info) if !info.is_file() => return Err(Error::other("It isn’t a file.")),
        Ok(info) => Some(info.permissions()),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let Some(rights) = old else {
        return write_new(path, content, 0o666);
    };
    let folder = path.parent().ok_or(ErrorKind::InvalidInput)?;
    let new = folder.join(format!(".byo-versions-{}", std::process::id()));
    write_new(&new, content, 0o600)?;
    let done = std::fs::set_permissions(&new, rights);
    let done = done.and_then(|()| std::fs::rename(&new, path));
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done
}

/// Put it next to the file, with the day in its name. Nothing is ever replaced.
pub fn put_next_to(path: &Path, day: &str, content: &[u8]) -> Result<PathBuf> {
    let name = path.file_name().ok_or(ErrorKind::InvalidInput)?;
    let name = name.to_string_lossy();
    let dot = name.rfind('.').filter(|d| *d > 0).unwrap_or(name.len());
    let (start, end) = name.split_at(dot);
    for i in 1..1000 {
        let number = if i == 1 {
            String::new()
        } else {
            format!(" {i}")
        };
        let new = path.with_file_name(format!("{start} ({day}){number}{end}"));
        match write_new(&new, content, 0o666) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            done => return done.map(|()| new),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

/// The day of a version, for the name of a file
pub fn day(time: i64, zone: &TimeZone) -> String {
    let time = Timestamp::from_second(time).unwrap_or(Timestamp::UNIX_EPOCH);
    let time = time.to_zoned(zone.clone());
    time.strftime("%Y-%m-%d").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn folder(name: &str) -> PathBuf {
        let name = format!("byo-versions-{}-{name}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn copies_have_their_names() {
        let folder = folder("copies");
        let copies = Copies::at(folder.join("own"));
        let name = Path::new("src/a.txt");
        let one = keep(copies.folder(), "1", name, b"one").unwrap();
        let two = keep(copies.folder(), "2", name, b"two").unwrap();
        assert_ne!(one, two);
        assert_eq!(one.file_name().unwrap(), "a.txt");
        assert_eq!(std::fs::read(&two).unwrap(), b"two");
        assert_eq!(keep(copies.folder(), "1", name, b"one").unwrap(), one);
        copies.clear();
        assert!(!one.exists());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn getting_it_back() {
        let folder = folder("back");
        let path = folder.join("run.sh");
        std::fs::write(&path, "new").unwrap();
        let rights = std::fs::Permissions::from_mode(0o750);
        std::fs::set_permissions(&path, rights).unwrap();
        replace(&path, b"old").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o750);

        let first = put_next_to(&path, "2026-05-03", b"a").unwrap();
        let second = put_next_to(&path, "2026-05-03", b"b").unwrap();
        assert_eq!(first, folder.join("run (2026-05-03).sh"));
        assert_eq!(second, folder.join("run (2026-05-03) 2.sh"));
        assert_eq!(std::fs::read(&first).unwrap(), b"a");

        let link = folder.join("link");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(replace(&link, b"x").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        replace(&folder.join("gone"), b"back").unwrap();
        assert_eq!(std::fs::read(folder.join("gone")).unwrap(), b"back");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn days() {
        assert_eq!(day(1_777_800_000, &TimeZone::UTC), "2026-05-03");
    }
}

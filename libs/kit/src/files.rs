//! Writing files so that whoever reads one finds either the old or the new one, even if the power fails, and finding names
//! for new ones.

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Seek as _, Write};
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
#[cfg(not(target_os = "wasi"))]
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

#[cfg(not(target_os = "wasi"))]
use rustix::fs::{CWD, OFlags, RenameFlags, renameat_with};
#[cfg(not(target_os = "wasi"))]
use rustix::io::Errno;

// -- Writing --------------------------------------------------------------------------------------

/// Write a file that belongs to a program: what it remembers, or what it has fetched. Others can't read it. Its folder is
/// made if it isn't there.
pub fn store(path: &Path, data: impl AsRef<[u8]>) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let (mut file, new) = new_next_to(path, 0o600)?;
    finish(&mut file, &new, path, data.as_ref())
}

/// Write a file of the person, in a folder that is there. Who has it and who can read it stays as it is, links to it stay
/// links, and its other names stay names of the same file. One that this person may not change isn't replaced either.
pub fn write(path: &Path, data: impl AsRef<[u8]>) -> io::Result<()> {
    match fs::canonicalize(path) {
        Ok(path) => write_unlinked(&path, data),
        // It leads to where nothing is yet, so the file belongs there.
        Err(_) if path.is_symlink() => fs::write(path, data),
        Err(_) => write_unlinked(path, data),
    }
}

/// The same, but a link is an error. This is for places that were looked at before, as someone could have put a link there
/// since.
pub fn write_unlinked(path: &Path, data: impl AsRef<[u8]>) -> io::Result<()> {
    let data = data.as_ref();
    let old = match fs::symlink_metadata(path) {
        Ok(old) if !old.is_file() => return Err(io::Error::other("it isn’t a file")),
        Ok(old) => old,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let (mut file, new) = new_next_to(path, 0o666)?;
            return finish(&mut file, &new, path, data);
        }
        Err(e) => return Err(e),
    };
    // Someone who can't write to it shouldn't be able to replace it. A program that runs can be replaced, but not written to.
    match open_unlinked(path) {
        Err(e) if e.kind() != io::ErrorKind::ExecutableFileBusy => return Err(e),
        _ => {}
    }
    // Nobody else can read the new one until it has the permissions of the old one.
    let (mut file, new) = match new_next_to(path, 0o600) {
        // One can change some files without being allowed to make others next to them.
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => return write_into(path, data),
        result => result?,
    };
    if !can_replace(&file, &old) {
        let _ = fs::remove_file(&new);
        return write_into(path, data);
    }
    // Not every disk has them.
    let _ = file.set_permissions(old.permissions());
    finish(&mut file, &new, path, data)
}

// WASIX has no Unix ownership metadata or O_NOFOLLOW. For existing
// files preserve hard links by updating the open file in the private VFS.
#[cfg(target_os = "wasi")]
fn can_replace(_: &File, _: &Metadata) -> bool {
    false
}

#[cfg(target_os = "wasi")]
fn open_unlinked(path: &Path) -> io::Result<File> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    OpenOptions::new().write(true).open(path)
}

#[cfg(target_os = "wasi")]
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    match fs::symlink_metadata(to) {
        Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => fs::rename(from, to),
        Err(e) => Err(e),
    }
}

/// Another file couldn't have the same owner, or wouldn't be the one that other names lead to.
#[cfg(not(target_os = "wasi"))]
fn can_replace(file: &File, old: &Metadata) -> bool {
    let is_same = |new: Metadata| (new.uid(), new.gid()) == (old.uid(), old.gid());
    old.nlink() <= 1 && file.metadata().is_ok_and(is_same)
}

/// An empty file in the same folder that nobody else uses
fn new_next_to(path: &Path, mode: u32) -> io::Result<(File, PathBuf)> {
    // Several threads can write the same file at once.
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let next = NEXT.fetch_add(1, Ordering::Relaxed);
    if path.file_name().is_none() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    // Without the name of the file, as together they could be too long.
    let new = path.with_file_name(format!(".byo-{}-{next}.new", std::process::id()));
    // One that is left from a crash could have other permissions.
    let _ = fs::remove_file(&new);
    let mut options = OpenOptions::new();
    #[cfg(not(target_os = "wasi"))]
    options.mode(mode);
    #[cfg(target_os = "wasi")]
    let _ = mode;
    let file = options.write(true).create_new(true).open(&new)?;
    Ok((file, new))
}

/// Fill the new file, and put it in the place of the old one. Nothing is left of it if that doesn't work.
fn finish(file: &mut File, new: &Path, path: &Path, data: &[u8]) -> io::Result<()> {
    let written = file.write_all(data).and_then(|()| file.sync_all());
    let done = written.and_then(|()| fs::rename(new, path));
    done.inspect_err(|_| {
        let _ = fs::remove_file(new);
    })
}

#[cfg(not(target_os = "wasi"))]
fn open_unlinked(path: &Path) -> io::Result<File> {
    let flags = (OFlags::NOFOLLOW | OFlags::NONBLOCK).bits();
    let mut options = OpenOptions::new();
    options.write(true).custom_flags(flags.cast_signed());
    options.open(path)
}

/// Change the file itself. If that doesn't work, such as on a full disk, it gets back what was in it.
fn write_into(path: &Path, data: &[u8]) -> io::Result<()> {
    // Some can be written to, but not read.
    let old = fs::read(path).ok();
    let mut file = open_unlinked(path)?;
    // It is cut only at the end, so that the space it has is still there for going back.
    let mut fill = |data: &[u8]| {
        file.rewind()?;
        file.write_all(data)?;
        file.set_len(data.len() as u64)?;
        file.sync_all()
    };
    fill(data).inspect_err(|_| {
        if let Some(old) = &old {
            let _ = fill(old);
        }
    })
}

// -- Names ----------------------------------------------------------------------------------------

/// So many can have the same name.
const MOST: u32 = 10_000;

/// A name with a number, before what says which kind of file it is
fn numbered(name: &[u8], is_folder: bool, number: u32) -> OsString {
    if number == 1 {
        return OsString::from_vec(name.to_vec());
    }
    let archive = name.windows(5).position(|part| part == b".tar.");
    let dot = archive.or_else(|| name.iter().rposition(|b| *b == b'.'));
    // What begins with a dot is hidden, and folders have no kind.
    let dot = dot.filter(|at| *at > 0 && !is_folder);
    let (start, end) = name.split_at(dot.unwrap_or(name.len()));
    OsString::from_vec([start, format!(" {number}").as_bytes(), end].concat())
}

/// `name`, and then others that are like it: `a.txt`, `a 2.txt` and so on. This is for trying one after the other, so that
/// nobody else can take one in between.
pub fn names(name: impl AsRef<OsStr>, is_folder: bool) -> impl Iterator<Item = OsString> {
    let name = name.as_ref().as_bytes().to_vec();
    (1..MOST).map(move |number| numbered(&name, is_folder, number))
}

/// Where a file can be in a folder without replacing another one. Links that lead nowhere count, too.
pub fn free(folder: &Path, name: impl AsRef<OsStr>) -> PathBuf {
    let name = name.as_ref().as_bytes();
    let mut all = (1..).map(|number| folder.join(numbered(name, false, number)));
    let free = all.find(|path| fs::symlink_metadata(path).is_err());
    free.expect("there are enough numbers")
}

/// Give a file or folder another name or place on the same disk. Nothing is replaced: it is an error if something is there.
#[cfg(not(target_os = "wasi"))]
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        // Not every kind of disk can do that.
        Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => match fs::symlink_metadata(to) {
            Ok(_) => Err(io::ErrorKind::AlreadyExists.into()),
            Err(_) => fs::rename(from, to),
        },
        result => Ok(result?),
    }
}

#[cfg(test)]
mod tests {
    use std::fs::Permissions;
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let name = format!("byo-kit-files-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn names(&self) -> Vec<String> {
            let all = fs::read_dir(&self.0).unwrap().flatten();
            let mut all: Vec<_> = all
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect();
            all.sort();
            all
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn files_of_programs() {
        let folder = Folder::new("store");
        let path = folder.0.join("new/a.txt");
        store(&path, "one").unwrap();
        store(&path, b"two").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        assert_eq!(mode(&path), 0o600);
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn files_of_people() {
        let folder = Folder::new("write");
        let (path, link) = (folder.0.join("a.txt"), folder.0.join("link"));
        write(&path, "one").unwrap();
        fs::set_permissions(&path, Permissions::from_mode(0o640)).unwrap();
        symlink("a.txt", &link).unwrap();
        write(&link, "two").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        assert_eq!(mode(&path), 0o640);
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        // A folder that is gone may be on a disk that isn't there now.
        assert!(write(&folder.0.join("gone/a.txt"), "x").is_err());
        assert_eq!(folder.names(), ["a.txt", "link"]);
        // One can't put a file where a folder is, and nothing is left behind.
        fs::create_dir(folder.0.join("b")).unwrap();
        assert!(write(&folder.0.join("b"), "x").is_err());
        assert_eq!(folder.names(), ["a.txt", "b", "link"]);
    }

    #[test]
    fn links_and_other_names() {
        let folder = Folder::new("links");
        let at = |name: &str| folder.0.join(name);
        // Both names stay the same file.
        fs::write(at("a"), "one, which is longer").unwrap();
        fs::hard_link(at("a"), at("b")).unwrap();
        write(&at("a"), "two").unwrap();
        assert_eq!(fs::read(at("b")).unwrap(), b"two");
        // A link that leads nowhere yet
        symlink("new", at("link")).unwrap();
        write(&at("link"), "three").unwrap();
        assert!(at("link").is_symlink());
        assert_eq!(fs::read(at("new")).unwrap(), b"three");
        // One that nobody has expected
        let error = write_unlinked(&at("link"), "four").unwrap_err();
        assert_eq!(error.to_string(), "it isn’t a file");
        assert_eq!(fs::read(at("new")).unwrap(), b"three");
        assert_eq!(folder.names(), ["a", "b", "link", "new"]);
    }

    #[test]
    fn long_names_and_many_at_once() {
        let folder = Folder::new("many");
        let path = folder.0.join("a".repeat(255));
        std::thread::scope(|scope| {
            for letter in ["x", "y", "z"] {
                let path = &path;
                scope.spawn(move || {
                    for _ in 0..20 {
                        write(path, letter.repeat(5000)).unwrap();
                    }
                });
            }
        });
        let all = fs::read(&path).unwrap();
        assert!(all.len() == 5000 && all.iter().all(|b| *b == all[0]));
        assert_eq!(folder.names().len(), 1);
    }

    #[test]
    fn names_with_numbers() {
        let second = |name: &str, is_folder| names(name, is_folder).nth(1).unwrap();
        assert_eq!(names("a.txt", false).next().unwrap(), "a.txt");
        assert_eq!(second("a.txt", false), "a 2.txt");
        assert_eq!(second("a.b.jpg", false), "a.b 2.jpg");
        assert_eq!(second("a.tar.gz", false), "a 2.tar.gz");
        assert_eq!(second(".hidden", false), ".hidden 2");
        assert_eq!(second("a", false), "a 2");
        assert_eq!(second("Version 1.2", true), "Version 1.2 2");
        // Not everything is UTF-8.
        let odd = OsStr::from_bytes(b"\xff.txt");
        let second = names(odd, false).nth(1).unwrap();
        assert_eq!(second.as_bytes(), b"\xff 2.txt");
    }

    #[test]
    fn nothing_is_replaced() {
        let folder = Folder::new("free");
        let at = |name: &str| folder.0.join(name);
        assert_eq!(free(&folder.0, "a.txt"), at("a.txt"));
        fs::write(at("a.txt"), "1").unwrap();
        symlink("nowhere", at("a 2.txt")).unwrap();
        assert_eq!(free(&folder.0, "a.txt"), at("a 3.txt"));
        fs::write(at("b"), "2").unwrap();
        let error = rename(&at("b"), &at("a.txt")).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(at("a.txt")).unwrap(), b"1");
        rename(&at("b"), &at("c")).unwrap();
        assert_eq!(folder.names(), ["a 2.txt", "a.txt", "c"]);
    }
}

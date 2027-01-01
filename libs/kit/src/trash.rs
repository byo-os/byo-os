//! Moving files and folders of any size to the trash of the volume that they are on, and back. As in Files, nothing
//! is ever copied for that or replaced, see <https://specifications.freedesktop.org/trash-spec/>.

use std::fs::{self, File};
use std::io::{self, Write as _};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt as _;
use std::path::{Component, Path, PathBuf};

use crate::files::{names, rename};
use crate::folders::{self, make_private};
use crate::tr;
use crate::{recycle, uri};

/// Returns where it is now.
pub fn put(path: &Path) -> io::Result<PathBuf> {
    put_with(&folders::trash_folder(), path)
}

/// The one of the person has something for each disk, which only the system itself can fill.
#[cfg(windows)]
pub fn put_with(own: &Path, path: &Path) -> io::Result<PathBuf> {
    if own == folders::trash_folder() {
        return recycle::put(path);
    }
    make_private(own)?;
    put_into(own, path, None)
}

/// Without knowing which disk something is on, it goes to the one of the person.
#[cfg(not(any(unix, windows)))]
pub fn put_with(own: &Path, path: &Path) -> io::Result<PathBuf> {
    make_private(own)?;
    put_into(own, path, None)
}

/// The same with another folder as the trash of the person, which tests need
#[cfg(unix)]
pub fn put_with(own: &Path, path: &Path) -> io::Result<PathBuf> {
    let info = fs::symlink_metadata(path)?;
    make_private(own)?;
    if fs::metadata(own)?.dev() == info.dev() {
        return put_into(own, path, None);
    }
    // That of the disk that it is on, as moving it to another could take long.
    let is_on_it = |p: &&Path| fs::metadata(p).is_ok_and(|i| i.dev() == info.dev());
    let top = path.ancestors().skip(1).take_while(is_on_it).last();
    let top =
        top.ok_or_else(|| io::Error::other(tr!("this volume can’t be moved to the Trash")))?;
    let user = rustix::process::getuid().as_raw();
    let trash = match cfg!(target_os = "macos") {
        true => top.join(".Trashes").join(user.to_string()),
        false => top.join(format!(".Trash-{user}")),
    };
    make_private(&trash).map_err(|_| io::Error::other(tr!("this volume has no Trash")))?;
    let made = fs::symlink_metadata(&trash)?;
    if !made.is_dir() || made.uid() != user {
        return Err(io::Error::other(tr!(
            "you don’t have permission to use the Trash of this volume"
        )));
    }
    put_into(&trash, path, Some(top))
}

/// `top` is where a volume begins that isn't the one of the home folder.
fn put_into(trash: &Path, path: &Path, top: Option<&Path>) -> io::Result<PathBuf> {
    let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let mut names = names(name, fs::symlink_metadata(path)?.is_dir());
    if cfg!(target_os = "macos") {
        for name in names {
            let to = trash.join(name);
            match rename(path, &to) {
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                result => return result.map(|()| to),
            }
        }
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let (files, infos) = (trash.join("files"), trash.join("info"));
    make_private(&files)?;
    make_private(&infos)?;
    let origin = top
        .and_then(|top| path.strip_prefix(top).ok())
        .unwrap_or(path);
    let origin = uri::encode(origin.as_os_str().as_encoded_bytes());
    let time = jiff::Zoned::now().strftime("%Y-%m-%dT%H:%M:%S");
    let text = format!("[Trash Info]\nPath={origin}\nDeletionDate={time}\n");
    let found = names.find_map(|name| {
        let to = files.join(&name);
        let info = info_of(&to)?;
        // Whoever makes this file first has the name.
        let mut file = match File::create_new(&info) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return None,
            Err(e) => return Some(Err(e)),
            Ok(file) => file,
        };
        let written = file.write_all(text.as_bytes());
        match written.and_then(|()| rename(path, &to)) {
            Ok(()) => Some(Ok(to)),
            Err(e) => {
                let _ = fs::remove_file(&info);
                let is_taken = e.kind() == io::ErrorKind::AlreadyExists;
                (!is_taken).then_some(Err(e))
            }
        }
    });
    found.unwrap_or_else(|| Err(io::ErrorKind::AlreadyExists.into()))
}

/// Where it says what a file in the trash was. `None` if it isn't in one that has that
fn info_of(path: &Path) -> Option<PathBuf> {
    if let Some(info) = recycle::info_of(path).filter(|_| cfg!(windows)) {
        return Some(info);
    }
    let trash = path.parent().filter(|p| p.ends_with("files"))?.parent()?;
    let is_trash = |name: &str| name == "Trash" || name.starts_with(".Trash");
    let folder = trash.file_name()?.to_str().filter(|n| is_trash(n));
    let mut name = path.file_name()?.to_owned();
    name.push(".trashinfo");
    folder.map(|_| trash.join("info").join(name))
}

/// Where a file in the trash was before
pub fn origin_of(path: &Path) -> Option<PathBuf> {
    let info = info_of(path)?;
    if cfg!(windows) && recycle::is_info(&info) {
        return recycle::origin_in(&fs::read(info).ok()?);
    }
    let text = fs::read_to_string(info).ok()?;
    let origin = text.lines().find_map(|l| l.strip_prefix("Path="))?;
    let origin = PathBuf::from(uri::decode(origin));
    if origin.is_absolute() {
        return Some(origin);
    }
    // Next to the trash of that disk
    let trash = path.parent()?.parent()?;
    let is_simple = |c| matches!(c, Component::Normal(_));
    let is_inside = origin.components().all(is_simple);
    is_inside.then(|| Some(trash.parent()?.join(origin)))?
}

/// Get something back from where `put` said that it is. Nothing may be at `to`.
pub fn take_back(from: &Path, to: &Path) -> io::Result<()> {
    rename(from, to)?;
    forget(from);
    Ok(())
}

/// The same, but in place of what is at `to` now, which is gone then.
pub fn take_back_over(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)?;
    forget(from);
    Ok(())
}

/// Something may not be in the trash any more. What is known about it would be about something else that gets this name later.
pub fn forget(path: &Path) {
    if let Some(info) = info_of(path)
        && fs::symlink_metadata(path).is_err()
    {
        let _ = fs::remove_file(info);
    }
}

/// Whether something is in the trash already, or the trash itself
pub fn is_in(path: &Path) -> bool {
    let is_trash = |part: Component| {
        let name = part.as_os_str().to_string_lossy();
        let is_recycled = cfg!(windows) && name.eq_ignore_ascii_case(recycle::FOLDER);
        name == ".Trashes" || name.starts_with(".Trash-") || is_recycled
    };
    path.starts_with(folders::trash_folder()) || path.components().any(is_trash)
}

/// Why it didn't work, for people
pub fn describe(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::PermissionDenied => tr!("You don’t have permission.").to_owned(),
        io::ErrorKind::NotFound => tr!("The item no longer exists.").to_owned(),
        io::ErrorKind::ReadOnlyFilesystem => tr!("The volume is read-only.").to_owned(),
        io::ErrorKind::AlreadyExists => tr!("An item with this name already exists.").to_owned(),
        io::ErrorKind::ResourceBusy => tr!("The item is in use.").to_owned(),
        io::ErrorKind::CrossesDevices => tr!("The Trash is on another volume.").to_owned(),
        _ => {
            let text = error.to_string();
            let mut letters = text.chars();
            let first = letters.next().map(|c| c.to_uppercase().to_string());
            format!("{}{}.", first.unwrap_or_default(), letters.as_str())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let folder = format!("byo-kit-trash-{}", std::process::id());
            let folder = std::env::temp_dir().join(folder);
            let _ = fs::remove_dir_all(&folder);
            Self(folder)
        }

        fn write(&self, path: &str) {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "x").unwrap();
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn there_and_back() {
        let folder = Folder::new();
        let trash = folder.0.join("Trash");
        make_private(&trash).unwrap();
        folder.write("a b/x");
        let path = folder.0.join("a b");
        let first = put_into(&trash, &path, None).unwrap();
        assert!(!path.exists() && first.join("x").is_file());
        folder.write("a b/y");
        let second = put_into(&trash, &path, Some(&folder.0)).unwrap();
        assert_eq!(second.file_name().unwrap(), "a b 2");
        if !cfg!(target_os = "macos") {
            let info = info_of(&second).unwrap();
            let text = fs::read_to_string(info).unwrap();
            assert!(text.contains("\nPath=a%20b\n"), "{text}");
            assert_eq!(origin_of(&second), Some(path.clone()));
            assert_eq!(origin_of(&first), Some(path.clone()));
        }
        take_back(&first, &path).unwrap();
        assert!(path.join("x").is_file());
        // Nothing is replaced.
        let error = take_back(&second, &path).unwrap_err();
        assert_eq!(describe(&error), "An item with this name already exists.");
        assert!(second.exists());
        assert!(put_into(&trash, &folder.0.join("no"), None).is_err());

        folder.write("a.txt");
        let last = put_into(&trash, &folder.0.join("a.txt"), None).unwrap();
        folder.write("a.txt");
        take_back_over(&last, &folder.0.join("a.txt")).unwrap();
        assert!(!last.exists() && !info_of(&last).is_some_and(|i| i.exists()));
    }

    #[test]
    fn what_is_in_it() {
        assert!(is_in(&folders::trash_folder().join("files/a")));
        assert!(is_in(Path::new("/media/stick/.Trash-1000/files/a")));
        assert!(!is_in(Path::new("/home/ana/Trash")));
    }
}

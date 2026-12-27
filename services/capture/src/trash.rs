//! Moving a file of ours to the trash of the home folder, where Files finds it again, and back.

use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use byo_kit::{folders, uri};

/// Returns where it is now.
pub fn put(file: &Path) -> io::Result<PathBuf> {
    let time = jiff::Zoned::now().strftime("%Y-%m-%dT%H:%M:%S").to_string();
    put_into(&folders::trash_folder(), file, &time)
}

fn put_into(trash: &Path, file: &Path, time: &str) -> io::Result<PathBuf> {
    let stem = file.file_stem().ok_or(io::ErrorKind::InvalidInput)?;
    let stem = stem.to_string_lossy();
    let extension = file
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()));
    let extension = extension.unwrap_or_default();
    let mut names = (1_u32..).map(|n| match n {
        1 => format!("{stem}{extension}"),
        n => format!("{stem} ({n}){extension}"),
    });
    let is_free = |path: &Path| fs::symlink_metadata(path).is_err();
    if cfg!(target_os = "macos") {
        let name = names.find(|name| is_free(&trash.join(name)));
        let to = trash.join(name.ok_or(io::ErrorKind::AlreadyExists)?);
        return move_to(file, &to).map(|()| to);
    }
    let (files, infos) = (trash.join("files"), trash.join("info"));
    fs::create_dir_all(&files)?;
    fs::create_dir_all(&infos)?;
    let origin = uri::encode(file.as_os_str().as_encoded_bytes());
    let text = format!("[Trash Info]\nPath={origin}\nDeletionDate={time}\n");
    for name in names {
        let (to, info) = (files.join(&name), infos.join(format!("{name}.trashinfo")));
        if !is_free(&to) {
            continue;
        }
        // Whoever makes this file first has the name.
        let mut new = match File::create_new(&info) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            new => new?,
        };
        let result = new
            .write_all(text.as_bytes())
            .and_then(|()| move_to(file, &to));
        if let Err(e) = result {
            let _ = fs::remove_file(&info);
            return Err(e);
        }
        return Ok(to);
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// Get a file back from where `put` said that it is. Nothing may be at `to`, unless `replaces`.
pub fn take_back(from: &Path, to: &Path, replaces: bool) -> io::Result<()> {
    if !replaces && fs::symlink_metadata(to).is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    if let Some(folder) = to.parent() {
        fs::create_dir_all(folder)?;
    }
    move_to(from, to)?;
    // It would be about something else that gets this name later.
    let trash = from.parent().filter(|p| p.ends_with("files"));
    if let (Some(trash), Some(name)) = (trash.and_then(Path::parent), from.file_name()) {
        let mut name = name.to_owned();
        name.push(".trashinfo");
        let _ = fs::remove_file(trash.join("info").join(name));
    }
    Ok(())
}

fn move_to(from: &Path, to: &Path) -> io::Result<()> {
    match fs::rename(from, to) {
        // It is on another disk.
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {
            fs::copy(from, to)?;
            // Many are sorted by it.
            let date = fs::metadata(from)?.modified()?;
            File::options().write(true).open(to)?.set_modified(date)?;
            fs::remove_file(from)
        }
        result => result,
    }
}

#[cfg(all(test, not(target_os = "macos")))]
mod tests {
    use super::*;

    #[test]
    fn it_can_be_found_again() {
        let folder = std::env::temp_dir().join(format!("byo-capture-trash-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let (file, trash) = (folder.join("a b.wav"), folder.join("Trash"));
        for name in ["a b.wav", "a b (2).wav"] {
            fs::write(&file, "x").unwrap();
            let to = put_into(&trash, &file, "2026-01-02T03:04:05").unwrap();
            assert_eq!(to, trash.join("files").join(name));
            assert!(!file.exists());
        }
        let info = fs::read_to_string(trash.join("info/a b.wav.trashinfo")).unwrap();
        assert!(info.contains("/a%20b.wav\n"), "{info}");
        assert!(put_into(&trash, &file, "").is_err(), "it is gone");
        assert!(!trash.join("info/a b (3).wav.trashinfo").exists());

        let (first, second) = (trash.join("files/a b.wav"), trash.join("files/a b (2).wav"));
        take_back(&first, &file, false).unwrap();
        assert!(file.exists() && !trash.join("info/a b.wav.trashinfo").exists());
        assert!(take_back(&second, &file, false).is_err(), "one is there");
        assert!(second.exists() && trash.join("info/a b (2).wav.trashinfo").exists());
        take_back(&second, &file, true).unwrap();
        assert!(take_back(&second, &file, true).is_err(), "it is empty");
        fs::remove_dir_all(&folder).unwrap();
    }
}

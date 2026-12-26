//! What files are called, and where they are.

use std::io;
use std::path::{Path, PathBuf};

use byo_kit::folders;
use jiff::Zoned;

/// As on a Mac: `Screenshot 2026-05-04 at 14.03.22`
pub fn title(what: &str, time: &Zoned) -> String {
    // There can't be colons in names on every disk.
    format!("{what} {}", time.strftime("%Y-%m-%d at %H.%M.%S"))
}

/// The folder for something, by its name in the settings: `desktop`, `documents`, `pictures`, or
/// a path
pub fn folder(setting: &str) -> PathBuf {
    let icon = match setting {
        "documents" => "folder-documents",
        "pictures" => "folder-pictures",
        "videos" => "folder-videos",
        path if path.starts_with('/') => return path.into(),
        _ => "user-desktop",
    };
    let mut all = folders::special().into_iter();
    let found = all.find_map(|(path, i)| (i == icon).then_some(path));
    found.unwrap_or_else(folders::home)
}

/// Where what isn't done yet is
pub fn unfinished() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let data = data.filter(|d| d.is_absolute());
    let data = data.unwrap_or_else(|| folders::home().join(".local/share"));
    data.join("byo-os/capture")
}

/// A name that isn't taken: `Screenshot … (2).png`
fn free(folder: &Path, title: &str, extension: &str) -> PathBuf {
    let names = (1_u32..).map(|n| match n {
        1 => format!("{title}.{extension}"),
        n => format!("{title} ({n}).{extension}"),
    });
    let mut paths = names.map(|name| folder.join(name));
    let is_free = |path: &PathBuf| std::fs::symlink_metadata(path).is_err();
    paths.find(is_free).expect("there are enough numbers")
}

/// Write a file that appears only once it is complete. Returns where it is.
pub fn save(folder: &Path, title: &str, extension: &str, data: &[u8]) -> io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let new = folder.join(format!(".{title}.{}.part", std::process::id()));
    let result = std::fs::write(&new, data).and_then(|()| place(&new, folder, title, extension));
    if result.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    result
}

/// Give a finished file its place and name. It can come from another disk.
pub fn place(file: &Path, folder: &Path, title: &str, extension: &str) -> io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let path = free(folder, title, extension);
    if std::fs::rename(file, &path).is_ok() {
        return Ok(path);
    }
    let new = folder.join(format!(".{title}.{}.part", std::process::id()));
    let result = std::fs::copy(file, &new).and_then(|_| std::fs::rename(&new, &path));
    match result {
        Ok(()) => {
            let _ = std::fs::remove_file(file);
            Ok(path)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&new);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_have_the_time() {
        let time = jiff::civil::date(2026, 5, 4).at(14, 3, 9, 0);
        let time = time.to_zoned(jiff::tz::TimeZone::UTC).unwrap();
        assert_eq!(
            title("Screenshot", &time),
            "Screenshot 2026-05-04 at 14.03.09"
        );
    }

    #[test]
    fn nothing_is_overwritten() {
        let folder = std::env::temp_dir().join(format!("byo-capture-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let first = save(&folder, "A", "png", b"1").unwrap();
        let second = save(&folder, "A", "png", b"2").unwrap();
        assert_eq!(first, folder.join("A.png"));
        assert_eq!(second, folder.join("A (2).png"));
        assert_eq!(std::fs::read(&first).unwrap(), b"1");
        let third = place(&second, &folder, "A", "png").unwrap();
        assert_eq!(third, folder.join("A (3).png"));
        assert_eq!(
            std::fs::read_dir(&folder).unwrap().count(),
            2,
            "nothing is left"
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn folders_of_settings() {
        assert_eq!(folder("/tmp/x"), Path::new("/tmp/x"));
        assert_ne!(folder("desktop"), folder("pictures"));
        assert_eq!(folder("nonsense"), folder("desktop"));
    }
}

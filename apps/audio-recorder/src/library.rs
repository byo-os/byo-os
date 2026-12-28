//! The recordings, which are files in a folder. Their names are those that people see.

use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use byo_kit::folders;

use crate::wav;

/// What a file is called while something is recorded into it
const UNFINISHED: &str = "byo-part";

#[derive(Debug, Clone, PartialEq)]
pub struct Recording {
    pub path: PathBuf,
    pub title: String,
    pub seconds: f64,
    pub bytes: u64,
    pub date: SystemTime,
}

pub fn folder() -> PathBuf {
    folders::data().join("byo-os/audio-recorder")
}

fn read(path: PathBuf) -> Option<Recording> {
    let title = path.file_stem()?.to_str()?.to_owned();
    let file = std::fs::metadata(&path).ok()?;
    let info = wav::info(&path).ok()?;
    Some(Recording {
        title,
        seconds: info.seconds(),
        bytes: file.len(),
        date: file.modified().ok()?,
        path,
    })
}

fn files(folder: &Path, extension: &str) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let files = entries.map(|e| e.path());
    files
        .filter(|p| p.extension().is_some_and(|e| e == extension))
        .collect()
}

/// All of them, the newest first
pub fn list(folder: &Path) -> Vec<Recording> {
    let found = files(folder, "wav").into_iter();
    let mut found: Vec<_> = found.filter_map(read).collect();
    found.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| a.title.cmp(&b.title)));
    found
}

/// Without what can't be in the name of a file
pub fn clean(title: &str) -> String {
    let allowed = |c: char| match c {
        '/' | ':' => '-',
        c if c.is_control() => ' ',
        c => c,
    };
    let title: String = title.chars().map(allowed).collect();
    // Those with a dot first are hidden.
    let title = title.trim().trim_start_matches('.').trim_start();
    // Files can have 255 bytes in their names.
    let mut ends = (0..=200.min(title.len())).rev();
    let end = ends.find(|i| title.is_char_boundary(*i));
    title[..end.unwrap_or(0)].trim_end().to_owned()
}

/// A path with this title that nothing else has. `own` may have it already.
pub fn free(folder: &Path, title: &str, own: Option<&Path>) -> PathBuf {
    let mut names = (1_u32..).map(|n| match n {
        1 => title.to_owned(),
        n => format!("{title} {n}"),
    });
    let is_free = |name: &String| {
        let path = folder.join(format!("{name}.wav"));
        let part = folder.join(format!("{name}.{UNFINISHED}"));
        own == Some(path.as_path())
            || [path, part]
                .iter()
                .all(|p| std::fs::symlink_metadata(p).is_err())
    };
    let name = names.find(is_free);
    folder.join(format!("{}.wav", name.unwrap_or_default()))
}

/// Where to record something new
pub fn new_file(folder: &Path, title: &str) -> io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    Ok(part_of(&free(folder, title, None)))
}

/// The same path while it isn't complete. A title can have a dot in it, so only what comes after
/// the last one is different.
fn part_of(path: &Path) -> PathBuf {
    path.with_extension(UNFINISHED)
}

/// It is complete, and belongs to the others now.
pub fn finish(part: &Path) -> io::Result<PathBuf> {
    let title = part.file_stem().unwrap_or_default().to_string_lossy();
    let folder = part.parent().unwrap_or(Path::new("/"));
    let mut path = folder.join(format!("{title}.wav"));
    if std::fs::symlink_metadata(&path).is_ok() {
        path = free(folder, &title, None);
    }
    std::fs::rename(part, &path)?;
    Ok(path)
}

/// Those that were recorded when something crashed. What is too short to hear is left out.
pub fn recover(folder: &Path) -> Vec<PathBuf> {
    // What was being cut is still there as a whole.
    for new in files(folder, "new") {
        // The folder can be one that others use, too.
        let name = new.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with('.') && name.ends_with(".wav.new") {
            let _ = std::fs::remove_file(&new);
        }
    }
    let found = files(folder, UNFINISHED).into_iter();
    let recovered = found.filter_map(|part| match wav::repair(&part) {
        Ok(info) if info.seconds() < 0.1 => {
            let _ = std::fs::remove_file(&part);
            None
        }
        Ok(_) => finish(&part).ok(),
        Err(e) => {
            tracing::warn!("{} can't be recovered: {e}", part.display());
            None
        }
    });
    recovered.collect()
}

/// Give one another title. Returns where it is then.
pub fn rename(path: &Path, title: &str) -> io::Result<PathBuf> {
    let title = clean(title);
    if title.is_empty() {
        return Ok(path.to_owned());
    }
    let folder = path.parent().unwrap_or(Path::new("/"));
    let new = free(folder, &title, Some(path));
    std::fs::rename(path, &new)?;
    Ok(new)
}

/// Keep only a part of one. The date stays, as it is still from then. `keep` gets the whole one
/// before that is replaced.
pub fn cut(
    path: &Path,
    start: f64,
    end: f64,
    keep: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let date = std::fs::metadata(path)?.modified()?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let new = path.with_file_name(format!(".{name}.new"));
    let write = || {
        wav::cut(path, &new, start, end)?;
        std::fs::File::options()
            .write(true)
            .open(&new)?
            .set_modified(date)?;
        keep(path)?;
        std::fs::rename(&new, path)
    };
    write().inspect_err(|_| {
        let _ = std::fs::remove_file(&new);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wav::{Format, Writer};

    const VOICE: Format = Format {
        rate: 1000,
        channels: 1,
        bits: 16,
    };

    fn test_folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("byo-library-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    fn record(folder: &Path, title: &str, seconds: usize, is_synced: bool) -> PathBuf {
        let part = new_file(folder, title).unwrap();
        let mut writer = Writer::create(&part, VOICE).unwrap();
        writer.write(&vec![0.5; seconds * 1000]).unwrap();
        if is_synced {
            writer.sync().unwrap();
        }
        part
    }

    #[test]
    fn titles() {
        assert_eq!(clean(" a/b: c\n"), "a-b- c");
        assert_eq!(clean("..hidden"), "hidden");
        assert_eq!(clean("  "), "");
        assert_eq!(clean(&"ü".repeat(300)).len(), 200);
    }

    #[test]
    fn from_new_to_renamed() {
        let folder = test_folder("rename");
        let part = record(&folder, "Mr. X", 2, true);
        assert!(list(&folder).is_empty(), "not before it is complete");
        let other = new_file(&folder, "Mr. X").unwrap();
        assert_eq!(other, folder.join("Mr. X 2.byo-part"));
        let path = finish(&part).unwrap();
        assert_eq!(path, folder.join("Mr. X.wav"));
        let all = list(&folder);
        assert_eq!((&*all[0].title, all[0].seconds), ("Mr. X", 2.0));
        assert_eq!(rename(&path, "Mr. X").unwrap(), path);
        assert_eq!(rename(&path, " ").unwrap(), path);
        let path = rename(&path, "a/b").unwrap();
        assert_eq!(path, folder.join("a-b.wav"));
        let second = finish(&record(&folder, "c", 1, true)).unwrap();
        assert_eq!(rename(&second, "a-b").unwrap(), folder.join("a-b 2.wav"));
        assert_eq!(list(&folder).len(), 2);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn after_a_crash() {
        let folder = test_folder("crash");
        record(&folder, "long", 3, false);
        record(&folder, "nothing", 0, false);
        std::fs::write(folder.join(".long.wav.new"), "").unwrap();
        // These belong to others.
        std::fs::write(folder.join("thesis.new"), "").unwrap();
        std::fs::write(folder.join("song.wav.part"), "").unwrap();
        let found = recover(&folder);
        assert_eq!(found, [folder.join("long.wav")]);
        assert_eq!(list(&folder)[0].seconds, 3.0);
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 3);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn cutting_keeps_the_date() {
        let folder = test_folder("cut");
        let path = finish(&record(&folder, "a", 3, true)).unwrap();
        let old = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(old).unwrap();
        let failed = cut(&path, 0.0, 1.0, |_| Err(io::Error::other("no trash")));
        assert!(failed.is_err());
        assert_eq!(list(&folder)[0].seconds, 3.0, "nothing is lost");
        let mut kept = 0.0;
        let keep = |p: &Path| {
            kept = wav::info(p)?.seconds();
            Ok(())
        };
        cut(&path, 1.0, 2.0, keep).unwrap();
        let all = list(&folder);
        assert_eq!((kept, all[0].seconds, all[0].date), (3.0, 1.0, old));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}

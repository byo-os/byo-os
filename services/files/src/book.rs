//! What we remember about the files on the desktop: where people have put them, and since when they
//! are there. It is saved for each folder.

use std::collections::{BTreeMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use byo_kit::uri;

use crate::folder::Entry;
use crate::layout::Spot;

/// Files that are gone are remembered for a while, as they may come back from the trash.
const MAX_GONE: usize = 500;

#[derive(Debug, Clone, PartialEq)]
struct Known {
    /// Its number on the disk, and when it was made. With these, it is the same with another name.
    mark: (u64, u64),
    /// In seconds since 1970
    added: u64,
    spot: Option<Spot>,
}

#[derive(Debug, Default)]
pub struct Book {
    pub folder: PathBuf,
    file: PathBuf,
    /// Files are where people have put them, and not sorted.
    pub is_by_hand: bool,
    files: BTreeMap<String, Known>,
}

fn seconds(time: Option<SystemTime>) -> u64 {
    let since = time.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok());
    since.map_or(0, |d| d.as_secs())
}

fn data_folder() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let data = data.filter(|d| d.is_absolute());
    data.unwrap_or_else(|| crate::folder::home().join(".local/share"))
        .join("byo-os/files/desktops")
}

/// A name for the file about a folder, which is always the same
fn name_for(folder: &Path) -> String {
    let bytes = folder.as_os_str().as_encoded_bytes();
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}")
}

/// When a file has come here. If only its name or folder has changed since it was written, that was
/// probably it.
fn added_of(file: &Entry) -> u64 {
    let (touched, modified) = (seconds(file.facts.touched), seconds(file.modified));
    match (touched > modified, seconds(file.facts.created)) {
        (false, created) if created > 0 => created,
        _ => touched.max(modified),
    }
}

impl Book {
    pub fn open(folder: &Path) -> Self {
        Self::open_in(&data_folder(), folder)
    }

    fn open_in(data: &Path, folder: &Path) -> Self {
        let file = data.join(name_for(folder));
        let text = std::fs::read_to_string(&file).unwrap_or_else(|e| {
            if e.kind() != io::ErrorKind::NotFound {
                tracing::warn!("can't read {}: {e}", file.display());
            }
            String::new()
        });
        let mut book = Self {
            folder: folder.to_owned(),
            file,
            ..Self::default()
        };
        book.read(&text);
        book
    }

    /// Lines that make no sense are left out.
    fn read(&mut self, text: &str) {
        self.is_by_hand = text.lines().any(|l| l == "by-hand");
        self.files = text.lines().filter_map(Self::read_line).collect();
    }

    fn read_line(line: &str) -> Option<(String, Known)> {
        let mut parts = line.strip_prefix("file ")?.split(' ');
        let mut number = || parts.next()?.parse::<u64>().ok();
        let (mark, added) = ((number()?, number()?), number()?);
        let mut place = || Some(parts.next()?.parse::<f64>().ok());
        let (x, y) = (place()?, place()?);
        let spot = x.zip(y).filter(|(x, y)| x.is_finite() && y.is_finite());
        let known = Known {
            mark,
            added,
            spot: spot.map(|(x, y)| Spot(x, y)),
        };
        Some((uri::decode(parts.next()?), known))
    }

    fn write(&self) -> String {
        // It is for whoever finds the file.
        let mut text = format!(
            "folder {}\n",
            uri::encode(self.folder.as_os_str().as_encoded_bytes())
        );
        if self.is_by_hand {
            text += "by-hand\n";
        }
        for (name, known) in &self.files {
            let (number, made) = known.mark;
            let place = match known.spot {
                Some(Spot(x, y)) => format!("{x} {y}"),
                None => "- -".to_owned(),
            };
            let name = uri::encode(name.as_bytes());
            text += &format!("file {number} {made} {} {place} {name}\n", known.added);
        }
        text
    }

    pub fn save(&self) {
        let save = || {
            if let Some(folder) = self.file.parent() {
                std::fs::create_dir_all(folder)?;
            }
            // Nobody should find only half of it.
            let next = self.file.with_extension("new");
            std::fs::write(&next, self.write())?;
            std::fs::rename(next, &self.file)
        };
        if let Err(e) = save() {
            tracing::warn!("can't save where files are: {e}");
        }
    }

    /// These are in the folder now.
    pub fn note(&mut self, files: &[Rc<Entry>]) {
        let names: HashSet<&str> = files.iter().map(|f| &*f.name).collect();
        let mut is_other = false;
        for file in files {
            let mark = (file.facts.number, seconds(file.facts.created));
            if let Some(known) = self.files.get_mut(&file.name) {
                // Many programs write a new file and give it the name of the old one.
                is_other |= known.mark != mark;
                known.mark = mark;
                continue;
            }
            let is_it = |(name, known): &(&String, &Known)| {
                known.mark == mark && mark.0 > 0 && mark.1 > 0 && !names.contains(name.as_str())
            };
            let old = self.files.iter().find(is_it).map(|(name, _)| name.clone());
            let known = old.and_then(|name| self.files.remove(&name));
            let known = known.unwrap_or_else(|| Known {
                mark,
                added: added_of(file),
                spot: None,
            });
            self.files.insert(file.name.clone(), known);
            is_other = true;
        }
        let gone = self
            .files
            .iter()
            .filter(|(n, _)| !names.contains(n.as_str()));
        let mut gone: Vec<_> = gone.map(|(n, k)| (k.added, n.clone())).collect();
        if gone.len() > MAX_GONE {
            gone.sort_unstable();
            for (_, name) in &gone[..gone.len() - MAX_GONE] {
                self.files.remove(name);
            }
        }
        if is_other {
            self.save();
        }
    }

    pub fn added(&self, name: &str) -> Option<SystemTime> {
        let added = Duration::from_secs(self.files.get(name)?.added);
        SystemTime::UNIX_EPOCH.checked_add(added)
    }

    pub fn spot(&self, name: &str) -> Option<Spot> {
        self.files.get(name)?.spot
    }

    /// It has to be saved after that.
    pub fn set_spot(&mut self, name: &str, spot: Spot) {
        if let Some(known) = self.files.get_mut(name) {
            known.spot = Some(spot);
        }
    }

    pub fn has_spots(&self) -> bool {
        self.files.values().any(|k| k.spot.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, number: u64) -> Rc<Entry> {
        let time = |s| Some(SystemTime::UNIX_EPOCH + Duration::from_secs(s));
        let mut entry = Entry::group(name, format!("/x/{name}").into());
        entry.facts.number = number;
        entry.facts.created = time(100 + number);
        entry.facts.touched = time(500);
        entry.modified = time(500);
        Rc::new(entry)
    }

    #[test]
    fn it_remembers() {
        let data = std::env::temp_dir().join(format!("byo-files-book-{}", std::process::id()));
        let folder = Path::new("/x");
        let mut book = Book::open_in(&data, folder);
        assert!(!book.is_by_hand && !book.has_spots());
        book.note(&[file("a b\n%", 1), file("c", 2)]);
        book.set_spot("a b\n%", Spot(12.5, -30.0));
        book.is_by_hand = true;
        book.save();
        let mut book = Book::open_in(&data, folder);
        assert!(book.is_by_hand);
        assert_eq!(book.spot("a b\n%"), Some(Spot(12.5, -30.0)));
        assert_eq!(book.spot("c"), None);
        assert!(book.added("c").is_some() && book.added("d").is_none());

        // It has another name, but is still the same file.
        book.note(&[file("new", 1), file("c", 2)]);
        assert_eq!(book.spot("new"), Some(Spot(12.5, -30.0)));
        // It comes back from the trash.
        book.note(&[file("c", 2)]);
        book.note(&[file("new", 1), file("c", 2)]);
        assert_eq!(book.spot("new"), Some(Spot(12.5, -30.0)));
        // Another one with the same number isn't it.
        let mut other = Entry::clone(&file("other", 1));
        other.facts.created = Some(SystemTime::UNIX_EPOCH + Duration::from_secs(400));
        book.note(&[file("c", 2), Rc::new(other)]);
        assert_eq!(book.spot("other"), None);
        // A program has saved it as a new file.
        book.note(&[file("new", 7)]);
        assert_eq!(book.spot("new"), Some(Spot(12.5, -30.0)));

        let elsewhere = Book::open_in(&data, "/y".as_ref());
        assert!(!elsewhere.is_by_hand);
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn what_makes_no_sense() {
        let mut book = Book::default();
        book.read(
            "file 1 2 3 4 5 a\nfile x\nfile 1 2 3 NaN inf b\nfile 1 2 3 - - c\n\nfile 1 2 3 4\n",
        );
        assert_eq!(book.files.len(), 3);
        assert_eq!(book.spot("a"), Some(Spot(4.0, 5.0)));
        assert_eq!(book.spot("b"), None);
    }

    #[test]
    fn since_when() {
        let mut entry = Entry::clone(&file("a", 1));
        assert_eq!(added_of(&entry), 101, "written since");
        entry.facts.touched = Some(SystemTime::UNIX_EPOCH + Duration::from_secs(900));
        assert_eq!(added_of(&entry), 900, "moved here since");
        entry.facts.created = None;
        assert_eq!(added_of(&entry), 900);
    }
}

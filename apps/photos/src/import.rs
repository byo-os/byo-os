//! Copying pictures from cards and cameras into the library. Nothing is ever removed from a card, and nothing is replaced.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use jiff::civil::DateTime;

use crate::scan::Photo;

/// How often to look for new cards
const PAUSE: Duration = Duration::from_secs(3);

/// So many can have the same name.
const MOST: u32 = 10_000;

/// The folder that all cameras put their pictures into
const CAMERA: &str = "DCIM";

/// How the pictures are divided up
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Folders {
    Day,
    Month,
    One,
}

impl Folders {
    pub fn named(name: &str) -> Self {
        match name {
            "month" => Self::Month,
            "none" => Self::One,
            _ => Self::Day,
        }
    }

    /// Where one from this time goes
    fn of(self, folder: &Path, taken: DateTime) -> PathBuf {
        let name = match self {
            Self::Day => "%Y/%Y-%m-%d",
            Self::Month => "%Y/%Y-%m",
            Self::One => return folder.to_owned(),
        };
        folder.join(taken.strftime(name).to_string())
    }
}

/// How far it is
#[derive(Debug, Clone, PartialEq)]
pub enum News {
    /// So many bytes and files are there.
    Copied(u64, usize),
    /// How many were copied, and what went wrong with the first of the others
    Done(usize, Option<String>),
}

/// What two pictures have in common if they are the same one, without reading all of them
pub fn mark(photo: &Photo) -> (u64, DateTime) {
    (photo.size, photo.taken)
}

/// Those of a card that aren't in the library yet, by their places in it
pub fn new_ones(card: &[Photo], library: &[Photo]) -> Vec<usize> {
    let known: HashSet<_> = library.iter().map(mark).collect();
    let all = card.iter().enumerate();
    all.filter(|(_, p)| !known.contains(&mark(p)))
        .map(|(at, _)| at)
        .collect()
}

/// Copy a file next to others with names that may be taken, and give it its name once all of it is there.
fn copy(photo: &Photo, folder: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let name = photo.path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let half = folder.join(format!(".byo-import-{}", std::process::id()));
    let result = write(&photo.path, &half).and_then(|()| {
        let mut names = (1..MOST).map(|n| folder.join(numbered(Path::new(name), n)));
        let found = names.find_map(|to| match fs::hard_link(&half, &to) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => None,
            Ok(()) => Some(Ok(to)),
            // Not every kind of disk has links.
            Err(_) if fs::symlink_metadata(&to).is_ok() => None,
            Err(_) => Some(fs::rename(&half, &to).map(|()| to)),
        });
        found.unwrap_or_else(|| Err(io::ErrorKind::AlreadyExists.into()))
    });
    let _ = fs::remove_file(&half);
    result
}

fn write(from: &Path, to: &Path) -> io::Result<()> {
    let mut source = File::open(from)?;
    let mut target = File::create(to)?;
    io::copy(&mut source, &mut target)?;
    // Pictures without a date in them have that of the file.
    let modified = source.metadata()?.modified()?;
    target.set_modified(modified)
}

/// `a.jpg`, `a 2.jpg` and so on
pub fn numbered(name: &Path, number: u32) -> PathBuf {
    if number == 1 {
        return name.to_owned();
    }
    let mut new = name.file_stem().unwrap_or_default().to_owned();
    new.push(format!(" {number}"));
    if let Some(ending) = name.extension() {
        new.push(".");
        new.push(ending);
    }
    new.into()
}

/// Copy a file into a folder, with another name if its own is taken.
pub fn put(from: &Path, name: &Path, folder: &Path) -> io::Result<PathBuf> {
    let mut names = (1..MOST).map(|n| folder.join(numbered(name, n)));
    let found = names.find_map(|to| match File::create_new(&to) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => None,
        Err(e) => Some(Err(e)),
        Ok(mut file) => {
            let copied = File::open(from).and_then(|mut from| io::copy(&mut from, &mut file));
            Some(match copied {
                Ok(_) => Ok(to),
                Err(e) => {
                    let _ = fs::remove_file(&to);
                    Err(e)
                }
            })
        }
    });
    found.unwrap_or_else(|| Err(io::ErrorKind::AlreadyExists.into()))
}

/// Copy all of these, in a thread of its own.
pub fn run(photos: &[Photo], to: &Path, folders: Folders, stop: &AtomicBool, tell: impl Fn(News)) {
    let (mut bytes, mut count, mut trouble) = (0, 0, None);
    for photo in photos {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        match copy(photo, &folders.of(to, photo.taken)) {
            Ok(_) => count += 1,
            Err(e) => {
                tracing::warn!("can't import {}: {e}", photo.path.display());
                let is_full = e.kind() == io::ErrorKind::StorageFull;
                let why = byo_kit::trash::describe(&e);
                trouble.get_or_insert(match is_full {
                    true => "There isn’t enough free space.".to_owned(),
                    false => format!("“{}” can’t be copied. {why}", photo.name()),
                });
                if is_full || !to.is_dir() {
                    break;
                }
            }
        }
        bytes += photo.size;
        tell(News::Copied(bytes, count));
    }
    tell(News::Done(count, trouble));
}

/// Where volumes appear that someone has connected
#[cfg(target_os = "macos")]
fn volumes() -> Vec<PathBuf> {
    children(Path::new("/Volumes"))
}

#[cfg(not(target_os = "macos"))]
fn volumes() -> Vec<PathBuf> {
    let text = fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    mounted(&text)
}

/// Those in the folders for that, from `/proc/self/mounts`, in which spaces are written as `\040`
#[cfg(any(test, not(target_os = "macos")))]
fn mounted(text: &str) -> Vec<PathBuf> {
    let places = text.lines().filter_map(|line| line.split(' ').nth(1));
    let places = places.map(|place| {
        let mut parts = place.split('\\');
        let mut whole = parts.next().unwrap_or_default().to_owned();
        for part in parts {
            let code = part.get(..3).and_then(|c| u8::from_str_radix(c, 8).ok());
            match code {
                Some(code) if code.is_ascii() => {
                    whole.push(char::from(code));
                    whole += &part[3..];
                }
                _ => {
                    whole.push('\\');
                    whole += part;
                }
            }
        }
        PathBuf::from(whole)
    });
    let ours = ["/media", "/run/media", "/mnt"];
    let is_for_people = |p: &PathBuf| ours.iter().any(|f| p.starts_with(f));
    places.filter(is_for_people).collect()
}

#[cfg(target_os = "macos")]
fn children(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|e| e.path()).collect()
}

/// Tell which volumes have pictures of a camera, whenever that changes. This is a thread of its own, as a disk that is broken
/// can take forever.
pub fn watch(tell: impl Fn(Vec<PathBuf>) -> bool) {
    let (mut last, mut cards): (Vec<PathBuf>, Vec<PathBuf>) = Default::default();
    loop {
        let mut now = volumes();
        now.sort();
        now.dedup();
        if now != last {
            // Only new ones are looked at, so that no disk has to wake up again and again.
            let is_card = |v: &&PathBuf| match last.contains(*v) {
                true => cards.contains(*v),
                false => v.join(CAMERA).is_dir(),
            };
            let new: Vec<PathBuf> = now.iter().filter(is_card).cloned().collect();
            if new != cards && !tell(new.clone()) {
                return;
            }
            (cards, last) = (new, now);
        }
        std::thread::sleep(PAUSE);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::scan::tests::{Folder, photo};

    #[test]
    fn volumes_of_people() {
        let text = "/dev/sda1 / ext4 rw 0 0\n/dev/sdb1 /run/media/ana/My\\040Card vfat rw 0 0\n\
                    /dev/sdc1 /media/x vfat rw 0 0\n";
        let expected = ["/run/media/ana/My Card", "/media/x"].map(PathBuf::from);
        assert_eq!(mounted(text), expected);
    }

    #[test]
    fn names() {
        assert_eq!(numbered(Path::new("a.b.jpg"), 1), Path::new("a.b.jpg"));
        assert_eq!(numbered(Path::new("a.b.jpg"), 2), Path::new("a.b 2.jpg"));
        assert_eq!(numbered(Path::new("a"), 3), Path::new("a 3"));
    }

    #[test]
    fn from_a_card() {
        let folder = Folder::new("import");
        let time = "2024-06-12T14:03:22";
        let file = |name: &str, data: &[u8]| {
            let path = folder.write(name, data);
            let mut photo = photo(path.to_str().unwrap(), time);
            photo.size = data.len() as u64;
            photo
        };
        let card = [
            file("card/DCIM/1/a.jpg", b"one"),
            file("card/DCIM/2/a.jpg", b"another"),
            photo("/gone.jpg", time),
        ];
        let to = folder.0.join("Pictures");
        fs::create_dir_all(&to).unwrap();
        let news = RefCell::new(Vec::new());
        let run = |all: &[Photo], stop: bool| {
            let tell = |n| news.borrow_mut().push(n);
            run(all, &to, Folders::Day, &AtomicBool::new(stop), tell);
            news.borrow_mut().drain(..).collect::<Vec<_>>()
        };
        assert_eq!(run(&card, true), [News::Done(0, None)]);
        let news = run(&card, false);
        assert_eq!(news[..2], [News::Copied(3, 1), News::Copied(10, 2)]);
        let why = "“gone.jpg” can’t be copied. The item no longer exists.";
        assert_eq!(news[3], News::Done(2, Some(why.into())));
        let read = |name: &str| fs::read(to.join("2024/2024-06-12").join(name)).unwrap();
        assert_eq!(
            (&read("a.jpg")[..], &read("a 2.jpg")[..]),
            (&b"one"[..], &b"another"[..])
        );
        // Nothing else is left there, and the card is as it was.
        assert_eq!(fs::read_dir(to.join("2024/2024-06-12")).unwrap().count(), 2);
        assert!(card[0].path.is_file());
    }

    #[test]
    fn copies() {
        let folder = Folder::new("export");
        let from = folder.write("x/one.jpg", b"one");
        let to = folder.0.join("x");
        let new = put(&from, Path::new("one.jpg"), &to).unwrap();
        assert_eq!(new, to.join("one 2.jpg"));
        assert_eq!(fs::read(new).unwrap(), b"one");
        assert!(put(&to.join("no.jpg"), Path::new("z.jpg"), &to).is_err());
        assert!(!to.join("z.jpg").exists());
    }

    #[test]
    fn what_is_new() {
        let time = "2024-06-12T14:03:22";
        let library = [photo("/pictures/2024/a.jpg", time)];
        let mut card = [photo("/card/a.jpg", time), photo("/card/b.jpg", time)];
        card[0].size = library[0].size;
        assert_eq!(new_ones(&card, &library), [1]);
        assert_eq!(
            Folders::Month.of(Path::new("/p"), card[0].taken),
            Path::new("/p/2024/2024-06")
        );
        assert_eq!(
            Folders::named("none").of(Path::new("/p"), card[0].taken),
            Path::new("/p")
        );
    }
}

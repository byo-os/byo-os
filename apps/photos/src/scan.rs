//! Looks for pictures in folders, in a thread of its own. What is known about each file is kept in an index, so only new and
//! changed ones have to be read.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, UNIX_EPOCH};

use byo_kit::{files, types, uri};
use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;

use crate::{exif, movie};

/// How deep folders are looked into, and how many files there can be at most
const DEEPEST: usize = 32;
const MOST: usize = 1_000_000;

/// The first line of the index. Another one means that it is of another version.
const VERSION: &str = "byo-photos 1";

/// How often new ones are shown while there are more to read
const STEP: Duration = Duration::from_secs(2);

/// Folders that belong to other programs, which only look like one file on a Mac
const LIBRARIES: [&str; 6] = [
    "photoslibrary",
    "photolibrary",
    "aplibrary",
    "migratedphotolibrary",
    "app",
    "lrdata",
];

/// Pictures that are drawings, or parts of programs
const NOT_PHOTOS: [&str; 5] = [
    "image/svg+xml",
    "image/svg+xml-compressed",
    "image/x-icon",
    "image/vnd.microsoft.icon",
    "image/vnd.djvu",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Photo {
    pub path: Arc<Path>,
    /// In bytes
    pub size: u64,
    /// In seconds since 1970
    pub modified: i64,
    /// When it was taken, on the clock there, or else when the file was changed
    pub taken: DateTime,
    pub spot: Option<(f64, f64)>,
    pub is_video: bool,
    /// Of a video, in seconds
    pub length: Option<u32>,
}

impl Photo {
    pub fn name(&self) -> String {
        name_of(&self.path)
    }
}

pub fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

pub enum News {
    /// What the index has, which may not be true any more
    Known(Vec<Photo>),
    /// So many files were read, of all that are new. These are there until now.
    Reading(usize, usize, Vec<Photo>),
    /// All of them, and the folders that couldn't be read
    Done(Vec<Photo>, Vec<PathBuf>),
}

pub struct Scan {
    pub folders: Vec<PathBuf>,
    /// What is known already. If that is nothing, the index is read.
    pub known: Vec<Photo>,
    /// Without one, nothing is kept.
    pub index: Option<PathBuf>,
}

/// Whether a file is for us, and whether it is a video
pub fn is_video(name: &str) -> Option<bool> {
    let kind = types::by_name(name)?;
    // These are usually TypeScript.
    if name.to_lowercase().ends_with(".ts") || NOT_PHOTOS.contains(&kind) {
        return None;
    }
    match kind.split_once('/')?.0 {
        "image" => Some(false),
        "video" => Some(true),
        _ => None,
    }
}

/// Whether only the name of a file is on this computer. Reading it would download it.
#[cfg(target_os = "macos")]
fn is_in_cloud(info: &std::fs::Metadata) -> bool {
    use std::os::macos::fs::MetadataExt as _;
    const DATALESS: u32 = 0x4000_0000;
    info.st_flags() & DATALESS != 0
}

#[cfg(not(target_os = "macos"))]
fn is_in_cloud(_: &std::fs::Metadata) -> bool {
    false
}

struct Found {
    path: PathBuf,
    size: u64,
    modified: i64,
    is_video: bool,
    is_in_cloud: bool,
}

impl Found {
    fn new(path: PathBuf, info: &std::fs::Metadata, is_video: bool) -> Self {
        let modified = info.modified().ok();
        let modified = modified.and_then(|m| m.duration_since(UNIX_EPOCH).ok());
        Self {
            path,
            size: info.len(),
            modified: modified.map_or(0, |m| m.as_secs() as i64),
            is_video,
            is_in_cloud: is_in_cloud(info),
        }
    }
}

/// Those that someone has chosen one by one. What isn't a picture is left out.
pub fn of_files(paths: &[PathBuf]) -> Vec<Photo> {
    let zone = TimeZone::system();
    let found = paths.iter().filter_map(|path| {
        let is_video = is_video(&name_of(path))?;
        let info = path.metadata().ok().filter(|info| info.is_file())?;
        Some(Found::new(path.clone(), &info, is_video))
    });
    found.map(|found| read(&found, &zone)).collect()
}

/// All pictures in a folder and those in it. Links aren't followed, as they could lead anywhere.
fn walk(
    folder: &Path,
    depth: usize,
    stop: &AtomicBool,
    all: &mut Vec<Found>,
) -> std::io::Result<()> {
    let mut folders = Vec::new();
    let start = all.len();
    for entry in std::fs::read_dir(folder)?.flatten() {
        if stop.load(Ordering::Relaxed) || all.len() >= MOST {
            return Ok(());
        }
        let (name, path) = (entry.file_name(), entry.path());
        // Others can't be written into our files.
        let Some(name) = name.to_str() else { continue };
        if name == ".nomedia" {
            // The app that has these doesn't want them to be shown.
            all.truncate(start);
            return Ok(());
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if kind.is_dir() {
            let ending = path.extension().and_then(OsStr::to_str);
            let ending = ending.unwrap_or_default().to_lowercase();
            if depth < DEEPEST && !LIBRARIES.contains(&&*ending) {
                folders.push(path);
            }
            continue;
        }
        let Some(is_video) = is_video(name).filter(|_| kind.is_file()) else {
            continue;
        };
        let Ok(info) = entry.metadata() else { continue };
        all.push(Found::new(path, &info, is_video));
    }
    for folder in folders {
        // Those that can't be read are as if they weren't there.
        let _ = walk(&folder, depth + 1, stop, all);
    }
    Ok(())
}

/// `IMG_20240612_140322.jpg`, `2024-06-12 14.03.22.png` or `IMG-20240612-WA0001.jpg`. Messengers remove everything else that
/// says when a picture was taken.
fn date_in(name: &str) -> Option<DateTime> {
    let bytes = name.as_bytes();
    let digits = |at: usize, count: usize| -> Option<i16> {
        let part = bytes.get(at..at + count)?;
        let is_number = part.iter().all(u8::is_ascii_digit);
        is_number.then(|| part.iter().fold(0, |n, b| n * 10 + i16::from(b - b'0')))
    };
    let is_digit = |at: usize| bytes.get(at).is_some_and(u8::is_ascii_digit);
    // Up to one sign between numbers
    let next = |at: usize| at + usize::from(!is_digit(at));
    let date = |start: usize| {
        let year = digits(start, 4).filter(|y| (1990..2100).contains(y))?;
        let month_at = next(start + 4);
        let day_at = next(month_at + 2);
        // Either all are together, or none of them.
        if (month_at == start + 4) != (day_at == month_at + 2) {
            return None;
        }
        let small = |at| digits(at, 2)?.try_into().ok();
        let (month, day): (i8, i8) = (small(month_at)?, small(day_at)?);
        let end = day_at + 2;
        let time = || {
            let hour_at = next(end);
            let minute_at = next(hour_at + 2);
            let second_at = next(minute_at + 2);
            let time = (small(hour_at)?, small(minute_at)?, small(second_at)?);
            DateTime::new(year, month, day, time.0, time.1, time.2, 0).ok()
        };
        if month_at == start + 4 && is_digit(end) {
            // It is part of a longer number.
            return None;
        }
        time().or_else(|| DateTime::new(year, month, day, 0, 0, 0, 0).ok())
    };
    let starts = (0..bytes.len()).filter(|at| *at == 0 || !is_digit(at - 1));
    starts.into_iter().find_map(date)
}

fn read(found: &Found, zone: &TimeZone) -> Photo {
    let (mut taken, mut spot, mut length) = (None, None, None);
    if found.is_in_cloud {
        // Only what one can see from outside
    } else if found.is_video {
        let facts = movie::Facts::of(&found.path);
        (taken, spot, length) = (facts.taken, facts.spot, facts.seconds);
    } else {
        let facts = exif::Facts::of(&found.path);
        (taken, spot) = (facts.taken, facts.spot);
    }
    let changed = || {
        let time = Timestamp::from_second(found.modified).unwrap_or_default();
        zone.to_datetime(time)
    };
    let taken = taken.or_else(|| date_in(&name_of(&found.path)));
    Photo {
        path: found.path.as_path().into(),
        size: found.size,
        modified: found.modified,
        taken: taken.unwrap_or_else(changed),
        spot,
        is_video: found.is_video,
        length,
    }
}

/// The oldest first
pub fn sort(photos: &mut [Photo]) {
    photos.sort_by(|a, b| (a.taken, &a.path).cmp(&(b.taken, &b.path)));
}

impl Scan {
    pub fn run(self, stop: &AtomicBool, tell: impl Fn(News)) {
        let mut known = self.known;
        if known.is_empty()
            && let Some(index) = &self.index
        {
            known = read_index(&std::fs::read_to_string(index).unwrap_or_default());
            // Folders can have been chosen or removed in the settings.
            known.retain(|p| self.folders.iter().any(|f| p.path.starts_with(f)));
            tell(News::Known(known.clone()));
        }
        let (mut found, mut missing) = (Vec::new(), Vec::new());
        for folder in &self.folders {
            if let Err(e) = walk(folder, 0, stop, &mut found) {
                tracing::warn!("can't read {}: {e}", folder.display());
                missing.push(folder.clone());
            }
        }
        // A folder can be in another one.
        let mut seen = HashSet::new();
        found.retain(|f| seen.insert(f.path.clone()));
        drop(seen);
        let by_path: HashMap<&Path, &Photo> = known.iter().map(|p| (&*p.path, p)).collect();
        let (mut photos, mut new) = (Vec::with_capacity(found.len()), Vec::new());
        for file in found {
            let old = by_path.get(&*file.path);
            match old.filter(|o| (o.size, o.modified) == (file.size, file.modified)) {
                Some(old) => photos.push((*old).clone()),
                None => new.push(file),
            }
        }
        let zone = TimeZone::system();
        let mut told = Instant::now();
        for (n, file) in new.iter().enumerate() {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            photos.push(read(file, &zone));
            if told.elapsed() >= STEP {
                told = Instant::now();
                sort(&mut photos);
                tell(News::Reading(n + 1, new.len(), photos.clone()));
            }
        }
        if stop.load(Ordering::Relaxed) {
            return;
        }
        sort(&mut photos);
        if let Some(index) = &self.index {
            // Those on a disk that isn't connected now don't have to be read again later.
            let is_away = |p: &&Photo| missing.iter().any(|f| p.path.starts_with(f));
            let away = known.iter().filter(is_away);
            let text = write_index(photos.iter().chain(away));
            if let Err(e) = files::store(index, &text) {
                tracing::warn!("can't write {}: {e}", index.display());
            }
        }
        tell(News::Done(photos, missing));
    }
}

/// A path as one word
pub fn as_word(path: &Path) -> String {
    uri::encode(path.as_os_str().as_encoded_bytes())
}

pub fn from_word(word: &str) -> Option<Arc<Path>> {
    let path = PathBuf::from(uri::decode(word));
    path.is_absolute().then(|| path.into())
}

fn write_index<'a>(photos: impl Iterator<Item = &'a Photo>) -> String {
    let mut text = format!("{VERSION}\n");
    for p in photos {
        let spot = p
            .spot
            .map_or("-".to_owned(), |(lat, lon)| format!("{lat:.6},{lon:.6}"));
        let length = match (p.is_video, p.length) {
            (false, _) => "-".to_owned(),
            (true, length) => length.map_or("?".to_owned(), |l| l.to_string()),
        };
        let (path, taken) = (as_word(&p.path), p.taken);
        let line = format!("{path} {} {} {taken} {spot} {length}\n", p.size, p.modified);
        text += &line;
    }
    text
}

fn read_index(text: &str) -> Vec<Photo> {
    let mut lines = text.lines();
    if lines.next() != Some(VERSION) {
        return Vec::new();
    }
    let read = |line: &str| {
        let mut words = line.split(' ');
        let mut next = || words.next();
        let path = from_word(next()?)?;
        let (size, modified) = (next()?.parse().ok()?, next()?.parse().ok()?);
        let taken = next()?.parse().ok()?;
        let spot = next()?.split_once(',');
        let spot = spot.and_then(|(lat, lon)| Some((lat.parse().ok()?, lon.parse().ok()?)));
        let length = next()?;
        Some(Photo {
            path,
            size,
            modified,
            taken,
            spot,
            is_video: length != "-",
            length: length.parse().ok(),
        })
    };
    let mut photos: Vec<_> = lines.filter_map(read).collect();
    sort(&mut photos);
    photos
}

#[cfg(test)]
pub mod tests {
    use std::cell::RefCell;

    use super::*;

    /// A folder for a test, which is removed after it
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Self {
            let name = format!("byo-photos-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder.canonicalize().unwrap())
        }

        pub fn write(&self, name: &str, data: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, data).unwrap();
            path
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// One that was taken at a time
    pub fn photo(path: &str, taken: &str) -> Photo {
        Photo {
            path: Path::new(path).into(),
            size: path.len() as u64,
            modified: 1000,
            taken: taken.parse().unwrap(),
            spot: None,
            is_video: false,
            length: None,
        }
    }

    fn scan(folders: Vec<PathBuf>, known: Vec<Photo>, index: Option<PathBuf>) -> Vec<News> {
        let all = RefCell::new(Vec::new());
        let scan = Scan {
            folders,
            known,
            index,
        };
        scan.run(&AtomicBool::new(false), |news| all.borrow_mut().push(news));
        all.into_inner()
    }

    fn done(news: Vec<News>) -> (Vec<Photo>, Vec<PathBuf>) {
        match news.into_iter().last() {
            Some(News::Done(photos, missing)) => (photos, missing),
            _ => panic!("it isn't done"),
        }
    }

    #[test]
    fn what_counts() {
        assert_eq!(is_video("a.JPG"), Some(false));
        assert_eq!(is_video("a.mov"), Some(true));
        for other in ["a.svg", "a.txt", "main.ts", "a"] {
            assert_eq!(is_video(other), None, "{other}");
        }
    }

    #[test]
    fn dates_in_names() {
        let date = |name| date_in(name).map(|d| d.to_string());
        let day = Some("2024-06-12T00:00:00".to_owned());
        let time = Some("2024-06-12T14:03:22".to_owned());
        assert_eq!(date("IMG_20240612_140322.jpg"), time);
        assert_eq!(date("Screenshot 2024-06-12 14.03.22.png"), time);
        assert_eq!(date("PXL_20240612_140322123.jpg"), time);
        assert_eq!(date("IMG-20240612-WA0001.jpg"), day);
        for other in [
            "IMG_1234.jpg",
            "2024.jpg",
            "20241399.jpg",
            "120240612.jpg",
            "2024061234567.jpg",
        ] {
            assert_eq!(date(other), None, "{other}");
        }
    }

    #[test]
    fn folders_and_the_index() {
        let folder = Folder::new("scan");
        let jpeg = exif::put_into(b"\xff\xd8\xff\xda\0\x02".to_vec(), &exif::tests::sample());
        folder.write("in/b.jpg", &jpeg);
        folder.write("in/IMG_20200101_100000.png", b"x");
        folder.write("in/.hidden/c.jpg", b"x");
        folder.write("in/Other.photoslibrary/d.jpg", b"x");
        folder.write("in/app/.nomedia", b"");
        folder.write("in/app/e.jpg", b"x");
        folder.write("in/notes.txt", b"x");
        let (all, index) = (vec![folder.0.join("in")], folder.0.join("data/index"));
        let gone = folder.0.join("gone");
        let mut folders = all.clone();
        folders.extend([gone.clone(), folder.0.join("in/app")]);
        let (photos, missing) = done(scan(folders, Vec::new(), Some(index.clone())));
        let names: Vec<_> = photos.iter().map(Photo::name).collect();
        assert_eq!(names, ["IMG_20200101_100000.png", "b.jpg"]);
        assert_eq!(missing, [gone]);
        assert_eq!(photos[1].taken, "2024-06-12T14:03:22".parse().unwrap());
        assert!(photos[1].spot.is_some());

        // The next time, they are there at once.
        let news = scan(all.clone(), Vec::new(), Some(index.clone()));
        let Some(News::Known(known)) = news.first() else {
            panic!("the index is empty");
        };
        let known = known.clone();
        assert_eq!(known.len(), 2);
        assert_eq!(done(news).0, known);

        // What is known isn't read again.
        let mut other = photos.clone();
        other[0].taken = "1999-01-01T00:00:00".parse().unwrap();
        assert_eq!(done(scan(all.clone(), other.clone(), None)).0, other);
        std::fs::remove_file(&photos[1].path).unwrap();
        assert_eq!(done(scan(all, photos.clone(), None)).0, photos[..1]);
    }

    #[test]
    fn lines_of_the_index() {
        let mut all = vec![
            photo("/a b/ü%.jpg", "2024-01-01T00:00:00"),
            photo("/c.mov", "2024-01-02T10:00:00"),
            photo("/d.mov", "2024-01-03T10:00:00"),
        ];
        all[0].spot = Some((1.5, -2.25));
        (all[1].is_video, all[1].length) = (true, Some(75));
        all[2].is_video = true;
        let text = write_index(all.iter());
        assert_eq!(read_index(&text), all);
        assert_eq!(read_index(&format!("{text}what is this\n")), all);
        assert!(read_index("byo-photos 0\n/a 1 1").is_empty());
    }
}

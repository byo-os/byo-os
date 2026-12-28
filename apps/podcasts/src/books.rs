//! Audiobooks: files on this computer, which stay where they are and as they are.
//!
//! In the folder for them, a file at the top is a book, and so is a folder with files in it. In folders, each `.m4b` is a book of
//! its own, as these have all of one in them. A folder around others is who they are by, as in `Jane Austen/Emma/01.mp3`.

use std::collections::BTreeMap;
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use byo_kit::find::compare_names;
use byo_kit::icons;
use serde::{Deserialize, Serialize};

use crate::library::{read, write};
use crate::play::Part;
use crate::tags::{self, Tags};

const KINDS: [&str; 11] = [
    "m4b", "m4a", "mp3", "opus", "ogg", "oga", "flac", "aac", "wma", "wav", "mka",
];
const PICTURES: [&str; 4] = ["jpg", "jpeg", "png", "webp"];

/// How far in folders are looked into
const DEEPEST: usize = 4;
/// More books than that aren't shown.
const MOST: usize = 5000;

/// How large covers are at most
pub const COVER: u32 = 512;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Book {
    /// The file or folder, which is what everything about it is kept with
    pub path: String,
    pub title: String,
    pub author: String,
    /// In the order that they are heard in
    pub files: Vec<PathBuf>,
    pub cover: Option<PathBuf>,
}

/// A place that someone wants to find again
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bookmark {
    pub file: usize,
    pub position: f64,
    pub name: String,
}

/// How far someone is with a book
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    pub file: usize,
    /// In that file, in seconds
    pub position: f64,
    /// How long the files are, as far as that is known
    pub durations: BTreeMap<usize, f64>,
    pub is_finished: bool,
    pub at: i64,
    pub bookmarks: Vec<Bookmark>,
}

impl Mark {
    pub fn is_begun(&self) -> bool {
        !self.is_finished && (self.file > 0 || self.position > 0.0)
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    marks: BTreeMap<String, Mark>,
    /// Those that were opened from elsewhere
    others: Vec<PathBuf>,
}

#[derive(Default)]
pub struct Books {
    path: Option<PathBuf>,
    kept: Kept,
    pub all: Vec<Book>,
}

fn has_end(path: &Path, ends: &[&str]) -> bool {
    let end = path.extension().unwrap_or_default().to_string_lossy();
    ends.iter().any(|e| end.eq_ignore_ascii_case(e))
}

pub fn is_sound(path: &Path) -> bool {
    has_end(path, &KINDS)
}

fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// What is in a folder, in the order of names, without what is hidden
fn list(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let paths = entries.map(|e| e.path());
    let mut all: Vec<_> = paths.filter(|p| !name(p).starts_with('.')).collect();
    all.sort_by(|a, b| compare_names(&name(a), &name(b)));
    all
}

/// Whether a folder is only a part of a book, such as `CD 2`
fn is_part(folder: &Path) -> bool {
    let name = name(folder).to_lowercase();
    let rest = ["cd", "disc", "disk", "part"]
        .iter()
        .find_map(|w| name.strip_prefix(w));
    let rest = rest.map(|r| r.trim_start_matches([' ', '-', '_', '.']));
    rest.is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_digit()))
}

/// Where a cover that we have made of something is. It is another one if that has changed.
pub fn cover_path(covers: &Path, of: &Path) -> PathBuf {
    let time = fs::metadata(of).and_then(|m| m.modified()).ok();
    let time = time.and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    let mut hasher = DefaultHasher::new();
    (of, time).hash(&mut hasher);
    covers.join(format!("book-{:016x}.png", hasher.finish()))
}

/// Keep a picture as a cover. Returns whether it is one.
pub fn keep_cover(data: &[u8], path: &Path) -> bool {
    let png = icons::decode(data, COVER).and_then(|p| p.to_png());
    png.is_some_and(|png| match byo_kit::files::store(path, png) {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!("can't keep a cover: {e}");
            false
        }
    })
}

/// A picture next to the files, or the one in the first of them
fn cover(folder: Option<&Path>, first: &Path, tags: &Tags, covers: &Path) -> Option<PathBuf> {
    let mut pictures = folder.map(list).unwrap_or_default();
    pictures.retain(|p| has_end(p, &PICTURES));
    let is_cover = |p: &&PathBuf| {
        let name = stem(p).to_lowercase();
        ["cover", "folder", "front"]
            .iter()
            .any(|w| name.contains(w))
    };
    let next = pictures.iter().find(is_cover).or(pictures.first());
    let (of, data) = match next {
        Some(path) => (path.as_path(), None),
        None if tags.cover.is_empty() => return None,
        None => (first, Some(&tags.cover)),
    };
    let path = cover_path(covers, of);
    if path.exists() {
        return Some(path);
    }
    let is_kept = match data {
        Some(data) => keep_cover(data, &path),
        None => fs::read(of).is_ok_and(|data| keep_cover(&data, &path)),
    };
    is_kept.then_some(path)
}

/// A book of one file, or of all in a folder
fn book(path: &Path, files: Vec<PathBuf>, author: &str, covers: &Path) -> Option<Book> {
    let tags = tags::read(files.first()?);
    let is_file = path == files[0];
    let known = match (is_file, tags.album.is_empty()) {
        (_, false) => tags.album.as_str(),
        // In a folder, that is only the title of a chapter.
        (true, true) => tags.title.as_str(),
        (false, true) => "",
    };
    let title = match known {
        "" if is_file => stem(path),
        "" => name(path),
        known => known.to_owned(),
    };
    let author = if tags.artist.is_empty() {
        author
    } else {
        &tags.artist
    };
    Some(Book {
        path: path.to_string_lossy().into_owned(),
        title,
        author: author.to_owned(),
        cover: cover((!is_file).then_some(path), &files[0], &tags, covers),
        files,
    })
}

fn look(folder: &Path, author: &str, depth: usize, covers: &Path, found: &mut Vec<Book>) {
    let (folders, files): (Vec<_>, Vec<_>) = list(folder).into_iter().partition(|p| p.is_dir());
    let mut files: Vec<_> = files.into_iter().filter(|p| is_sound(p)).collect();
    let (parts, folders): (Vec<_>, Vec<_>) = folders.into_iter().partition(|p| is_part(p));
    let is_top = depth == 0;
    if !is_top {
        for part in &parts {
            files.extend(list(part).into_iter().filter(|p| is_sound(p)));
        }
    }
    let is_alone = |p: &PathBuf| is_top || has_end(p, &["m4b"]);
    let (alone, together): (Vec<_>, Vec<_>) = files.into_iter().partition(is_alone);
    // Several books are in a folder that is named after who they are by, but one is in its own.
    let folder_name = name(folder);
    let is_shelf = !is_top && alone.len() + folders.len() > 1;
    let by = if is_shelf {
        folder_name.as_str()
    } else {
        author
    };
    for file in alone {
        found.extend(book(&file.clone(), vec![file], by, covers));
    }
    if !together.is_empty() {
        found.extend(book(folder, together, author, covers));
    }
    let inside: Vec<_> = match is_top {
        true => folders.into_iter().chain(parts).collect(),
        false => folders,
    };
    for inner in inside {
        if depth < DEEPEST && found.len() < MOST {
            let author = if is_top { "" } else { &folder_name };
            look(&inner, author, depth + 1, covers, found);
        }
    }
}

/// The files of a book as its chapters
pub fn parts(files: &[PathBuf]) -> Vec<Part> {
    let part = |(file, path): (usize, &PathBuf)| Part {
        file,
        start: 0.0,
        title: stem(path),
    };
    files.iter().enumerate().map(part).collect()
}

/// All books in the folder for them, and those that were opened from elsewhere. This reads a bit of each, so it is for a thread of
/// its own.
pub fn scan(folder: &Path, others: &[PathBuf], covers: &Path) -> Vec<Book> {
    let mut found = Vec::new();
    look(folder, "", 0, covers, &mut found);
    for path in others {
        let path_name = path.to_string_lossy();
        if found.iter().any(|b| b.path == path_name) {
            continue;
        }
        if path.is_dir() {
            look(path, "", 1, covers, &mut found);
        } else if path.is_file() {
            found.extend(book(path, vec![path.clone()], "", covers));
        }
    }
    found.sort_by(|a, b| compare_names(&a.title, &b.title));
    found.dedup_by(|a, b| a.path == b.path);
    found
}

impl Books {
    pub fn load(path: PathBuf) -> Self {
        Self {
            kept: read(&path),
            path: Some(path),
            all: Vec::new(),
        }
    }

    pub fn save(&self) -> io::Result<()> {
        match &self.path {
            Some(path) => write(path, &self.kept),
            None => Ok(()),
        }
    }

    pub fn find(&self, path: &str) -> Option<&Book> {
        self.all.iter().find(|b| b.path == path)
    }

    pub fn mark(&self, path: &str) -> Mark {
        self.kept.marks.get(path).cloned().unwrap_or_default()
    }

    pub fn mark_mut(&mut self, path: &str) -> &mut Mark {
        self.kept.marks.entry(path.to_owned()).or_default()
    }

    pub fn others(&self) -> &[PathBuf] {
        &self.kept.others
    }

    pub fn add(&mut self, path: PathBuf) {
        if !self.kept.others.contains(&path) {
            self.kept.others.push(path);
        }
    }

    /// Whether it can be taken out of the list, as it isn't in the folder for books
    pub fn is_other(&self, path: &str) -> bool {
        self.kept.others.iter().any(|p| p.to_string_lossy() == path)
    }

    /// Take one out of the list. The file stays.
    pub fn remove(&mut self, path: &str) {
        self.kept.others.retain(|p| p.to_string_lossy() != path);
        self.all.retain(|b| b.path != path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Folder;

    #[test]
    fn what_is_a_book() {
        let folder = Folder::new();
        for file in [
            "Whole.m4b",
            "notes.txt",
            "Emma/10.mp3",
            "Emma/2.mp3",
            "Austen/Persuasion/CD 1/1.mp3",
            "Austen/Persuasion/CD 2/1.mp3",
            "Austen/A.m4b",
            "Austen/B.M4B",
            ".hidden/1.mp3",
            "Empty/a.txt",
        ] {
            let path = folder.0.join("books").join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        let other = folder.0.join("Other.mp3");
        fs::write(&other, "").unwrap();
        let books = folder.0.join("books");
        let all = scan(
            &books,
            &[other, folder.0.join("gone.mp3")],
            &folder.0.join("covers"),
        );
        let all: Vec<_> = all
            .iter()
            .map(|b| format!("{}/{}/{}", b.author, b.title, b.files.len()))
            .collect();
        assert_eq!(
            all,
            [
                "Austen/A/1",
                "Austen/B/1",
                "/Emma/2",
                "/Other/1",
                "Austen/Persuasion/2",
                "/Whole/1"
            ]
        );
    }

    #[test]
    fn names_in_order() {
        let folder = Folder::new();
        let emma = folder.0.join("Emma");
        fs::create_dir_all(&emma).unwrap();
        for name in ["10.mp3", "2.mp3", "1.mp3"] {
            fs::write(emma.join(name), "").unwrap();
        }
        let all = scan(&folder.0, &[], &folder.0.join("covers"));
        let names: Vec<_> = all[0].files.iter().map(|f| stem(f)).collect();
        assert_eq!(names, ["1", "2", "10"]);
        assert!(is_part(Path::new("/a/Disc_02")) && !is_part(Path::new("/a/Part of it")));
    }

    #[test]
    fn it_stays() {
        let folder = Folder::new();
        let path = folder.0.join("books.json");
        let mut books = Books::load(path.clone());
        books.mark_mut("/a").durations.insert(3, 1.5);
        books.add("/b".into());
        books.add("/b".into());
        books.save().unwrap();
        let mut books = Books::load(path);
        assert_eq!(books.mark("/a").durations[&3], 1.5);
        assert_eq!(books.others().len(), 1);
        books.remove("/b");
        assert!(!books.is_other("/b"));
    }
}

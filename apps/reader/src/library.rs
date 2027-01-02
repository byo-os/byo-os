//! The books in a folder, and what someone did with them: how far they are, bookmarks and highlights.
//!
//! Books are ordinary files, which people can put there themselves. What is about one is in a file of ours, by what the book
//! says it is, so it stays if the file is moved or gets another name.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use byo_kit::files;
use byo_kit::out::clean;
use byo_kit::tr_later;
use serde::{Deserialize, Serialize};

use crate::epub::{About, Book, Trouble};
use crate::paper::Spot;
use crate::work;

const MOST_BOOKS: usize = 20_000;
const DEEPEST: usize = 4;
/// Covers are kept as pictures of this size.
const COVER: u32 = 480;

/// A book on the shelf
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub path: PathBuf,
    /// What the file was like when it was read
    pub size: u64,
    pub modified: u64,
    /// Which book it is, see [`key`]
    pub key: String,
    pub title: String,
    pub author: String,
    /// There is a picture of it, see [`cover`].
    pub has_cover: bool,
    /// Why it can't be read
    pub is_protected: bool,
    pub is_broken: bool,
}

/// Which book it is, also if someone has another copy of the file
pub fn key(about: &About) -> String {
    let mut hasher = DefaultHasher::new();
    (&about.identifier, &about.title, &about.authors).hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

fn times(path: &Path) -> Option<(u64, u64)> {
    let info = fs::metadata(path).ok()?;
    let modified = info.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    info.is_file().then_some((info.len(), modified.as_secs()))
}

fn add_files(folder: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(all) = fs::read_dir(folder) else {
        return;
    };
    for entry in all.flatten() {
        let path = entry.path();
        let is_hidden = entry.file_name().as_encoded_bytes().starts_with(b".");
        if is_hidden || found.len() >= MOST_BOOKS {
            continue;
        }
        let is_book = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("epub"));
        match entry.file_type() {
            // A folder with that name is a book, too, but only Apple makes these.
            Ok(kind) if kind.is_dir() && depth < DEEPEST && !is_book => {
                add_files(&path, depth + 1, found)
            }
            Ok(kind) if !kind.is_dir() && is_book => found.push(path),
            _ => {}
        }
    }
}

fn index(cache: &Path) -> PathBuf {
    cache.join("books.json")
}

pub fn cover(cache: &Path, key: &str) -> PathBuf {
    cache.join("covers").join(format!("{key}.png"))
}

/// What was in the folder the last time
pub fn remembered(cache: &Path) -> Vec<Entry> {
    let data = fs::read(index(cache)).unwrap_or_default();
    serde_json::from_slice(&data).unwrap_or_default()
}

/// Look through the folder. Only books that are new or have changed are opened.
pub fn scan(folder: &Path, cache: &Path) -> Vec<Entry> {
    let old = remembered(cache);
    let old: HashMap<&Path, &Entry> = old.iter().map(|e| (e.path.as_path(), e)).collect();
    let mut paths = Vec::new();
    add_files(folder, 0, &mut paths);
    let one = |path: PathBuf| {
        let (size, modified) = times(&path)?;
        let known = old.get(path.as_path());
        let known = known.filter(|e| (e.size, e.modified) == (size, modified));
        Some(match known {
            Some(known) => (*known).clone(),
            None => read(&path, size, modified, cache),
        })
    };
    let mut entries: Vec<Entry> = paths.into_iter().filter_map(one).collect();
    entries.sort_by(|a, b| byo_kit::find::compare_names(&a.title, &b.title));
    let saved = serde_json::to_vec(&entries).map_err(io::Error::from);
    if let Err(e) = saved.and_then(|data| files::store(&index(cache), data)) {
        tracing::warn!("can't keep the list of books: {e}");
    }
    entries
}

fn read(path: &Path, size: u64, modified: u64, cache: &Path) -> Entry {
    let mut entry = Entry {
        path: path.to_owned(),
        size,
        modified,
        title: name_of(path),
        ..Entry::default()
    };
    let mut book = match Book::open(path) {
        Ok(book) => book,
        Err(trouble) => {
            entry.is_protected = trouble == Trouble::Protected;
            entry.is_broken = !entry.is_protected;
            return entry;
        }
    };
    entry.key = key(&book.about);
    if !book.about.title.is_empty() {
        entry.title = clean(&book.about.title, 300);
    }
    entry.author = clean(&book.about.authors.join(", "), 300);
    entry.has_cover = make_cover(&mut book, cache).is_some();
    entry
}

pub fn name_of(path: &Path) -> String {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    clean(&name, 300)
}

/// Keep a small picture of the cover. If the book doesn't say which it is, it is the first one on its first page.
pub fn make_cover(book: &mut Book, cache: &Path) -> Option<()> {
    let to = cover(cache, &key(&book.about));
    if to.exists() {
        return Some(());
    }
    let name = book.about.cover.clone().or_else(|| {
        let blocks = book.read_page(0);
        blocks.into_iter().take(3).find_map(|b| match b.kind {
            crate::content::Kind::Picture { key, .. } => Some(key),
            _ => None,
        })
    })?;
    let data = book.file(&name)?;
    let (picture, _) = work::decode(&data, COVER)?;
    files::store(&to, picture.to_png()?).ok()
}

/// Copy a book into the folder, unless it is there already. Returns where it is.
pub fn add(path: &Path, folder: &Path) -> io::Result<PathBuf> {
    match path.starts_with(folder) {
        true => Ok(path.to_owned()),
        false => add_new(path, folder),
    }
}

/// The same for one that isn't among them yet, wherever it is
pub fn add_new(path: &Path, folder: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let mut to = folder.join(name);
    let size = fs::metadata(path)?.len();
    let stem = name_of(path);
    for n in 2..1000 {
        match fs::metadata(&to) {
            Err(_) => break,
            // The same one again
            Ok(info) if info.len() == size && fs::read(&to)? == fs::read(path)? => return Ok(to),
            Ok(_) => to = folder.join(format!("{stem} {n}.epub")),
        }
    }
    // Whoever looks into the folder meanwhile doesn't find a half one.
    let part = folder.join(format!(".{stem}.{}.part", std::process::id()));
    let copied = fs::copy(path, &part).and_then(|_| fs::rename(&part, &to));
    if copied.is_err() {
        let _ = fs::remove_file(&part);
    }
    copied.map(|()| to)
}

// -- What someone did -----------------------------------------------------------------

/// A place in a book: the file with the page, and where in that
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    pub page: usize,
    #[serde(flatten)]
    pub spot: Spot,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bookmark {
    pub place: Place,
    /// How the text goes on there
    pub text: String,
    /// In seconds since 1970
    pub made: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Highlight {
    pub from: Place,
    pub to: Spot,
    /// One of [`COLORS`]
    pub color: String,
    pub text: String,
    pub note: String,
    pub made: i64,
}

/// Names, labels and classes
pub const COLORS: [(&str, &str, &str); 4] = [
    ("yellow", tr_later!("Yellow"), "bg-yellow-400/40"),
    ("green", tr_later!("Green"), "bg-green-400/35"),
    ("blue", tr_later!("Blue"), "bg-sky-400/35"),
    ("pink", tr_later!("Pink"), "bg-pink-400/35"),
];

pub fn class_of(color: &str) -> &'static str {
    let found = COLORS.iter().find(|(name, ..)| *name == color);
    found.unwrap_or(&COLORS[0]).2
}

/// What is kept about one book
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub place: Place,
    /// From 0 to 1
    pub share: f64,
    /// When it was open the last time, in seconds since 1970. 0 if it never was.
    pub opened: i64,
    pub bookmarks: Vec<Bookmark>,
    pub highlights: Vec<Highlight>,
    pub is_finished: bool,
}

/// What is kept about all books, by their keys
pub struct States {
    /// Nothing is saved without one, such as in tests.
    folder: Option<PathBuf>,
    all: BTreeMap<String, State>,
}

impl States {
    pub fn load(folder: Option<PathBuf>) -> Self {
        let mut all = BTreeMap::new();
        let files = folder.as_ref().and_then(|f| fs::read_dir(f).ok());
        for entry in files.into_iter().flatten().flatten() {
            let path = entry.path();
            let key = path
                .file_stem()
                .and_then(|s| s.to_str())
                .filter(|_| path.extension().is_some_and(|e| e == "json"));
            let state = fs::read(&path)
                .ok()
                .and_then(|data| serde_json::from_slice(&data).ok());
            if let (Some(key), Some(state)) = (key, state) {
                all.insert(key.to_owned(), state);
            }
        }
        Self { folder, all }
    }

    pub fn get(&self, key: &str) -> Option<&State> {
        self.all.get(key)
    }

    pub fn put(&mut self, key: &str, state: State) -> io::Result<()> {
        if self.all.get(key) == Some(&state) {
            return Ok(());
        }
        if let Some(folder) = &self.folder {
            let data = serde_json::to_vec_pretty(&state)?;
            files::store(&folder.join(format!("{key}.json")), data)?;
        }
        self.all.insert(key.to_owned(), state);
        Ok(())
    }
}

/// All notes and highlights of a book as Markdown, for other programs
pub fn export(title: &str, author: &str, highlights: &[Highlight]) -> String {
    let mut out = format!("# {title}\n");
    if !author.is_empty() {
        out += &format!("\n{author}\n");
    }
    for highlight in highlights {
        out += &format!("\n> {}\n", highlight.text.replace('\n', "\n> "));
        if !highlight.note.is_empty() {
            out += &format!("\n{}\n", highlight.note);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::epub::tests::{files, write};
    use crate::tests::Folder;

    #[test]
    fn a_folder_of_books() {
        let folder = Folder::new();
        let (books, cache) = (folder.file("books"), folder.file("cache"));
        fs::create_dir_all(books.join("More")).unwrap();
        write(&books.join("More/a.epub"), &files());
        fs::write(books.join("b.EPUB"), "nothing").unwrap();
        fs::write(books.join("c.txt"), "x").unwrap();
        let found = scan(&books, &cache);
        let titles: Vec<_> = found
            .iter()
            .map(|e| (e.title.as_str(), e.is_broken))
            .collect();
        assert_eq!(titles, [("A & B", false), ("b", true)]);
        assert_eq!(
            (found[0].author.as_str(), found[0].has_cover),
            ("Ana, Ben", false)
        );
        assert_eq!(remembered(&cache), found);
        // It isn't opened again, as its time and size are the same.
        assert_eq!(scan(&books, &cache), found);
    }

    #[test]
    fn adding() {
        let folder = Folder::new();
        let books = folder.file("books");
        let from = folder.file("a.epub");
        fs::write(&from, "one").unwrap();
        let first = add(&from, &books).unwrap();
        assert_eq!(first, books.join("a.epub"));
        assert_eq!(add(&from, &books).unwrap(), first);
        assert_eq!(add(&first, &books).unwrap(), first);
        fs::write(&from, "two").unwrap();
        assert_eq!(add(&from, &books).unwrap(), books.join("a 2.epub"));
        assert_eq!(fs::read_dir(&books).unwrap().count(), 2);
    }

    #[test]
    fn what_is_kept() {
        let folder = Folder::new();
        let mut states = States::load(Some(folder.file("states")));
        let mut state = State {
            share: 0.5,
            ..State::default()
        };
        state.place.page = 3;
        state.place.spot = Spot::new(4, 5);
        state.highlights.push(Highlight {
            text: "One\ntwo".into(),
            note: "Why?".into(),
            ..Highlight::default()
        });
        states.put("k", state.clone()).unwrap();
        let again = States::load(Some(folder.file("states")));
        assert_eq!(again.get("k"), Some(&state));
        assert_eq!(
            export("A", "", &state.highlights),
            "# A\n\n> One\n> two\n\nWhy?\n"
        );
        assert_eq!(class_of("nothing"), class_of("yellow"));
    }
}

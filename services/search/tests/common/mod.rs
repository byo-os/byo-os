#![allow(dead_code, reason = "not all tests use everything")]

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use byo_search::extract;
use byo_search::find::{FileHit, Live, Options, files};
use byo_search::indexer::{Choice, Indexer};
use byo_search::kinds::Reader;
use byo_search::query::Query;
use byo_search::rules::Excluded;
use byo_search::worker::{Outcome, ReadFiles};
use jiff::civil::{Weekday, date};

/// A folder of its own for each test, which is gone after it
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("byo-search-test-{}-{next}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(path.join("home")).unwrap();
        // The folder for temporary files on a Mac is a link.
        Self(path.canonicalize().unwrap())
    }

    pub fn home(&self) -> PathBuf {
        self.0.join("home")
    }

    pub fn index(&self) -> PathBuf {
        self.0.join("index")
    }

    /// A file that nobody has touched for an hour
    pub fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.home().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        age(&path);
        path
    }
}

pub fn age(path: &Path) {
    let file = File::options().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(3600))
        .unwrap();
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Reads files in this process, and remembers how often
#[derive(Clone, Default)]
pub struct Plain(pub Arc<Mutex<Vec<Reader>>>);

impl ReadFiles for Plain {
    fn read(&mut self, reader: Reader, mut file: File) -> Outcome {
        self.0.lock().unwrap().push(reader);
        match extract::read(reader, &mut file) {
            Ok(found) => Outcome::Found(found),
            Err(problem) => Outcome::Unreadable(problem),
        }
    }

    fn can_read(&self, reader: Reader) -> bool {
        reader.program().is_none()
    }
}

pub struct Indexed {
    pub live: Arc<Live>,
    pub indexer: Indexer,
}

impl Indexed {
    pub fn new(folder: &Folder) -> Self {
        Self::with(folder, Choice::default())
    }

    pub fn with(folder: &Folder, choice: Choice) -> Self {
        let live = Arc::new(Live::new(&folder.index()));
        let files = Box::new(Plain::default());
        let mut indexer =
            Indexer::new(&folder.index(), &folder.home(), live.clone(), files).unwrap();
        indexer.begin(choice).unwrap();
        let mut indexed = Self { live, indexer };
        indexed.scan();
        indexed
    }

    pub fn scan(&mut self) {
        self.indexer.scan();
        self.indexer.finish().unwrap();
    }

    pub fn find(&self, text: &str) -> Vec<FileHit> {
        let query = Query::parse(text, date(2026, 12, 29), Weekday::Monday);
        let options = Options {
            folder: None,
            excluded: &Excluded::default(),
            limit: 200,
            has_snippets: true,
        };
        files(&self.live, &query, &options, None, |_| ())
            .unwrap()
            .unwrap()
    }

    /// The names of what is found
    pub fn names(&self, text: &str) -> Vec<String> {
        let hits = self.find(text).into_iter();
        hits.map(|h| h.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect()
    }
}

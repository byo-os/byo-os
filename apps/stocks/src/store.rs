//! The last answers, so that there are prices at once, and nobody is asked twice for the same.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::files;
use crate::sources::Data;

/// How long something is kept that nobody looks at any more
const KEPT: Duration = Duration::from_secs(60 * 24 * 60 * 60);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    /// When the server has said this, in seconds
    pub checked: i64,
    /// What `Last-Modified` was, exactly as it was
    #[serde(default)]
    pub since: String,
    /// What was asked for, see `Ask`
    #[serde(default)]
    pub about: Vec<String>,
    pub data: Data,
}

impl Kept {
    pub fn new(data: Data, checked: i64) -> Self {
        Self {
            checked,
            since: String::new(),
            about: Vec::new(),
            data,
        }
    }
}

pub struct Store {
    /// Without one, it is only in memory.
    folder: Option<PathBuf>,
    /// Those that were looked for, also if they aren't there
    kept: RefCell<HashMap<String, Option<Rc<Kept>>>>,
}

impl Store {
    pub fn open(folder: PathBuf) -> Self {
        remove_old(&folder);
        Self {
            folder: Some(folder),
            kept: RefCell::default(),
        }
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self {
            folder: None,
            kept: RefCell::default(),
        }
    }

    fn path(&self, key: &str) -> Option<PathBuf> {
        let name = byo_kit::uri::encode(key.as_bytes()).replace('/', "%2F");
        Some(self.folder.as_ref()?.join(name + ".json"))
    }

    pub fn get(&self, key: &str) -> Option<Rc<Kept>> {
        if let Some(kept) = self.kept.borrow().get(key) {
            return kept.clone();
        }
        let data = self.path(key).and_then(|path| fs::read(path).ok());
        let kept = data.and_then(|d| serde_json::from_slice(&d).ok());
        let kept = kept.map(Rc::new);
        self.kept.borrow_mut().insert(key.to_owned(), kept.clone());
        kept
    }

    pub fn put(&mut self, key: &str, kept: Kept) {
        if let Some(path) = self.path(key) {
            let result = serde_json::to_vec(&kept).map_err(std::io::Error::from);
            if let Err(e) = result.and_then(|data| files::write(&path, &data)) {
                tracing::warn!("can't keep prices: {e}");
            }
        }
        let kept = Some(Rc::new(kept));
        self.kept.get_mut().insert(key.to_owned(), kept);
    }

    /// Nothing is different since then.
    pub fn is_same(&mut self, key: &str, now: i64) {
        if let Some(kept) = self.get(key) {
            let kept = Kept {
                checked: now,
                ..(*kept).clone()
            };
            self.put(key, kept);
        }
    }
}

fn remove_old(folder: &Path) {
    let files = fs::read_dir(folder).into_iter().flatten().flatten();
    let is_old = |time: SystemTime| time.elapsed().is_ok_and(|age| age > KEPT);
    for file in files {
        let time = file.metadata().and_then(|m| m.modified());
        if time.is_ok_and(is_old) {
            let _ = fs::remove_file(file.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::Folder;
    use crate::item::Point;

    #[test]
    fn answers_stay() {
        let folder = Folder::new();
        let data = Data::Points(vec![Point { at: 5, value: 1.5 }]);
        let mut store = Store::open(folder.0.clone());
        assert_eq!(store.get("a/../b"), None);
        store.put("a/../b", Kept::new(data.clone(), 7));
        store.is_same("a/../b", 9);
        let store = Store::open(folder.0.clone());
        let kept = store.get("a/../b").unwrap();
        assert_eq!((kept.checked, &kept.data), (9, &data));
        assert!(folder.0.join("a%2F..%2Fb.json").exists());
    }
}

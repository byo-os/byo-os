//! What was translated before, and what people want to keep. It is in one file, which only this user can read.

use std::path::{Path, PathBuf};
use std::{fs, io};

use serde_json::{Value, json};

/// How many are kept, besides favorites
pub const MOST: usize = 200;

/// Longer ones aren't kept, as they would make the file large. They are files of their own anyway.
const LONGEST: usize = 20_000;

/// Languages have their English names here.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Entry {
    pub from: String,
    pub to: String,
    pub text: String,
    pub result: String,
    pub is_favorite: bool,
}

#[derive(Debug, Default)]
pub struct Store {
    /// `None` if nothing is kept
    pub path: Option<PathBuf>,
    /// The newest one first
    pub entries: Vec<Entry>,
    /// The language that was chosen last
    pub to: String,
}

fn read(value: &Value) -> Option<Entry> {
    let text = |name: &str| value.get(name)?.as_str().map(str::to_owned);
    Some(Entry {
        from: text("from").unwrap_or_default(),
        to: text("to")?,
        text: text("text")?,
        result: text("result")?,
        is_favorite: value.get("favorite").and_then(Value::as_bool) == Some(true),
    })
}

impl Store {
    pub fn load(path: &Path) -> io::Result<Self> {
        let content = match fs::read(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => b"{}".to_vec(),
            content => content?,
        };
        let value: Value = serde_json::from_slice(&content)?;
        let entries = value.get("entries").and_then(Value::as_array);
        Ok(Self {
            path: Some(path.to_owned()),
            entries: entries.into_iter().flatten().filter_map(read).collect(),
            to: value["to"].as_str().unwrap_or_default().to_owned(),
        })
    }

    pub fn save(&self) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let entries = self.entries.iter().map(|e| {
            json!({
                "from": e.from,
                "to": e.to,
                "text": e.text,
                "result": e.result,
                "favorite": e.is_favorite,
            })
        });
        let all = json!({ "to": self.to, "entries": entries.collect::<Vec<_>>() });
        byo_kit::files::store(path, all.to_string())
    }

    fn position(&self, of: &Entry) -> Option<usize> {
        let is_same = |e: &Entry| e.text == of.text && e.to == of.to;
        self.entries.iter().position(is_same)
    }

    pub fn is_favorite(&self, of: &Entry) -> bool {
        let found = self.position(of).map(|i| &self.entries[i]);
        found.is_some_and(|e| e.is_favorite)
    }

    /// Something was translated. `last` is what was there before in the same text, while someone went on typing, so this takes its
    /// place. Favorites stay as they are.
    pub fn add(&mut self, mut new: Entry, last: Option<&Entry>) {
        if new.text.len() + new.result.len() > LONGEST {
            return;
        }
        if let Some(i) = last.and_then(|last| self.position(last))
            && !self.entries[i].is_favorite
        {
            self.entries.remove(i);
        }
        if let Some(i) = self.position(&new) {
            new.is_favorite |= self.entries.remove(i).is_favorite;
        }
        self.entries.insert(0, new);
        let mut left = MOST;
        self.entries.retain(|e| {
            left = left.saturating_sub(usize::from(!e.is_favorite));
            e.is_favorite || left > 0
        });
    }

    pub fn set_favorite(&mut self, of: &Entry, is_favorite: bool) {
        match self.position(of) {
            Some(i) => self.entries[i].is_favorite = is_favorite,
            None => self.entries.insert(
                0,
                Entry {
                    is_favorite,
                    ..of.clone()
                },
            ),
        }
    }

    pub fn remove(&mut self, of: &Entry) {
        if let Some(i) = self.position(of) {
            self.entries.remove(i);
        }
    }

    pub fn clear(&mut self) {
        self.entries.retain(|e| e.is_favorite);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(text: &str) -> Entry {
        Entry {
            from: "English".into(),
            to: "German".into(),
            text: text.into(),
            result: text.to_uppercase(),
            is_favorite: false,
        }
    }

    fn texts(store: &Store) -> Vec<&str> {
        store.entries.iter().map(|e| e.text.as_str()).collect()
    }

    #[test]
    fn one_for_each_text() {
        let mut store = Store::default();
        store.add(entry("Good"), None);
        // Someone goes on typing.
        store.add(entry("Good day"), Some(&entry("Good")));
        assert_eq!(texts(&store), ["Good day"]);
        store.add(entry("Bye"), None);
        store.set_favorite(&entry("Good day"), true);
        // What someone wants to keep doesn't go away by typing.
        store.add(entry("Good day to you"), Some(&entry("Good day")));
        assert_eq!(texts(&store), ["Good day to you", "Bye", "Good day"]);
        store.add(entry("Good day"), None);
        assert!(store.entries[0].is_favorite && store.entries.len() == 3);
        for i in 0..MOST + 5 {
            store.add(entry(&i.to_string()), None);
        }
        assert!(store.is_favorite(&entry("Good day")));
        assert!(store.entries.len() <= MOST + 1);
        store.clear();
        assert_eq!(texts(&store), ["Good day"]);
        store.remove(&entry("Good day"));
        assert!(store.entries.is_empty());
    }

    #[test]
    fn in_a_file() {
        let folder = std::env::temp_dir().join(format!("byo-translate-{}", std::process::id()));
        let path = folder.join("history.json");
        let mut store = Store::load(&path).unwrap();
        assert!(store.entries.is_empty());
        store.add(entry("a \"b\"\n"), None);
        store.to = "German".into();
        store.save().unwrap();
        let again = Store::load(&path).unwrap();
        assert_eq!((&again.entries, &*again.to), (&store.entries, "German"));
        fs::write(&path, "{ no").unwrap();
        assert!(Store::load(&path).is_err());
        fs::remove_dir_all(&folder).unwrap();
    }
}

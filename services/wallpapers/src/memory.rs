//! What is kept: which pictures are shown now and which were, the lists that were asked for, and when somebody may be
//! asked again.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::source::{Entry, Picture};

/// How many pictures that were shown are remembered, so that they don't come again soon
const SEEN: usize = 3000;
/// How many bytes of pictures that nobody sees any more are kept
const KEPT: u64 = 100_000_000;

/// A picture that is shown
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Slot {
    pub picture: Picture,
    pub file: PathBuf,
    /// Since when, in seconds
    pub since: i64,
    /// What it was chosen for. With something else in the settings, there has to be another one.
    pub source: String,
    pub topic: String,
}

/// When a source can be asked again, and why
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Wait {
    pub until: i64,
    pub failures: u32,
    pub text: String,
    /// It has said so itself, so it also counts if someone wants another picture now.
    pub is_strict: bool,
}

/// All of it is in one file. What isn't in it, or makes no sense, is as if there was nothing yet.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    pub slots: BTreeMap<String, Slot>,
    /// IDs of pictures, the oldest first
    pub seen: Vec<String>,
    /// Those that nobody wants to see again
    pub hidden: Vec<String>,
    pub waits: BTreeMap<String, Wait>,
}

/// A part of a list that was asked for
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct List {
    /// Where all of it began
    pub first: String,
    pub checked: i64,
    pub entries: Vec<Entry>,
    pub next: Option<String>,
}

pub type Lists = BTreeMap<String, List>;

impl Memory {
    pub fn see(&mut self, id: &str) {
        self.seen.retain(|s| s != id);
        self.seen.push(id.to_owned());
        let old = self.seen.len().saturating_sub(SEEN);
        self.seen.drain(..old);
    }

    pub fn hide(&mut self, id: &str) {
        if !self.hidden.iter().any(|h| h == id) {
            self.hidden.push(id.to_owned());
        }
    }

    /// Everything of a source was shown, so it begins again.
    pub fn forget_seen(&mut self, source: &str) {
        let now: Vec<_> = self.slots.values().map(|s| s.picture.id.clone()).collect();
        let is_its = |id: &str| id.split('-').next() == Some(source);
        self.seen.retain(|id| !is_its(id) || now.contains(id));
    }

    pub fn is_used(&self, id: &str) -> bool {
        self.seen.iter().chain(&self.hidden).any(|s| s == id)
    }
}

pub fn read<T: Default + DeserializeOwned>(path: &Path) -> T {
    let Ok(text) = std::fs::read_to_string(path) else {
        return T::default();
    };
    serde_json::from_str(&text).unwrap_or_else(|e| {
        tracing::warn!("{} makes no sense: {e}", path.display());
        T::default()
    })
}

/// Either all of it is there afterwards, or what was there before.
pub fn write(path: &Path, value: &impl Serialize) {
    let new = path.with_extension("new");
    let write = || -> io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(&new, serde_json::to_vec(value)?)?;
        std::fs::rename(&new, path)
    };
    if let Err(e) = write() {
        tracing::warn!("can't write {}: {e}", path.display());
    }
}

/// Delete pictures that aren't shown any more, the oldest first, until the others aren't too large together.
pub fn tidy(folder: &Path, used: &[PathBuf], most: u64) {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let files = files.filter_map(|f| {
        let (path, facts) = (f.path(), f.metadata().ok()?);
        let end = path.extension()?.to_str()?;
        let is_picture = facts.is_file() && matches!(end, "jpg" | "png" | "new");
        let time = facts.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        (is_picture && !used.contains(&path)).then_some((time, facts.len(), path))
    });
    let mut files: Vec<_> = files.collect();
    files.sort_by_key(|(time, ..)| std::cmp::Reverse(*time));
    let mut sum = 0;
    for (_, size, path) in files {
        sum += size;
        if sum > most {
            let _ = std::fs::remove_file(path);
        }
    }
}

pub fn tidy_usual(folder: &Path, used: &[PathBuf]) {
    tidy(folder, used, KEPT);
}

/// Where pictures and lists are. All of it can be made again.
pub fn cache_folder() -> PathBuf {
    let home = byo_kit::folders::home();
    if cfg!(target_os = "macos") {
        return home.join("Library/Caches/byo-os/wallpapers");
    }
    let cache = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
    let cache = cache.filter(|c| c.is_absolute());
    cache
        .unwrap_or_else(|| home.join(".cache"))
        .join("byo-os/wallpapers")
}

pub fn path() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let data = data.filter(|d| d.is_absolute());
    data.unwrap_or_else(|| byo_kit::folders::home().join(".local/share"))
        .join("byo-os/wallpapers/state.json")
}

/// Copy a picture to where people have theirs, with a line about who made it, as a license can want that.
pub fn keep(slot: &Slot, folder: &Path) -> io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let is_good = |c: &char| {
        !c.is_control() && !matches!(c, '/' | '\\' | ':' | '"' | '*' | '?' | '<' | '>' | '|')
    };
    let name: String = slot
        .picture
        .title
        .chars()
        .filter(is_good)
        .take(80)
        .collect();
    let name = match name.trim().trim_start_matches('.') {
        "" => "Picture",
        name => name,
    };
    let end = slot
        .file
        .extension()
        .map_or("jpg".into(), |e| e.to_string_lossy());
    let names = std::iter::once(format!("{name}.{end}"));
    let mut names = names.chain((2..1000).map(|n| format!("{name} {n}.{end}")));
    let mut from = std::fs::File::open(&slot.file)?;
    let (mut to, path) = loop {
        let Some(name) = names.next() else {
            return Err(io::ErrorKind::AlreadyExists.into());
        };
        let path = folder.join(name);
        match std::fs::File::create_new(&path) {
            Ok(file) => break (file, path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    };
    io::copy(&mut from, &mut to)?;
    let p = &slot.picture;
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    let mut lines = vec![file.into_owned(), format!("{} by {}", p.title, p.by)];
    lines.extend([&p.license, &p.license_url, &p.page].map(String::clone));
    lines.retain(|l| !l.is_empty());
    let mut credits = std::fs::File::options()
        .append(true)
        .create(true)
        .open(folder.join("Credits.txt"))?;
    io::Write::write_all(&mut credits, format!("{}\n\n", lines.join("\n")).as_bytes())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("byo-walls-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn what_was_seen() {
        let mut memory = Memory::default();
        for n in 0..SEEN + 5 {
            memory.see(&format!("met-{n}"));
        }
        assert_eq!((memory.seen.len(), &*memory.seen[0]), (SEEN, "met-5"));
        memory.see("artic-1");
        memory.hide("met-7");
        memory.forget_seen("met");
        assert_eq!(memory.seen, ["artic-1"]);
        assert!(memory.is_used("met-7") && !memory.is_used("met-8"));
    }

    #[test]
    fn it_can_be_read_again() {
        let folder = folder("state");
        let path = folder.join("a/state.json");
        let mut memory = Memory::default();
        memory.see("met-1");
        memory.slots.insert(String::new(), Slot::default());
        write(&path, &memory);
        assert_eq!(read::<Memory>(&path), memory);
        std::fs::write(&path, "{\"seen\": [\"a-1\"]}").unwrap();
        assert_eq!(read::<Memory>(&path).seen, ["a-1"]);
        std::fs::write(&path, "nonsense").unwrap();
        assert_eq!(read::<Memory>(&path), Memory::default());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn old_pictures_go() {
        let folder = folder("tidy");
        for name in ["now.jpg", "a.jpg", "b.png", "lists.json"] {
            std::fs::write(folder.join(name), [0; 10]).unwrap();
        }
        let left = || std::fs::read_dir(&folder).unwrap().count();
        tidy(&folder, &[folder.join("now.jpg")], 20);
        assert_eq!(left(), 4);
        tidy(&folder, &[folder.join("now.jpg")], 10);
        assert_eq!(left(), 3);
        tidy(&folder, &[folder.join("now.jpg")], 0);
        assert!(left() == 2 && folder.join("now.jpg").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn keeping_one() {
        let folder = folder("keep");
        let file = folder.join("met-1.jpg");
        std::fs::write(&file, "picture").unwrap();
        let slot = Slot {
            picture: Picture {
                title: "../A: “b”".into(),
                by: "Ana".into(),
                license: "CC BY 4.0".into(),
                page: "https://a.org/1".into(),
                ..Picture::default()
            },
            file,
            ..Slot::default()
        };
        let to = folder.join("Wallpapers");
        assert_eq!(keep(&slot, &to).unwrap(), to.join("A “b”.jpg"));
        assert_eq!(keep(&slot, &to).unwrap(), to.join("A “b” 2.jpg"));
        assert_eq!(
            std::fs::read_to_string(to.join("A “b” 2.jpg")).unwrap(),
            "picture"
        );
        let credits = std::fs::read_to_string(to.join("Credits.txt")).unwrap();
        assert!(
            credits.contains(" by Ana\nCC BY 4.0\nhttps://a.org/1\n\n"),
            "{credits}"
        );
        std::fs::remove_dir_all(folder).unwrap();
    }
}

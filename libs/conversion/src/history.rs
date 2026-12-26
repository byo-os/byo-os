//! What people have chosen, in a file that is written by a thread of its own, so that nothing waits for the disk.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

/// What was used least recently is forgotten above this.
const MOST: usize = 10_000;
const FIRST_LINE: &str =
    "# What was chosen in input methods: reading, text and how often, oldest first";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub text: String,
    pub count: u32,
    /// Larger if it was used later
    pub used: u64,
}

#[derive(Default)]
pub struct Entries {
    readings: BTreeMap<String, Vec<Entry>>,
    clock: u64,
    size: usize,
}

impl Entries {
    fn read(text: &str) -> Entries {
        let mut entries = Entries::default();
        for line in text.lines().filter(|line| !line.starts_with('#')) {
            let mut fields = line.split('\t');
            let (Some(reading), Some(text), Some(count)) = (
                fields.next(),
                fields.next(),
                fields.next().and_then(|count| count.parse().ok()),
            ) else {
                continue;
            };
            entries.add(reading, text, count);
        }
        entries
    }

    fn write(&self) -> String {
        let mut all: Vec<_> = self.iter().collect();
        all.sort_by_key(|(_, entry)| entry.used);
        let mut out = format!("{FIRST_LINE}\n");
        for (reading, entry) in all {
            out += &format!("{reading}\t{}\t{}\n", entry.text, entry.count);
        }
        out
    }

    fn add(&mut self, reading: &str, text: &str, count: u32) -> bool {
        if [reading, text]
            .iter()
            .any(|part| part.is_empty() || part.starts_with('#') || part.contains(char::is_control))
        {
            return false;
        }
        self.clock += 1;
        let list = self.readings.entry(reading.to_owned()).or_default();
        match list.iter_mut().find(|entry| entry.text == text) {
            Some(entry) => {
                entry.count = entry.count.saturating_add(count);
                entry.used = self.clock;
            }
            None => {
                list.push(Entry {
                    text: text.to_owned(),
                    count,
                    used: self.clock,
                });
                self.size += 1;
            }
        }
        if self.size > MOST {
            self.drop_old();
        }
        true
    }

    /// A tenth more than has to be, so that it isn't done each time.
    fn drop_old(&mut self) {
        let mut times: Vec<u64> = self.iter().map(|(_, entry)| entry.used).collect();
        times.sort_unstable();
        let Some(&limit) = times.get(self.size.saturating_sub(MOST * 9 / 10)) else {
            return;
        };
        self.readings.retain(|_, list| {
            list.retain(|entry| entry.used >= limit);
            !list.is_empty()
        });
        self.size = self.readings.values().map(Vec::len).sum();
    }

    fn remove(&mut self, reading: &str, text: &str) -> bool {
        let Some(list) = self.readings.get_mut(reading) else {
            return false;
        };
        let before = list.len();
        list.retain(|entry| entry.text != text);
        let removed = before - list.len();
        if list.is_empty() {
            self.readings.remove(reading);
        }
        self.size -= removed;
        removed > 0
    }

    pub fn is_empty(&self) -> bool {
        self.size == 0
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &Entry)> {
        self.readings
            .iter()
            .flat_map(|(reading, list)| list.iter().map(move |entry| (reading.as_str(), entry)))
    }

    pub fn get(&self, reading: &str) -> &[Entry] {
        self.readings.get(reading).map_or(&[], Vec::as_slice)
    }

    pub fn starting_with<'a>(
        &'a self,
        prefix: &'a str,
    ) -> impl Iterator<Item = (&'a str, &'a Entry)> {
        self.readings
            .range(prefix.to_owned()..)
            .take_while(move |(reading, _)| reading.starts_with(prefix))
            .flat_map(|(reading, list)| list.iter().map(move |entry| (reading.as_str(), entry)))
    }
}

#[derive(Default)]
pub struct History {
    entries: Arc<Mutex<Entries>>,
    writer: Option<(Sender<()>, JoinHandle<()>)>,
}

impl History {
    /// What is in the file already is read. If there is none, or it can't be read, it starts empty.
    pub fn open(path: PathBuf) -> History {
        let text = std::fs::read(&path).unwrap_or_default();
        let entries = Arc::new(Mutex::new(Entries::read(&String::from_utf8_lossy(&text))));
        let (sender, changes) = channel();
        let shared = entries.clone();
        let writer = std::thread::Builder::new()
            .name("history".into())
            .spawn(move || {
                while changes.recv().is_ok() {
                    while changes.try_recv().is_ok() {}
                    let text = lock(&shared).write();
                    // It is only a convenience, and the next change tries it again.
                    let _ = write_atomically(&path, &text);
                }
            })
            .ok()
            .map(|thread| (sender, thread));
        History { entries, writer }
    }

    pub fn entries(&self) -> MutexGuard<'_, Entries> {
        lock(&self.entries)
    }

    pub fn learn(&self, reading: &str, text: &str) {
        if self.entries().add(reading, text, 1) {
            self.changed();
        }
    }

    pub fn forget(&self, reading: &str, text: &str) {
        if self.entries().remove(reading, text) {
            self.changed();
        }
    }

    fn changed(&self) {
        if let Some((sender, _)) = &self.writer {
            let _ = sender.send(());
        }
    }
}

impl Drop for History {
    /// Waits until the last change is in the file.
    fn drop(&mut self) {
        if let Some((sender, thread)) = self.writer.take() {
            drop(sender);
            let _ = thread.join();
        }
    }
}

fn lock(entries: &Mutex<Entries>) -> MutexGuard<'_, Entries> {
    entries.lock().unwrap_or_else(PoisonError::into_inner)
}

fn write_atomically(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let new = path.with_extension(format!("{}.new", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    // It tells what somebody writes about.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = options.open(&new).and_then(|mut file| {
        file.write_all(text.as_bytes())?;
        file.sync_all()
    });
    written
        .and_then(|()| std::fs::rename(&new, path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&new);
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_kept_in_a_file() {
        let folder = std::env::temp_dir().join(format!("byo-history-{}", std::process::id()));
        let path = folder.join("some").join("japanese.txt");
        let history = History::open(path.clone());
        history.learn("きしゃ", "貴社");
        history.learn("きしゃ", "汽車");
        history.learn("きしゃ", "貴社");
        history.learn("き\tしゃ", "x");
        drop(history);
        let history = History::open(path);
        let list = history.entries().get("きしゃ").to_vec();
        assert_eq!(list.len(), 2);
        let best = list.iter().max_by_key(|entry| entry.used).unwrap();
        assert_eq!((best.text.as_str(), best.count), ("貴社", 2));
        history.forget("きしゃ", "貴社");
        assert_eq!(history.entries().get("きしゃ").len(), 1);
        assert_eq!(history.entries().starting_with("きし").count(), 1);
        assert_eq!(history.entries().starting_with("く").count(), 0);
        drop(history);
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn damaged_lines_are_skipped() {
        let entries = Entries::read("# x\nあ\t亜\t2\nい\nう\t宇\tx\n\t\t\n");
        assert_eq!(entries.iter().count(), 1);
    }

    #[test]
    fn old_ones_are_dropped() {
        let mut entries = Entries::default();
        for index in 0..=MOST {
            entries.add(&format!("r{index}"), "x", 1);
        }
        assert_eq!(entries.size, entries.iter().count());
        assert!(entries.size <= MOST);
        assert!(entries.get("r0").is_empty());
        assert_eq!(entries.get(&format!("r{MOST}")).len(), 1);
    }
}

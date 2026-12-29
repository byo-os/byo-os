//! What touches files. It is on a thread of its own, one thing after the other, so that the rest never waits for a
//! disk. Only `lp` and files of other programs, which can take any time, have more threads.

use std::collections::{HashMap, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use byo::memory::{self, Stash, path_of};
use byo_kit::{files, folders};
use serde::de::DeserializeOwned;

use crate::cx::{Done, Work};
use crate::lp;
use crate::printers::{LARGEST, PART};
use crate::service::{Input, Saved};
use crate::themes::Shelf;

/// Whoever pastes has opened it long before.
const STASHES: usize = 16;

const LARGEST_STATE: u64 = 64 * 1024 * 1024;

const BACKUPS_KEPT: Duration = Duration::from_secs(30 * 86_400);
const LARGEST_SETTINGS: u64 = 4 * 1024 * 1024;
const MOST_SETTINGS: usize = 1000;

pub struct Disk {
    /// What only we need
    state: PathBuf,
    /// The settings of the person
    settings: PathBuf,
    shelf: Shelf,
    /// Shared memory that others may still open
    stashes: VecDeque<File>,
    documents: HashMap<u64, File>,
}

fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    let mut text = String::new();
    let read = File::open(path).and_then(|f| f.take(LARGEST_STATE).read_to_string(&mut text));
    match read {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return T::default(),
        Err(e) => {
            tracing::warn!("can't read {}: {e}", path.display());
            return T::default();
        }
        Ok(_) => {}
    }
    serde_json::from_str(&text).unwrap_or_else(|e| {
        tracing::warn!("{} is damaged, so it begins anew: {e}", path.display());
        T::default()
    })
}

impl Disk {
    pub fn ours() -> Self {
        let state = folders::state().join("byo-os/together");
        let settings = folders::config().join("byo-os/settings");
        Self::new(state, settings, Shelf::ours())
    }

    pub fn new(state: PathBuf, settings: PathBuf, shelf: Shelf) -> Self {
        Self {
            state,
            settings,
            shelf,
            stashes: VecDeque::new(),
            documents: HashMap::new(),
        }
    }

    pub fn load(&self) -> io::Result<Saved> {
        folders::make_private(&self.state)?;
        // Whoever has sent these begins anew.
        let _ = fs::remove_dir_all(self.state.join("print"));
        let mut secret = [0; 32];
        getrandom::fill(&mut secret).map_err(|e| io::Error::other(e.to_string()))?;
        let path = |name: &String| self.shelf.folder().join(name).to_str().map(str::to_owned);
        let names = self.shelf.names().into_iter();
        Ok(Saved {
            notifications: load(&self.state.join("notifications.json")),
            giving: load(&self.state.join("giving.json")),
            settings: load(&self.state.join("settings.json")),
            printed: load(&self.state.join("printed.json")),
            files: names.filter_map(|n| path(&n).map(|p| (n, p))).collect(),
            secret,
        })
    }

    pub fn run(mut self, work: &Receiver<Work>, inputs: &SyncSender<Input>) {
        while let Ok(work) = work.recv() {
            if let Some(done) = self.work(work, inputs)
                && inputs.send(Input::Done(done)).is_err()
            {
                return;
            }
        }
    }

    fn work(&mut self, work: Work, inputs: &SyncSender<Input>) -> Option<Done> {
        Some(match work {
            Work::Read(token, path, limit) => {
                let inputs = inputs.clone();
                std::thread::spawn(move || {
                    let data = memory::read(&path, limit).map_err(|_| "failed");
                    let _ = inputs.send(Input::Done(Done::Read(token, data)));
                });
                return None;
            }
            Work::Stash(number, data) => {
                let path = self.stash(&data);
                if let Err(e) = &path {
                    tracing::warn!("there is no shared memory: {e}");
                }
                Done::Stash(number, path.ok())
            }
            Work::Save(name, text) => {
                if let Err(e) = files::store(&self.state.join(name), text) {
                    tracing::error!("{name} can't be kept: {e}");
                }
                return None;
            }
            Work::Hash(path) => {
                let name = self.shelf.hash(&path);
                Done::Hash(path, name)
            }
            Work::ReadFile { seq, name, at } => Done::ReadFile(seq, self.shelf.read(&name, at)),
            Work::KeepPart(part) => {
                let kept = self.shelf.keep(&part);
                let kept = kept.map_err(|e| tracing::warn!("can't keep a picture: {e}"));
                Done::KeepPart(part.name, kept)
            }
            Work::Themes => Done::Themes(self.shelf.themes()),
            Work::Install(id, bundle) => {
                let result = self.shelf.install(&id, &bundle);
                if let Err(e) = &result {
                    tracing::warn!("can't write the theme {id}: {e}");
                }
                Done::Install(id, result.is_ok())
            }
            Work::Tidy(kept) => {
                self.shelf.tidy(&kept);
                return None;
            }
            Work::BackUp => {
                let result = self.back_up(SystemTime::now());
                if let Err(e) = &result {
                    tracing::error!("can't keep a copy of the settings: {e}");
                }
                Done::BackUp(result.is_ok())
            }
            Work::OpenPdf(number, path) => Done::OpenPdf(number, self.open(number, &path)),
            Work::ReadPdf(number, at) => Done::ReadPdf(number, at, self.read(number, at)),
            Work::ClosePdf(number) => {
                self.documents.remove(&number);
                return None;
            }
            Work::KeepPdf { job, at, data } => {
                let have = self.keep(&job, at, &data);
                let have = have.map_err(|e| tracing::warn!("can't keep a print job: {e}"));
                Done::KeepPdf(job, have.ok())
            }
            Work::DropPdf(job) => {
                let _ = fs::remove_file(self.document(&job));
                return None;
            }
            Work::PrintPdf(job) => {
                let (inputs, file) = (inputs.clone(), self.document(&job.id));
                std::thread::spawn(move || {
                    let result = lp::print(&job, &file);
                    let _ = inputs.send(Input::Done(Done::PrintPdf(job.id, result)));
                });
                return None;
            }
            // These are for others.
            Work::Open(..) | Work::Close(..) | Work::MaySleep => return None,
        })
    }

    fn stash(&mut self, data: &[u8]) -> io::Result<String> {
        let mut stash = Stash::new()?;
        stash.write_all(data)?;
        let file = stash.into_file()?;
        let path = path_of(&file);
        self.stashes.push_back(file);
        if self.stashes.len() > STASHES {
            self.stashes.pop_front();
        }
        Ok(path)
    }

    // -- Documents --------------------------------------------------------------------

    fn open(&mut self, number: u64, path: &str) -> Result<u64, &'static str> {
        let mut file = memory::open(path).map_err(|_| "file")?;
        let size = file.metadata().map_err(|_| "file")?.len();
        if size > LARGEST {
            return Err("large");
        }
        let mut start = [0; 5];
        if file.read_exact(&mut start).is_err() || &start != b"%PDF-" {
            return Err("format");
        }
        self.documents.insert(number, file);
        Ok(size)
    }

    fn read(&mut self, number: u64, at: u64) -> Option<Vec<u8>> {
        let file = self.documents.get_mut(&number)?;
        file.seek(SeekFrom::Start(at)).ok()?;
        let mut data = Vec::new();
        file.take(PART).read_to_end(&mut data).ok()?;
        Some(data)
    }

    /// The ID was checked before, and has only letters and digits.
    fn document(&self, job: &str) -> PathBuf {
        self.state.join("print").join(format!("{job}.pdf"))
    }

    fn keep(&self, job: &str, at: u64, data: &[u8]) -> io::Result<u64> {
        let path = self.document(job);
        folders::make_private(&self.state.join("print"))?;
        let mut options = OpenOptions::new();
        options
            .create(true)
            .truncate(at == 0)
            .write(true)
            .mode(0o600);
        let mut file = options.open(path)?;
        if file.metadata()?.len() != at {
            return Err(io::Error::other("a part is missing"));
        }
        file.seek(SeekFrom::End(0))?;
        file.write_all(data)?;
        Ok(at + data.len() as u64)
    }

    // -- Backups ------------------------------------------------------------------------

    /// Copy the files with settings before those of another device replace them.
    fn back_up(&self, now: SystemTime) -> io::Result<()> {
        let folder = self.state.join("backups");
        folders::make_private(&folder)?;
        for old in fs::read_dir(&folder)?.flatten() {
            let made = old.metadata().and_then(|m| m.modified());
            let age = made.ok().and_then(|m| now.duration_since(m).ok());
            if age.is_some_and(|age| age > BACKUPS_KEPT) {
                let _ = fs::remove_dir_all(old.path());
            }
        }
        let seconds = now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let to = folder.join(seconds.to_string());
        folders::make_private(&to)?;
        let all = match fs::read_dir(&self.settings) {
            // Nobody has changed a setting here.
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            all => all?,
        };
        for (count, entry) in all.enumerate() {
            let entry = entry?;
            // People may have links to their files elsewhere, so these count as well.
            let about = fs::metadata(entry.path());
            if !about.is_ok_and(|a| a.is_file()) {
                continue;
            }
            if count >= MOST_SETTINGS {
                return Err(io::Error::other("there are too many files"));
            }
            let data = memory::read(&entry.path().to_string_lossy(), LARGEST_SETTINGS)?;
            files::store(&to.join(entry.file_name()), data)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk(name: &str) -> (Disk, PathBuf) {
        let folder = format!("byo-together-disk-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join("settings")).unwrap();
        let shelf = Shelf::new(folder.join("files"), folder.join("themes"));
        let disk = Disk::new(folder.join("state"), folder.join("settings"), shelf);
        (disk, folder)
    }

    #[test]
    fn documents_come_in_parts() {
        let (mut disk, folder) = disk("documents");
        let path = folder.join("a.pdf");
        let mut data = b"%PDF-1.7\n".to_vec();
        data.resize(PART as usize + 100, 7);
        fs::write(&path, &data).unwrap();
        assert_eq!(disk.open(1, path.to_str().unwrap()), Ok(data.len() as u64));
        // Whoever has made it may remove it now.
        fs::remove_file(&path).unwrap();
        let first = disk.read(1, 0).unwrap();
        let rest = disk.read(1, PART).unwrap();
        assert_eq!(disk.keep("ab", 0, &first).unwrap(), PART);
        assert!(disk.keep("ab", 5, &rest).is_err());
        disk.keep("ab", PART, &rest).unwrap();
        assert_eq!(fs::read(disk.document("ab")).unwrap(), data);

        fs::write(&path, "#!/bin/sh").unwrap();
        assert_eq!(disk.open(2, path.to_str().unwrap()), Err("format"));
        assert_eq!(disk.open(2, folder.to_str().unwrap()), Err("file"));
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn settings_are_kept_for_a_while() {
        let (disk, folder) = disk("backup");
        fs::write(folder.join("settings/dock.toml"), "size = 1").unwrap();
        let now = SystemTime::now();
        disk.back_up(now).unwrap();
        let backups = || -> Vec<PathBuf> {
            let all = fs::read_dir(folder.join("state/backups")).unwrap();
            all.map(|e| e.unwrap().path()).collect()
        };
        let first = backups();
        assert_eq!(fs::read(first[0].join("dock.toml")).unwrap(), b"size = 1");
        disk.back_up(now + BACKUPS_KEPT + Duration::from_secs(60))
            .unwrap();
        assert!(!first[0].exists() && backups().len() == 1);
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn damaged_files_begin_anew() {
        let (disk, folder) = disk("load");
        fs::create_dir_all(folder.join("state")).unwrap();
        fs::write(folder.join("state/settings.json"), "{").unwrap();
        let saved = disk.load().unwrap();
        assert_eq!(saved.settings, crate::settings::Stored::default());
        assert!(saved.secret != [0; 32]);
        let _ = fs::remove_dir_all(folder);
    }
}

//! What happens if this device was signed out from another one, as it was lost: the copies of synchronized folders here are
//! deleted. Only those that we have made ourselves are, and only if nothing about them is unclear.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{fs, io};

use crate::places;

/// The copies that were made here. The list of folders can't say that, as people can write anything into it.
#[derive(Default)]
pub struct Copies {
    path: PathBuf,
    all: BTreeMap<String, PathBuf>,
}

impl Copies {
    pub fn open(path: PathBuf) -> Self {
        let text = fs::read(&path).unwrap_or_default();
        let all = serde_json::from_slice(&text).unwrap_or_default();
        Self { path, all }
    }

    pub fn all(&self) -> Vec<(String, PathBuf)> {
        self.all
            .iter()
            .map(|(id, path)| (id.clone(), path.clone()))
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    fn save(&self) {
        let text = serde_json::to_vec(&self.all).map_err(io::Error::from);
        if let Err(e) = text.and_then(|t| byo_kit::files::store(&self.path, t)) {
            tracing::warn!("can't write {}: {e}", self.path.display());
        }
    }

    pub fn add(&mut self, id: &str, path: &Path) {
        self.all.insert(id.to_owned(), path.to_owned());
        self.save();
    }

    pub fn retain(&mut self, is_kept: impl Fn(&str) -> bool) {
        let before = self.all.len();
        self.all.retain(|id, _| is_kept(id));
        if self.all.len() != before {
            self.save();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Gone,
    /// The disk isn't there, or something couldn't be deleted.
    Later,
    /// It isn't what it was, so it stays.
    Refused,
}

/// Delete a copy. `mine` are the folders whose originals are here. Nothing may be running that would tell others about it.
pub fn delete(path: &Path, home: &Path, mine: &[PathBuf]) -> Outcome {
    if fs::symlink_metadata(path).is_err() {
        return match path.parent().is_some_and(Path::is_dir) {
            true => Outcome::Gone,
            false => Outcome::Later,
        };
    }
    // If a link leads there now, or to something of the system, it would be another folder than the one that was made.
    let is_same = places::check(path, home).is_ok_and(|p| p == path);
    if !is_same
        || mine
            .iter()
            .any(|m| m.starts_with(path) || path.starts_with(m))
    {
        tracing::warn!("{} stays, as it isn't only a copy", path.display());
        return Outcome::Refused;
    }
    match fs::remove_dir_all(path) {
        Ok(()) => Outcome::Gone,
        Err(e) => {
            tracing::warn!("can't delete {}: {e}", path.display());
            Outcome::Later
        }
    }
}

/// Delete what we know ourselves: encrypted copies of others, passwords, and what the Syncthings have.
pub fn forget(state: &Path) {
    for name in ["hosted", "keys", "sync"] {
        match fs::remove_dir_all(state.join(name)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                tracing::warn!("can't delete {name}: {e}")
            }
            _ => {}
        }
    }
    let _ = fs::remove_file(state.join("known.json"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Folder;

    #[test]
    fn only_copies() {
        let folder = Folder::new("leave");
        let home = folder.at("home/x").parent().unwrap().to_owned();
        for name in ["Synced/Trip/in", "Photos/Old", "Other"] {
            fs::create_dir_all(home.join(name)).unwrap();
            fs::write(home.join(name).join("a"), "a").unwrap();
        }
        std::os::unix::fs::symlink(home.join("Other"), home.join("link")).unwrap();
        std::os::unix::fs::symlink(home.join("Other"), home.join("Synced/Trip/link")).unwrap();
        let mine = [home.join("Photos/Old")];
        let go = |path: &str| delete(&home.join(path), &home, &mine);
        assert_eq!(go("Synced/Trip"), Outcome::Gone);
        assert!(!home.join("Synced/Trip").exists() && home.join("Other/a").exists());
        assert_eq!(go("Synced/Trip"), Outcome::Gone);
        assert_eq!(go("disk/Trip"), Outcome::Later);
        for wrong in ["", "link", "Photos", "Photos/Old", "Synced/../Other"] {
            assert_eq!(go(wrong), Outcome::Refused, "{wrong}");
        }
        assert!(home.join("Photos/Old/a").exists() && home.join("Other/a").exists());
    }

    #[test]
    fn what_is_remembered() {
        let folder = Folder::new("copies");
        let path = folder.at("copies.json");
        let mut copies = Copies::open(path.clone());
        copies.add("k1", Path::new("/a"));
        copies.add("k2", Path::new("/b"));
        copies.retain(|id| id != "k1");
        assert_eq!(
            Copies::open(path).all(),
            [("k2".to_owned(), PathBuf::from("/b"))]
        );
        for name in [
            "hosted/k1/x",
            "keys/x",
            "sync/own/config.xml",
            "known.json",
            "told",
        ] {
            fs::write(folder.at(name), "").unwrap();
        }
        forget(&folder.0);
        let left: Vec<_> = fs::read_dir(&folder.0)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(left.len(), 2, "{left:?}");
    }
}

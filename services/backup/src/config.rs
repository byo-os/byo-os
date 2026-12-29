//! What people have decided: where backups go, and for whom others are stored here. It is in `~/.config/byo-os/backup.toml`. What
//! has happened since is in a file of its own.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::{Deserialize, Serialize};

use crate::plan::{DAY, HOUR, Past};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A disk that is found again by its ID, wherever it is mounted
    Disk,
    #[default]
    Folder,
    /// Another device, one's own or that of someone else
    Device,
}

/// Somewhere that backups go
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// The folder with the repository. For a disk, it is the one in it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub path: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub disk: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub device: String,
    /// Who the device belongs to, if it is someone else's
    #[serde(skip_serializing_if = "String::is_empty")]
    pub person: String,
    /// The ID that restic has given to the repository. Without one, it wasn't made yet.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub repository: String,
    /// It has the backups of another device, which can only be read. That is the device whose store it is.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub of: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
}

impl Place {
    /// How many seconds there should be between two backups
    pub fn every(&self) -> u64 {
        match self.person.is_empty() {
            true => HOUR,
            false => DAY,
        }
    }

    /// The name of its password, see [`crate::password::Passwords`]
    pub fn password(&self) -> &str {
        match self.read_only {
            true => &self.id,
            false => "",
        }
    }
}

/// Space for the backups of others
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Offer {
    pub id: String,
    /// The ID of a person, or `own` for one's own devices
    pub to: String,
    pub name: String,
    pub bytes: u64,
    /// The folder that people have chosen, such as one on another disk. Without one, it is with our other data.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub folder: String,
    /// Its folder was there once. If it isn't any more, the disk isn't connected.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_made: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    #[serde(rename = "place", skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<Place>,
    #[serde(rename = "offer", skip_serializing_if = "Vec::is_empty")]
    pub offers: Vec<Offer>,
}

/// What is remembered about a place
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    pub past: Past,
    /// The snapshots that there should be, with their times. If one is missing, whoever stores them has lost it, or hides it.
    pub snapshots: BTreeMap<String, i64>,
    /// How many bytes the files of the last one have
    pub size: u64,
    /// How many snapshots have disappeared without our doing
    pub lost: u64,
    /// The last check has failed. It stays like that until another one is fine.
    pub is_damaged: bool,
    /// Files that couldn't be read
    pub unread: u64,
    /// What went wrong last, for people
    pub trouble: String,
    /// Of backups that are only read here: the device in its snapshots, and its home folder
    pub host: String,
    pub home: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// What this device is called in snapshots. It says nothing to others.
    pub device: String,
    /// Someone was told about the recovery kit, or has saved one. That is only offered once.
    pub is_kit_offered: bool,
    pub paused_until: Option<u64>,
    /// What devices that store something here are called
    pub names: BTreeMap<String, String>,
    /// Their sealed passwords, which nobody here can open
    pub sealed: BTreeMap<String, String>,
    pub places: BTreeMap<String, Memory>,
}

/// An ID can be in file names, places of files and names of objects.
pub fn is_id(text: &str) -> bool {
    let is_fine = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    text.len() <= 40
        && text.starts_with(|c: char| c.is_ascii_lowercase())
        && text.bytes().all(is_fine)
}

/// One from a name that nothing in the list has yet
pub fn free_id<'a>(name: &str, all: impl Iterator<Item = &'a str> + Clone) -> String {
    let letter = |c: char| match c.is_ascii_alphanumeric() {
        true => c.to_ascii_lowercase(),
        false => '-',
    };
    let id: String = name.chars().map(letter).take(24).collect();
    let id = match id.trim_matches('-') {
        "" => "backup".to_owned(),
        id if id.starts_with(|c: char| c.is_ascii_digit()) => format!("b{id}"),
        id => id.to_owned(),
    };
    let others = (2..).map(|n| format!("{id}-{n}"));
    let mut ids = std::iter::once(id.clone()).chain(others);
    let free = ids.find(|id| all.clone().all(|a| a != id));
    free.unwrap_or(id)
}

pub struct Files {
    config: PathBuf,
    state: PathBuf,
}

/// Read a file, or put it aside if it makes no sense, so that the next change doesn't replace what is in it.
fn read<T: Default>(path: &Path, parse: impl Fn(&str) -> Result<T, String>) -> T {
    let Ok(text) = fs::read_to_string(path) else {
        return T::default();
    };
    parse(&text).unwrap_or_else(|e| {
        let mut old = path.as_os_str().to_owned();
        old.push(".broken");
        tracing::error!(
            "can't read {}, so it is {} now: {e}",
            path.display(),
            old.display()
        );
        let _ = fs::rename(path, old);
        T::default()
    })
}

impl Files {
    pub fn new(config: &Path, state: &Path) -> Self {
        Self {
            config: config.join("backup.toml"),
            state: state.join("backup.json"),
        }
    }

    pub fn load(&self) -> (Config, State) {
        let mut config: Config = read(&self.config, |t| {
            toml::from_str(t).map_err(|e| e.to_string())
        });
        // Someone can have changed it by hand.
        config.places.retain(|p| is_id(&p.id));
        config.offers.retain(|o| is_id(&o.id));
        let state = read(&self.state, |t| {
            serde_json::from_str(t).map_err(|e| e.to_string())
        });
        (config, state)
    }

    pub fn save_config(&self, config: &Config) -> io::Result<()> {
        let text = toml::to_string(config).map_err(io::Error::other)?;
        byo_kit::files::store(&self.config, text)
    }

    pub fn save_state(&self, state: &State) -> io::Result<()> {
        let text = serde_json::to_vec(state).map_err(io::Error::other)?;
        byo_kit::files::store(&self.state, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    #[test]
    fn there_and_back() {
        let folder = Folder::new("config");
        let files = Files::new(folder.path(), folder.path());
        assert_eq!(files.load(), Default::default());
        let config = Config {
            places: vec![Place {
                id: "disk".into(),
                kind: Kind::Disk,
                disk: "1234-ABCD".into(),
                ..Place::default()
            }],
            offers: vec![Offer {
                id: "ben".into(),
                bytes: 100,
                ..Offer::default()
            }],
        };
        let mut state = State::default();
        state.places.insert("disk".into(), Memory::default());
        files.save_config(&config).unwrap();
        files.save_state(&state).unwrap();
        assert_eq!(files.load(), (config, state));
        fs::write(folder.path().join("backup.toml"), "[[place").unwrap();
        assert_eq!(files.load().0, Config::default());
        assert!(folder.path().join("backup.toml.broken").exists());
    }

    #[test]
    fn ids() {
        let free = |name: &str, all: &[&str]| free_id(name, all.iter().copied());
        assert_eq!(free("Ana’s Disk", &[]), "ana-s-disk");
        assert_eq!(free("Disk", &["disk", "disk-2"]), "disk-3");
        assert_eq!(free("東京", &[]), "backup");
        assert_eq!(free("2 TB", &[]), "b2-tb");
        assert!(is_id("ana-s-disk") && !is_id("../a") && !is_id("") && !is_id("A"));
    }
}

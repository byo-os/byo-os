//! The file with what we ship. `byo-licenses-collect` writes it, see `LICENSES.md`.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Files with another number can't be read.
pub const VERSION: u32 = 1;

/// Where it is, in a folder for data
const FILE: &str = "byo-os/licenses.json";

/// The largest one that is read
const MOST: u64 = 64 << 20;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Shipped {
    pub version: u32,
    #[serde(default)]
    pub project: Project,
    /// What each of our programs has in it
    pub programs: Vec<Program>,
    pub items: Vec<Item>,
    /// Each only once
    pub texts: Vec<String>,
}

/// What is true for all that is ours. It is empty as long as nobody has decided it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Project {
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub copyright: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Program {
    /// The package, such as `byo-viewer`
    pub name: String,
    /// For people
    pub label: String,
    /// Empty if it has no window
    #[serde(default)]
    pub app_id: String,
    pub version: String,
    /// Places in `items`
    pub items: Vec<usize>,
}

/// Where in the list something is
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Group {
    /// Code that is in our programs
    #[default]
    Code,
    /// Fonts and pictures
    Art,
    Data,
    /// What isn't in the installation, but works with it, or can be downloaded
    Extra,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version: String,
    /// An SPDX expression, or empty if nobody knows
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub license: String,
    #[serde(default)]
    pub group: Group,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub authors: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub homepage: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
    /// Something else that one should know
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// What each is called, and its place in `texts`
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub texts: Vec<(String, usize)>,
    /// Files below the user's folder for data. The item is only there if the first one is, as someone has to download it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub downloads: Vec<String>,
}

impl Shipped {
    /// Fails if it refers to something that isn't there.
    pub fn parse(data: &[u8]) -> io::Result<Self> {
        let wrong = |text: &str| io::Error::new(io::ErrorKind::InvalidData, text);
        let all: Self = serde_json::from_slice(data)?;
        if all.version != VERSION {
            return Err(wrong("it is of another version"));
        }
        let mut items = all.programs.iter().flat_map(|p| &p.items);
        let mut texts = all.items.iter().flat_map(|i| &i.texts);
        let is_whole =
            items.all(|i| *i < all.items.len()) && texts.all(|(_, at)| *at < all.texts.len());
        if !is_whole {
            return Err(wrong("something is missing in it"));
        }
        Ok(all)
    }

    pub fn read(path: &Path) -> io::Result<Self> {
        if std::fs::metadata(path)?.len() > MOST {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "it is too large",
            ));
        }
        Self::parse(&std::fs::read(path)?)
    }

    /// Replace a file at once, so that there never is only a part of it.
    pub fn write(&self, path: &Path) -> io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let new = path.with_extension(format!("new-{}", std::process::id()));
        let result = std::fs::write(&new, serde_json::to_vec(self)?)
            .and_then(|()| std::fs::rename(&new, path));
        if result.is_err() {
            let _ = std::fs::remove_file(&new);
        }
        result
    }

    /// The program of a package or app
    pub fn program(&self, name: &str) -> Option<usize> {
        let is_it = |p: &Program| p.name == name || (!name.is_empty() && p.app_id == name);
        self.programs.iter().position(is_it)
    }
}

/// Next to the folder of our programs: `/usr/share` for `/usr/bin`, and `target/share` for `target/debug`.
pub fn own_file() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?.canonicalize().ok()?;
    let folder = program.parent()?.parent()?;
    Some(folder.join("share").join(FILE))
}

/// The one that belongs to this program comes first, then those in folders for data.
pub fn find() -> Option<PathBuf> {
    let folders = byo_kit::types::data_folders();
    let others = folders.iter().rev().map(|f| f.join(FILE));
    own_file().into_iter().chain(others).find(|f| f.is_file())
}

/// The folder with all of our code, if this program was built there and it still is
pub fn checkout() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?.canonicalize().ok()?;
    let mut folders = program.ancestors().map(Path::to_owned);
    folders.find(|f| f.join(crate::collect::BY_HAND).is_file() && f.join("Cargo.lock").is_file())
}

/// Where downloads of the user are
pub fn user_folder() -> PathBuf {
    let own = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let own = own.filter(|f| f.is_absolute());
    own.unwrap_or_else(|| byo_kit::folders::home().join(".local/share"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_can_be_read() {
        let all = Shipped {
            version: VERSION,
            programs: vec![Program {
                name: "byo-viewer".into(),
                app_id: "org.byo.Viewer".into(),
                items: vec![0],
                ..Program::default()
            }],
            items: vec![Item {
                name: "a".into(),
                group: Group::Art,
                texts: vec![("MIT".into(), 0)],
                ..Item::default()
            }],
            texts: vec!["Text \"1\"\n".into()],
            ..Shipped::default()
        };
        let folder = std::env::temp_dir().join(format!("byo-licenses-data-{}", std::process::id()));
        let path = folder.join("x/licenses.json");
        all.write(&path).unwrap();
        assert_eq!(Shipped::read(&path).unwrap(), all);
        std::fs::remove_dir_all(folder).unwrap();
        assert_eq!(all.program("org.byo.Viewer"), Some(0));
        assert_eq!(all.program("byo-viewer"), Some(0));
        assert_eq!(all.program(""), None);

        let mut wrong = all.clone();
        wrong.items[0].texts[0].1 = 1;
        assert!(Shipped::parse(&serde_json::to_vec(&wrong).unwrap()).is_err());
        let other = Shipped { version: 99, ..all };
        assert!(Shipped::parse(&serde_json::to_vec(&other).unwrap()).is_err());
        assert!(Shipped::parse(b"{").is_err());
    }
}

//! What is kept: which widgets people have, what they have chosen for them, and what was last drawn in them.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use byo_kit::{files, folders};
use serde::{Deserialize, Serialize};

/// A widget that someone has put somewhere
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Placed {
    /// Such as `w3`
    pub id: String,
    /// Such as `clock.analog`
    pub kind: String,
    /// Such as `control-center`
    pub place: String,
    pub size: String,
    /// What was chosen in its settings, which only the provider understands
    #[serde(default)]
    pub config: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    /// In the order that they are in
    #[serde(default)]
    pub widget: Vec<Placed>,
    /// Places that had their first widgets already
    #[serde(default)]
    pub begun: BTreeSet<String>,
    /// Providers that may know whether someone sees their widgets
    #[serde(default)]
    pub watching: BTreeSet<String>,
}

/// What a provider has said, as text
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Said {
    /// When
    pub got: i64,
    pub reload: Option<i64>,
    pub entries: String,
}

/// Where it is. Nothing is kept without folders, such as in tests.
#[derive(Debug, Clone, Default)]
pub struct Store {
    data: Option<PathBuf>,
    cache: Option<PathBuf>,
}

fn read<T: for<'a> Deserialize<'a>>(path: &Path) -> Option<T> {
    let text = std::fs::read_to_string(path).ok()?;
    toml::from_str(&text)
        .inspect_err(|e| tracing::warn!("{} is broken: {e}", path.display()))
        .ok()
}

fn write(path: &Path, value: &impl Serialize) {
    let result = toml::to_string(value)
        .map_err(std::io::Error::other)
        .and_then(|text| files::store(path, text));
    if let Err(e) = result {
        tracing::warn!("can't write {}: {e}", path.display());
    }
}

/// A name for a file, as keys have signs in them
fn file_name(key: &str) -> String {
    format!("{}.toml", key.replace(':', "-"))
}

impl Store {
    pub fn new() -> Self {
        Self {
            // Files of providers are in the folder `widgets` there.
            data: Some(folders::data().join("byo-os")),
            cache: Some(folders::cache().join("byo-os/widgets")),
        }
    }

    pub fn kept(&self) -> Kept {
        let path = self.data.as_ref().map(|d| d.join("widgets.toml"));
        path.and_then(|p| read(&p)).unwrap_or_default()
    }

    pub fn keep(&self, kept: &Kept) {
        if let Some(data) = &self.data {
            write(&data.join("widgets.toml"), kept);
        }
    }

    pub fn said(&self, key: &str) -> Option<Said> {
        read(&self.cache.as_ref()?.join(file_name(key)))
    }

    pub fn remember(&self, key: &str, said: &Said) {
        if let Some(cache) = &self.cache {
            write(&cache.join(file_name(key)), said);
        }
    }

    pub fn forget(&self, key: &str) {
        if let Some(cache) = &self.cache {
            let _ = std::fs::remove_file(cache.join(file_name(key)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_there_again() {
        let folder = folders::temporary("widgets-test").unwrap();
        let store = Store {
            data: Some(folder.join("data")),
            cache: Some(folder.join("cache")),
        };
        assert_eq!(store.kept(), Kept::default());
        let kept = Kept {
            widget: vec![Placed {
                id: "w1".into(),
                kind: "clock.analog".into(),
                config: "a=1\nb=\"2\"".into(),
                ..Placed::default()
            }],
            begun: ["control-center".to_owned()].into(),
            watching: BTreeSet::new(),
        };
        store.keep(&kept);
        assert_eq!(store.kept(), kept);
        let said = Said {
            got: 5,
            reload: None,
            entries: "+entry a { +text t content=\"x \\\" '''\" }\n".into(),
        };
        store.remember("icon:a", &said);
        assert_eq!(store.said("icon:a"), Some(said));
        store.forget("icon:a");
        assert_eq!(store.said("icon:a"), None);
    }
}

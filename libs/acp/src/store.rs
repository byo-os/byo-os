//! What is kept on the disk: which agents someone has added, and which sessions there were. What was said in
//! them is only with the agents.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::agents::{self, Agent};

/// So many sessions are remembered.
const MOST: usize = 500;

/// A session that there was
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Known {
    /// Its number here, or 0 if it has none yet
    pub key: u64,
    pub agent: String,
    pub id: String,
    pub folder: PathBuf,
    pub title: String,
    /// In seconds since 1970
    pub time: i64,
    /// The agent was at it when this was saved.
    pub is_working: bool,
}

/// What was chosen for each agent, by the IDs of its options
pub type Chosen = BTreeMap<String, BTreeMap<String, Value>>;

pub struct Store {
    folder: PathBuf,
    /// What is there now, so that nothing is written for nothing
    sessions: String,
}

pub fn write_sessions(sessions: &[Known]) -> String {
    let mut sessions: Vec<_> = sessions.iter().collect();
    sessions.sort_by_key(|s| std::cmp::Reverse(s.time));
    let one = |s: &&Known| {
        json!({
            "key": s.key,
            "working": s.is_working,
            "agent": s.agent,
            "id": s.id,
            "folder": s.folder.to_string_lossy(),
            "title": s.title,
            "time": s.time,
        })
    };
    let all: Vec<Value> = sessions.iter().take(MOST).map(one).collect();
    format!("{:#}\n", json!({ "sessions": all }))
}

pub fn read_sessions(text: &str) -> Vec<Known> {
    let value: Value = serde_json::from_str(text).unwrap_or_default();
    let one = |v: &Value| {
        let text = |name: &str| Some(v[name].as_str()?.to_owned());
        Some(Known {
            key: v["key"].as_u64().unwrap_or(0),
            is_working: v["working"] == true,
            agent: text("agent")?,
            id: text("id")?,
            folder: text("folder")?.into(),
            title: text("title").unwrap_or_default(),
            time: v["time"].as_i64().unwrap_or(0),
        })
    };
    let all = value["sessions"].as_array().into_iter().flatten();
    all.filter_map(one).collect()
}

/// Only for the one whom it belongs to
fn save(path: &Path, text: &str) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let new = path.with_extension("new");
    let mut file = File::options()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&new)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    fs::rename(&new, path)
}

impl Store {
    pub fn folder() -> PathBuf {
        let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
        let data = data.filter(|d| d.is_absolute());
        let data = data.unwrap_or_else(|| byo_kit::folders::home().join(".local/share"));
        data.join("byo-os/agents")
    }

    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            sessions: String::new(),
        }
    }

    fn load(&self, name: &str) -> String {
        let path = self.folder.join(name);
        fs::read_to_string(&path).unwrap_or_else(|e| {
            if e.kind() != io::ErrorKind::NotFound {
                tracing::warn!("can't read {}: {e}", path.display());
            }
            String::new()
        })
    }

    pub fn agents(&self) -> Vec<Agent> {
        let mut all = agents::known();
        all.extend(agents::read(&self.load("agents.json")));
        all
    }

    pub fn save_agents(&self, all: &[Agent]) -> io::Result<()> {
        save(&self.folder.join("agents.json"), &agents::write(all))
    }

    pub fn sessions(&mut self) -> Vec<Known> {
        self.sessions = self.load("sessions.json");
        read_sessions(&self.sessions)
    }

    pub fn chosen(&self) -> Chosen {
        serde_json::from_str(&self.load("options.json")).unwrap_or_default()
    }

    pub fn save_chosen(&self, chosen: &Chosen) {
        let text = format!("{:#}\n", json!(chosen));
        if let Err(e) = save(&self.folder.join("options.json"), &text) {
            tracing::warn!("can't save the options of agents: {e}");
        }
    }

    pub fn save_sessions(&mut self, all: &[Known]) {
        let text = write_sessions(all);
        if text == self.sessions || (all.is_empty() && self.sessions.is_empty()) {
            return;
        }
        if let Err(e) = save(&self.folder.join("sessions.json"), &text) {
            tracing::warn!("can't save which sessions there are: {e}");
        }
        // If it didn't work, it wouldn't a moment later, either.
        self.sessions = text;
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::paths::testing::Folder;

    #[test]
    fn sessions() {
        let folder = Folder::new();
        let mut store = Store::new(folder.join("deep"));
        assert!(store.sessions().is_empty());
        let one = |id: &str, time| Known {
            agent: "codex".into(),
            id: id.into(),
            folder: "/a b".into(),
            title: "“x”\n".into(),
            time,
            key: 7,
            is_working: time == 2,
        };
        store.save_sessions(&[one("a", 1), one("b", 2)]);
        let found = Store::new(folder.join("deep")).sessions();
        assert_eq!(found, [one("b", 2), one("a", 1)]);
        let file = folder.join("deep/sessions.json").metadata().unwrap();
        assert_eq!(file.permissions().mode() & 0o777, 0o600);
        assert!(read_sessions("{").is_empty());
    }

    #[test]
    fn own_agents() {
        let folder = Folder::new();
        let store = Store::new(folder.to_path_buf());
        let count = store.agents().len();
        let mut all = store.agents();
        all.push(agents::from_form("own-a", "A", "a -b", "").unwrap());
        store.save_agents(&all).unwrap();
        assert_eq!(store.agents().len(), count + 1);
        assert_eq!(store.agents(), all);
    }
}

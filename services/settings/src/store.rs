//! The files that settings are in: one for each domain, with others below it that count if it
//! doesn't have a key.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use toml_edit::{Array, DocumentMut, Item, Value};

/// What counts if nobody, not even whoever made the system, has said anything else
const BUILT_IN: [(&str, &str, &str); 5] = [
    ("appearance", "color-scheme", "dark"),
    ("appearance", "accent", "multicolor"),
    ("appearance", "text-scale", "1"),
    ("appearance", "icon-theme", "Nudge"),
    ("keys", "style", "mac"),
];

/// Every domain has what is in this one, unless it has something else.
const GLOBAL: &str = "global";

/// A value as in props. Lists have one entry per line.
#[derive(Debug, Clone, PartialEq)]
pub struct Setting {
    pub kind: &'static str,
    pub value: String,
}

impl Setting {
    pub fn new(kind: &'static str, value: impl Into<String>) -> Self {
        let value = value.into();
        Self { kind, value }
    }

    fn read(item: &Item) -> Option<Self> {
        let value = item.as_value()?;
        Some(match value {
            Value::String(text) => Self::new("string", text.value().as_str()),
            Value::Integer(number) => Self::new("number", number.value().to_string()),
            Value::Float(number) => Self::new("number", number.value().to_string()),
            Value::Boolean(is_on) => Self::new("bool", is_on.value().to_string()),
            Value::Array(all) => {
                let texts = all.iter().map(|v| match v {
                    Value::String(text) => text.value().clone(),
                    other => other.to_string().trim().to_owned(),
                });
                Self::new("list", texts.collect::<Vec<_>>().join("\n"))
            }
            other => Self::new("string", other.to_string().trim()),
        })
    }

    fn write(&self) -> Option<Value> {
        let text = &self.value;
        Some(match self.kind {
            "bool" => text.parse::<bool>().ok()?.into(),
            "number" => match text.parse::<i64>() {
                Ok(number) => number.into(),
                Err(_) => text.parse::<f64>().ok().filter(|n| n.is_finite())?.into(),
            },
            "list" => {
                let lines = text.split('\n').filter(|l| !l.is_empty());
                Value::Array(lines.collect::<Array>())
            }
            _ => text.as_str().into(),
        })
    }

    /// What a text most likely is, if nobody says it
    pub fn guess(text: &str) -> &'static str {
        match text {
            "true" | "false" => "bool",
            _ if text.parse::<f64>().is_ok_and(f64::is_finite) => "number",
            _ if text.contains('\n') => "list",
            _ => "string",
        }
    }
}

/// `None` for those that aren't one of ours. They become names of files.
pub fn kind_of(name: &str) -> Option<&'static str> {
    let mut kinds = ["string", "number", "bool", "list"].into_iter();
    kinds.find(|k| *k == name)
}

fn is_name(name: &str) -> bool {
    let is_good = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    name.starts_with(|c: char| c.is_ascii_alphanumeric()) && name.chars().all(is_good)
}

pub struct Store {
    /// That of the person is the first, and the only one that is written to.
    folders: Vec<PathBuf>,
    /// By folder and domain
    documents: HashMap<(usize, String), DocumentMut>,
}

impl Store {
    pub fn new(folders: Vec<PathBuf>) -> Self {
        let mut store = Self {
            folders,
            documents: HashMap::new(),
        };
        store.read();
        store
    }

    /// Those of the person, of whoever runs the machine, and of the system
    pub fn usual_folders() -> Vec<PathBuf> {
        let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
        let home = || Some(PathBuf::from(std::env::var_os("HOME")?).join(".config"));
        let config = config.filter(|c| c.is_absolute()).or_else(home);
        let shared = byo_kit::types::data_folders().into_iter().rev();
        let all = config.into_iter().chain(["/etc".into()]).chain(shared);
        all.map(|f| f.join("byo-os/settings")).collect()
    }

    pub fn folders(&self) -> &[PathBuf] {
        &self.folders
    }

    fn file(&self, domain: &str) -> Option<PathBuf> {
        Some(self.folders.first()?.join(format!("{domain}.toml")))
    }

    /// Read all files again. Those that are broken stay as they were.
    pub fn read(&mut self) {
        let mut new = HashMap::new();
        for (i, folder) in self.folders.iter().enumerate() {
            let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
            for path in entries.map(|e| e.path()) {
                if path.extension().is_none_or(|e| e != "toml") {
                    continue;
                }
                let name = path.file_stem().and_then(|n| n.to_str());
                let Some(name) = name.filter(|n| is_name(n)) else {
                    continue;
                };
                let key = (i, name.to_owned());
                let text = std::fs::read_to_string(&path).map_err(|e| e.to_string());
                let document = text.and_then(|t| t.parse().map_err(|e| format!("{e}")));
                match document {
                    Ok(document) => drop(new.insert(key, document)),
                    Err(e) => {
                        tracing::warn!("{}: {e}", path.display());
                        let old = self.documents.remove(&key);
                        new.extend(old.map(|o| (key, o)));
                    }
                }
            }
        }
        self.documents = new;
    }

    fn get_only(&self, domain: &str, key: &str) -> Option<Setting> {
        let mut layers = 0..self.folders.len();
        layers.find_map(|i| {
            let document = self.documents.get(&(i, domain.to_owned()))?;
            Setting::read(document.get(key)?)
        })
    }

    pub fn get(&self, domain: &str, key: &str) -> Option<Setting> {
        let found = self.get_only(domain, key);
        let found = found.or_else(|| self.get_only(GLOBAL, key));
        found.or_else(|| {
            let mut all = BUILT_IN.iter();
            let (.., value) = all.find(|(d, k, _)| (*d, *k) == (domain, key))?;
            Some(Setting::new(Setting::guess(value), *value))
        })
    }

    /// All keys that a domain has itself or that are built in, in the order of the alphabet
    pub fn all(&self, domain: &str) -> Vec<(String, Setting)> {
        let written = self.documents.iter().filter(|((_, d), _)| d == domain);
        let written = written.flat_map(|(_, document)| document.iter().map(|(k, _)| k));
        let built_in = BUILT_IN.iter().filter(|(d, ..)| *d == domain);
        let mut keys: Vec<&str> = written.chain(built_in.map(|(_, k, _)| *k)).collect();
        keys.sort_unstable();
        keys.dedup();
        let of = |k: &str| Some((k.to_owned(), self.get(domain, k)?));
        keys.into_iter().filter_map(of).collect()
    }

    pub fn domains(&self) -> Vec<String> {
        let written = self.documents.keys().map(|(_, domain)| domain.clone());
        let built_in = BUILT_IN.iter().map(|(domain, ..)| (*domain).to_owned());
        let mut all: Vec<_> = written.chain(built_in).collect();
        all.sort();
        all.dedup();
        all
    }

    /// Change one, or go back to what it is without the person's own with `None`.
    pub fn set(&mut self, domain: &str, key: &str, new: Option<Setting>) -> Result<(), String> {
        if !is_name(domain) || !is_name(key) {
            return Err(format!("there can't be a “{key}” in “{domain}”"));
        }
        let file = self.file(domain).ok_or("there is no folder for settings")?;
        let id = (0, domain.to_owned());
        let mut document = self.documents.get(&id).cloned().unwrap_or_default();
        match new {
            None => drop(document.remove(key)),
            Some(new) => {
                let wrong = || format!("“{}” isn't a {}", new.value, new.kind);
                let value = new.write().ok_or_else(wrong)?;
                match document.get_mut(key).and_then(Item::as_value_mut) {
                    // What is behind it in the line stays.
                    Some(old) => {
                        let decor = old.decor().clone();
                        *old = value;
                        *old.decor_mut() = decor;
                    }
                    None => drop(document.insert(key, Item::Value(value))),
                }
            }
        }
        let text = document.to_string();
        write(&file, &text).map_err(|e| format!("can't write {}: {e}", file.display()))?;
        self.documents.insert(id, document);
        Ok(())
    }
}

/// So that nobody ever finds half of it
fn write(file: &Path, text: &str) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // It may be a link to where someone keeps all their settings.
    let file = std::fs::canonicalize(file).unwrap_or_else(|_| file.to_owned());
    let new = file.with_extension(format!("new-{}", std::process::id()));
    std::fs::write(&new, text)?;
    std::fs::rename(&new, &file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_and_comments() {
        let folder = std::env::temp_dir().join(format!("byo-store-{}", std::process::id()));
        let folders = ["own", "system"].map(|f| folder.join(f));
        std::fs::create_dir_all(&folders[1]).unwrap();
        std::fs::write(folders[1].join("dock.toml"), "size = 48\nold = true\n").unwrap();
        std::fs::write(folders[1].join("global.toml"), "wheel = 3\n").unwrap();
        let mut store = Store::new(folders.to_vec());
        let get = |s: &Store, key: &str| s.get("dock", key).map(|s| s.value);
        assert_eq!(get(&store, "size").as_deref(), Some("48"));
        assert_eq!(get(&store, "wheel").as_deref(), Some("3"));
        assert_eq!(store.get("keys", "style").unwrap().value, "mac");
        // What someone wrote counts more than what is built in.
        std::fs::write(folders[1].join("global.toml"), "wheel = 3\nstyle = 'pc'\n").unwrap();
        store.read();
        assert_eq!(store.get("keys", "style").unwrap().value, "pc");
        assert_eq!(store.all("keys")[0].1.value, "pc");

        let own = folders[0].join("dock.toml");
        store
            .set("dock", "size", Some(Setting::new("number", "64")))
            .unwrap();
        assert_eq!(std::fs::read_to_string(&own).unwrap(), "size = 64\n");
        std::fs::write(&own, "# mine\nsize = 64 # large\napps = [\"a\", \"b\"]\n").unwrap();
        store.read();
        assert_eq!(get(&store, "apps").as_deref(), Some("a\nb"));
        store
            .set("dock", "size", Some(Setting::new("number", "1.5")))
            .unwrap();
        let text = std::fs::read_to_string(&own).unwrap();
        assert!(text.starts_with("# mine\nsize = 1.5 # large\n"), "{text}");
        // A broken file changes nothing.
        std::fs::write(&own, "size = ").unwrap();
        store.read();
        assert_eq!(get(&store, "size").as_deref(), Some("1.5"));
        store.set("dock", "size", None).unwrap();
        assert_eq!(get(&store, "size").as_deref(), Some("48"));
        assert_eq!(store.all("dock").len(), 3);

        assert!(store.set("../x", "a", None).is_err());
        let wrong = Setting::new("number", "many");
        assert!(store.set("dock", "size", Some(wrong)).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }
}

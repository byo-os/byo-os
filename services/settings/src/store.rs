//! The files that settings are in: one for each domain, with others below it that count if it
//! doesn't have a key.

use byo_kit::tr;
use std::collections::{BTreeSet, HashMap};
use std::io;
use std::path::{Path, PathBuf};

use toml_edit::{Array, DocumentMut, Item, TableLike, Value};

/// What counts if nobody, not even whoever made the system, has said anything else
const BUILT_IN: [(&str, &str, &str); 6] = [
    ("appearance", "color-scheme", "dark"),
    ("appearance", "accent", "multicolor"),
    ("appearance", "text-scale", "1"),
    ("appearance", "icon-theme", "Nudge"),
    ("appearance", "symbol-theme", "Nudge"),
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
            other => Self::new("toml", other.to_string().trim()),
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
            "toml" => text.parse().ok()?,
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
    let mut kinds = ["string", "number", "bool", "list", "toml"].into_iter();
    kinds.find(|k| *k == name)
}

fn is_name(name: &str) -> bool {
    let is_good = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    name.starts_with(|c: char| c.is_ascii_alphanumeric()) && name.chars().all(is_good)
}

/// All that there is to know about a domain
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Domain {
    /// What the person has chosen, as it is in the file, if there is one
    pub own: Option<String>,
    /// What counts without that: a line for each key
    pub base: String,
    /// Those in `base` that come from the domain `global`
    pub global: Vec<String>,
    /// What is wrong with the file. Then `own` is what it was before.
    pub mistake: Option<String>,
}

/// What to do with a key, which can be in a table
pub enum Edit {
    Put(Value),
    Remove,
    /// It stays where it is.
    Rename(String),
}

/// Put a value into a table. What is behind the old one in the line stays.
fn put(table: &mut dyn TableLike, key: &str, mut value: Value) {
    value.decor_mut().clear();
    match table.get_mut(key).and_then(Item::as_value_mut) {
        Some(old) => {
            let decor = old.decor().clone();
            *old = value;
            *old.decor_mut() = decor;
        }
        None => drop(table.insert(key, Item::Value(value))),
    }
}

/// Everything behind it has to be put there again, as a table can't change the name of a key.
fn rename(table: &mut dyn TableLike, old: &str, new: &str) {
    let names = table.iter().map(|(name, _)| name.to_owned());
    let names: Vec<String> = names.skip_while(|n| n != old).collect();
    for name in names {
        // The comments before it
        let decor = table.key(&name).map(|k| k.leaf_decor().clone());
        let Some(item) = table.remove(&name) else {
            continue;
        };
        let name = if name == old { new } else { &name };
        table.insert(name, item);
        if let Some((mut key, decor)) = table.key_mut(name).zip(decor) {
            *key.leaf_decor_mut() = decor;
        }
    }
}

fn change(document: &mut DocumentMut, path: &[String], edit: Edit) -> Result<(), String> {
    let (key, tables) = path.split_last().ok_or(tr!("there is no key"))?;
    let mut table: &mut dyn TableLike = document.as_table_mut();
    for name in tables {
        if !table.contains_key(name) {
            if !matches!(edit, Edit::Put(_)) {
                return Err(format!("there is no “{name}”"));
            }
            // Only a value can be in a table that is a value itself.
            table.insert(name, Item::Value(Value::InlineTable(Default::default())));
        }
        let item = table.get_mut(name).and_then(Item::as_table_like_mut);
        table = item.ok_or_else(|| tr!("“{name}” isn’t a table", name))?;
    }
    match edit {
        Edit::Put(value) => put(table, key, value),
        _ if !table.contains_key(key) => return Err(format!("there is no “{key}”")),
        Edit::Remove => drop(table.remove(key)),
        Edit::Rename(new) if table.contains_key(&new) => {
            return Err(tr!("there is a “{new}” already", new));
        }
        Edit::Rename(new) => rename(table, key, &new),
    }
    Ok(())
}

pub struct Store {
    /// That of the person is the first, and the only one that is written to.
    folders: Vec<PathBuf>,
    /// By folder and domain
    documents: HashMap<(usize, String), DocumentMut>,
    /// What is wrong with files of the person
    mistakes: HashMap<String, String>,
    /// It is another one each time that something could be different.
    version: u64,
}

impl Store {
    pub fn new(folders: Vec<PathBuf>) -> Self {
        let mut store = Self {
            folders,
            documents: HashMap::new(),
            mistakes: HashMap::new(),
            version: 0,
        };
        store.read();
        store
    }

    /// Those of the person, of whoever runs the machine, and of the system
    pub fn usual_folders() -> Vec<PathBuf> {
        let shared = byo_kit::types::data_folders().into_iter().rev();
        let own = [byo_kit::folders::config(), "/etc".into()];
        let all = own.into_iter().chain(shared);
        all.map(|f| f.join("byo-os/settings")).collect()
    }

    pub fn folders(&self) -> &[PathBuf] {
        &self.folders
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn file(&self, domain: &str) -> Option<PathBuf> {
        Some(self.folders.first()?.join(format!("{domain}.toml")))
    }

    /// Read all files again. Those that are broken stay as they were.
    pub fn read(&mut self) {
        let mut new = HashMap::new();
        self.mistakes.clear();
        self.version += 1;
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
                        if i == 0 {
                            self.mistakes.insert(name.to_owned(), e);
                        }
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

    /// Whether a key is in a file, and not only built in
    pub fn is_written(&self, domain: &str, key: &str) -> bool {
        self.get_only(domain, key)
            .or_else(|| self.get_only(GLOBAL, key))
            .is_some()
    }

    /// There was an icon theme `paper` for what are two choices now.
    pub fn renew(&mut self) -> Result<(), String> {
        let icons = self.get_only("appearance", "icon-theme");
        if icons.is_none_or(|s| s.value != "paper") {
            return Ok(());
        }
        let new = |name: &str| Some(Setting::new("string", name));
        if !self.is_written("appearance", "symbol-theme") {
            self.set("appearance", "symbol-theme", new("NudgeMonochrome"))?;
        }
        self.set("appearance", "icon-theme", new("NudgeFlat"))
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
        let written = written.chain(self.mistakes.keys().cloned());
        let built_in = BUILT_IN.iter().map(|(domain, ..)| (*domain).to_owned());
        let mut all: Vec<_> = written.chain(built_in).collect();
        all.sort();
        all.dedup();
        all
    }

    /// Everything about one, for those who want to show or change all of it
    pub fn domain(&self, domain: &str) -> Domain {
        let document = |i: usize, domain: &str| self.documents.get(&(i, domain.to_owned()));
        let own = document(0, domain);
        // Those of the domain, and then those of `global`, as in `get`. The own file isn't among them.
        let lower = (1..self.folders.len()).filter_map(|i| document(i, domain));
        let global = (0..self.folders.len()).filter(|_| domain != GLOBAL);
        let global = global.filter_map(|i| document(i, GLOBAL));
        let mut base = DocumentMut::new();
        let mut names = BTreeSet::new();
        let layers = lower.map(|d| (d, false)).chain(global.map(|d| (d, true)));
        for (document, is_global) in layers {
            for (key, item) in document.iter() {
                if base.contains_key(key) {
                    continue;
                }
                let Ok(mut value) = item.clone().into_value() else {
                    continue;
                };
                value.decor_mut().clear();
                base.insert(key, Item::Value(value));
                if is_global {
                    names.insert(key.to_owned());
                }
            }
        }
        for (_, key, value) in BUILT_IN.iter().filter(|(d, ..)| *d == domain) {
            let value = Setting::new(Setting::guess(value), *value).write();
            if let Some(value) = value.filter(|_| !base.contains_key(key)) {
                base.insert(key, Item::Value(value));
            }
        }
        Domain {
            own: own.map(ToString::to_string),
            base: base.to_string(),
            global: names.into_iter().collect(),
            mistake: self.mistakes.get(domain).cloned(),
        }
    }

    /// The text of a file that may be changed, and where it is
    fn begin(&mut self, domain: &str) -> Result<(PathBuf, String), String> {
        if !is_name(domain) {
            return Err(tr!("“{domain}” isn’t a valid name for a domain", domain));
        }
        let file = self
            .file(domain)
            .ok_or(tr!("there is no folder for settings"))?;
        // Someone may have changed it just now.
        self.read();
        if let Some(mistake) = self.mistakes.get(domain) {
            return Err(tr!("the file has a mistake in it: {mistake}", mistake));
        }
        let document = self.documents.get(&(0, domain.to_owned()));
        Ok((file, document.map(ToString::to_string).unwrap_or_default()))
    }

    /// Change a key, which can be in tables. Returns what was in the file, and what is in it now.
    pub fn edit(
        &mut self,
        domain: &str,
        path: &[String],
        edit: Edit,
    ) -> Result<(String, String), String> {
        let first = path.first().map_or("", String::as_str);
        let new = match &edit {
            Edit::Rename(new) if path.len() == 1 => new.as_str(),
            _ => first,
        };
        // Programs couldn't ask for others.
        if let Some(name) = [first, new].into_iter().find(|n| !is_name(n)) {
            return Err(tr!(
                "“{name}” isn’t a valid name for a key in “{domain}”",
                name,
                domain
            ));
        }
        let (file, before) = self.begin(domain)?;
        let id = (0, domain.to_owned());
        let mut document = self.documents.get(&id).cloned().unwrap_or_default();
        change(&mut document, path, edit)?;
        let after = document.to_string();
        write(&file, &after).map_err(|e| format!("can’t write {}: {e}", file.display()))?;
        self.documents.insert(id, document);
        self.version += 1;
        Ok((before, after))
    }

    /// Have another text in the file, or no file if there is none. With `was`, only if that is what
    /// is in it.
    pub fn replace(
        &mut self,
        domain: &str,
        text: &str,
        was: Option<&str>,
    ) -> Result<(String, String), String> {
        let (file, before) = self.begin(domain)?;
        if was.is_some_and(|w| w != before) {
            return Err("changed".into());
        }
        let document: DocumentMut = text.parse().map_err(|e| format!("{e}"))?;
        let id = (0, domain.to_owned());
        let done = match text.is_empty() {
            true if !file.exists() => Ok(()),
            true => std::fs::remove_file(&file),
            false => write(&file, text),
        };
        done.map_err(|e| format!("can’t write {}: {e}", file.display()))?;
        match text.is_empty() {
            true => drop(self.documents.remove(&id)),
            false => drop(self.documents.insert(id, document)),
        }
        self.version += 1;
        Ok((before, text.to_owned()))
    }

    /// Change one, or go back to what it is without the person's own with `None`.
    pub fn set(&mut self, domain: &str, key: &str, new: Option<Setting>) -> Result<(), String> {
        if !is_name(key) {
            return Err(tr!(
                "“{key}” isn’t a valid name for a key in “{domain}”",
                key,
                domain
            ));
        }
        // What someone has written there must not be lost, also if there is a mistake in it.
        let (file, _) = self.begin(domain)?;
        let id = (0, domain.to_owned());
        let mut document = self.documents.get(&id).cloned().unwrap_or_default();
        match new {
            None => drop(document.remove(key)),
            Some(new) => {
                let wrong = || format!("“{}” isn’t a {}", new.value, new.kind);
                let value = new.write().ok_or_else(wrong)?;
                put(document.as_table_mut(), key, value);
            }
        }
        let text = document.to_string();
        write(&file, &text).map_err(|e| format!("can’t write {}: {e}", file.display()))?;
        self.documents.insert(id, document);
        self.version += 1;
        Ok(())
    }
}

/// It may be a link to where someone keeps all their settings, and stays one.
fn write(file: &Path, text: &str) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    byo_kit::files::write(file, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paper_was_an_icon_theme() {
        let folder = std::env::temp_dir().join(format!("byo-renew-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("appearance.toml");
        for (old, icons, symbols) in [
            ("icon-theme = \"paper\"\n", "NudgeFlat", "NudgeMonochrome"),
            (
                "icon-theme = \"paper\"\nsymbol-theme = \"Nudge\"\n",
                "NudgeFlat",
                "Nudge",
            ),
            ("icon-theme = \"breeze\"\n", "breeze", "Nudge"),
        ] {
            std::fs::write(&file, old).unwrap();
            let mut store = Store::new(vec![folder.clone()]);
            store.renew().unwrap();
            let get = |key: &str| store.get("appearance", key).unwrap().value;
            assert_eq!([get("icon-theme"), get("symbol-theme")], [icons, symbols]);
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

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
        assert!(store.set("dock", "size", None).is_err());
        assert_eq!(std::fs::read_to_string(&own).unwrap(), "size = ");
        // Neither does someone lose what they have written just now.
        std::fs::write(&own, "# mine\nsize = 1\napps = [\"a\", \"b\"]\n").unwrap();
        store.set("dock", "size", None).unwrap();
        assert!(std::fs::read_to_string(&own).unwrap().contains("apps"));
        assert_eq!(get(&store, "size").as_deref(), Some("48"));
        assert_eq!(store.all("dock").len(), 3);

        assert!(store.set("../x", "a", None).is_err());
        let wrong = Setting::new("number", "many");
        assert!(store.set("dock", "size", Some(wrong)).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn whole_domains() {
        let folder = std::env::temp_dir().join(format!("byo-domains-{}", std::process::id()));
        let folders = ["own", "system"].map(|f| folder.join(f));
        folders
            .iter()
            .for_each(|f| std::fs::create_dir_all(f).unwrap());
        let write = |folder: usize, name: &str, text: &str| {
            std::fs::write(folders[folder].join(name), text).unwrap();
        };
        write(
            1,
            "dock.toml",
            "size = 48 # pixels\n[edge]\nside = \"left\"\n",
        );
        write(0, "global.toml", "wheel = 3\nsize = 5\n");
        let own = "# mine\nsize = 64 # large\n\n[edge]\n# far\ngap = 2 # px\nside = 'top'\n";
        write(0, "dock.toml", own);
        let mut store = Store::new(folders.to_vec());
        let dock = store.domain("dock");
        assert_eq!(dock.own.as_deref(), Some(own));
        assert_eq!(
            dock.base,
            "size = 48\nedge = { side = \"left\" }\nwheel = 3\n"
        );
        assert_eq!(dock.global, ["wheel"]);
        assert!(store.domain("keys").base.contains("style = \"mac\""));
        assert_eq!(store.domain("keys").own, None);

        let path = |text: &str| text.split('/').map(str::to_owned).collect::<Vec<_>>();
        let value = |text: &str| Edit::Put(text.parse().unwrap());
        let (before, after) = store.edit("dock", &path("edge/gap"), value("3")).unwrap();
        assert_eq!(before, own);
        assert_eq!(after, own.replace("gap = 2 #", "gap = 3 #"));
        let rename = Edit::Rename("space".into());
        let (_, after) = store.edit("dock", &path("edge/gap"), rename).unwrap();
        assert_eq!(after, own.replace("gap = 2 #", "space = 3 #"));
        let (_, after) = store
            .edit("dock", &path("edge/side"), Edit::Remove)
            .unwrap();
        assert!(after.ends_with("space = 3 # px\n"), "{after}");
        let date = value("2026-12-24");
        let (_, after) = store.edit("dock", &path("more/when"), date).unwrap();
        assert!(after.contains("more = { when = 2026-12-24 }"), "{after}");
        assert_eq!(store.get("dock", "more").unwrap().kind, "toml");

        for (wrong, edit) in [
            ("size/a", value("1")),
            ("none", Edit::Remove),
            ("size", Edit::Rename("more".into())),
            ("size", Edit::Rename("a b".into())),
            ("a b", value("1")),
        ] {
            assert!(store.edit("dock", &path(wrong), edit).is_err(), "{wrong}");
        }
        assert!(store.replace("dock", "a = ", None).is_err());
        assert!(store.replace("dock", own, Some("other")).is_err());
        assert!(store.replace("../x", own, None).is_err());
        let (before, _) = store.replace("dock", own, Some(&after)).unwrap();
        assert_eq!(before, after);
        store.replace("dock", "", None).unwrap();
        assert!(!folders[0].join("dock.toml").exists());
        assert_eq!(store.get("dock", "size").unwrap().value, "48");
        // What is in a file with a mistake isn't lost.
        write(0, "new.toml", "a = ");
        assert!(store.edit("new", &path("b"), value("1")).is_err());
        assert!(store.domain("new").mistake.is_some());
        assert!(store.domains().contains(&"new".to_owned()));
        std::fs::remove_dir_all(folder).unwrap();
    }
}

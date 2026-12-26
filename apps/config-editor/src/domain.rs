//! What is in a domain, as a tree of keys.

use std::collections::BTreeSet;

use toml_edit::{DocumentMut, InlineTable, Key, Value};

use crate::known;
use crate::value::{Kind, clean, of_item, short};

/// The names of tables, and then that of a key
pub type Path = Vec<String>;

/// As in a TOML file: `edge."a b"`
pub fn show_path(path: &[String]) -> String {
    let names = path
        .iter()
        .map(|p| Key::new(p.as_str()).display_repr().into_owned());
    names.collect::<Vec<_>>().join(".")
}

pub fn read_path(text: &str) -> Option<Path> {
    let keys = Key::parse(text).ok()?;
    Some(keys.iter().map(|k| k.get().to_owned()).collect())
}

/// Whether programs could ask for it, and there could be a file for it if it is a domain
pub fn is_name(name: &str) -> bool {
    let is_good = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    name.starts_with(|c: char| c.is_ascii_alphanumeric()) && name.chars().all(is_good)
}

/// What is wrong with the name of a key, if anything
pub fn mistake(name: &str, is_in_table: bool) -> Option<&'static str> {
    match is_in_table {
        _ if name.is_empty() => Some("It needs a name"),
        true if name.chars().any(char::is_control) => Some("It can’t have a line break in it"),
        false if !is_name(name) => Some("It can only have a–z, 0–9, -, _ and . in it"),
        _ => None,
    }
}

/// Where a value is from
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Someone has chosen it.
    Own,
    /// The files of the system, or what is built into `byo-settings`
    System,
    /// The domain `global`
    Global,
    /// What the program does if there is no such key at all
    Program,
}

/// A key that isn't in a table
#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub value: Value,
    pub origin: Origin,
    /// What it would be if nobody had chosen it, and where that is from
    pub default: Option<(Value, Origin)>,
}

#[derive(Debug, Clone, Default)]
pub struct Domain {
    pub name: String,
    pub file: String,
    /// What is in the file, if there is one
    pub own: Option<String>,
    /// What is wrong with it
    pub mistake: Option<String>,
    pub entries: Vec<Entry>,
}

/// A line of the table
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub path: Path,
    pub kind: Kind,
    pub text: String,
    pub is_own: bool,
    /// For tables
    pub is_open: Option<bool>,
}

/// What the settings daemon should do
#[derive(Debug, Clone)]
pub struct Edit {
    pub path: Path,
    /// `None` removes it.
    pub value: Option<Value>,
}

/// What can't be read has nothing in it.
pub fn parse(text: &str) -> DocumentMut {
    text.parse().unwrap_or_default()
}

/// What is in a file, with the keys of another one instead of those that are in both
pub fn merge(own: &str, new: &str) -> String {
    let mut document = parse(own);
    for (key, item) in parse(new).iter() {
        // What stands above a key is of its owner, and stays.
        match document.get_mut(key) {
            Some(old) => *old = item.clone(),
            None => drop(document.insert(key, item.clone())),
        }
    }
    document.to_string()
}

/// A value in tables
pub fn inside<'a>(value: &'a Value, path: &[String]) -> Option<&'a Value> {
    path.iter()
        .try_fold(value, |value, name| value.as_inline_table()?.get(name))
}

/// The value at a path in a file
pub fn value_at(document: &DocumentMut, path: &[String]) -> Option<Value> {
    let (first, rest) = path.split_first()?;
    let value = of_item(document.get(first)?)?;
    inside(&value, rest).map(clean)
}

/// Change or remove what is at a path in a table. Tables that aren't there yet are made.
fn put(value: &mut Value, path: &[String], new: Option<Value>) {
    let Some((name, rest)) = path.split_first() else {
        return;
    };
    let Some(table) = value.as_inline_table_mut() else {
        return;
    };
    match (rest, new) {
        ([], Some(new)) => drop(table.insert(name.as_str(), new)),
        ([], None) => drop(table.remove(name)),
        (rest, new) => {
            if table.get(name).is_none() {
                table.insert(name.as_str(), InlineTable::new().into());
            }
            if let Some(inner) = table.get_mut(name) {
                put(inner, rest, new);
            }
        }
    }
}

impl Domain {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            ..Default::default()
        }
    }

    /// With what `?read` has answered
    pub fn read(&mut self, own: Option<&str>, base: &str, global: &str) {
        self.own = own.map(str::to_owned);
        let (own, base) = (parse(own.unwrap_or_default()), parse(base));
        let global: BTreeSet<&str> = global.lines().collect();
        let known = known::all(&self.name).map(|k| k.key);
        let below = base.iter().map(|(k, _)| k);
        // Those that are only in `global` are shown there.
        let below = below.filter(|k| !global.contains(k));
        let written = own.iter().map(|(k, _)| k);
        let names: BTreeSet<&str> = written.chain(below).chain(known).collect();
        let entry = |name: &str| {
            let of_program = || {
                let known = known::find(&self.name, name).filter(|k| k.key == name)?;
                Some((known.default(), Origin::Program))
            };
            let origin = match global.contains(name) {
                true => Origin::Global,
                false => Origin::System,
            };
            let default = base.get(name).and_then(of_item).map(|v| (v, origin));
            let default = default.or_else(of_program);
            let (value, origin) = match own.get(name).and_then(of_item) {
                Some(value) => (value, Origin::Own),
                None => default.clone()?,
            };
            Some(Entry {
                name: name.to_owned(),
                value,
                origin,
                default,
            })
        };
        let mut entries: Vec<Entry> = names.into_iter().filter_map(entry).collect();
        entries.sort_by_cached_key(|e| e.name.to_lowercase());
        self.entries = entries;
    }

    pub fn entry(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.name == name)
    }

    pub fn get(&self, path: &[String]) -> Option<&Value> {
        let (first, rest) = path.split_first()?;
        inside(&self.entry(first)?.value, rest)
    }

    pub fn is_own(&self, path: &[String]) -> bool {
        let entry = path.first().and_then(|p| self.entry(p));
        entry.is_some_and(|e| e.origin == Origin::Own)
    }

    /// What it would be if nobody had chosen it. In a table, there may be none for a key even if
    /// there is one for the table.
    pub fn default(&self, path: &[String]) -> Option<(&Value, Origin)> {
        let (first, rest) = path.split_first()?;
        let (value, origin) = self.entry(first)?.default.as_ref()?;
        Some((inside(value, rest)?, *origin))
    }

    /// How many keys someone has chosen
    pub fn count(&self) -> usize {
        let own = self.entries.iter().filter(|e| e.origin == Origin::Own);
        own.count()
    }

    /// All lines, with what is in tables that are open
    pub fn rows(&self, is_open: impl Fn(&[String]) -> bool, only_own: bool) -> Vec<Row> {
        let mut rows = Vec::new();
        for entry in &self.entries {
            let is_own = entry.origin == Origin::Own;
            if is_own || !only_own {
                let mut path = vec![entry.name.clone()];
                add_rows(&mut rows, &mut path, &entry.value, is_own, &is_open);
            }
        }
        rows
    }

    /// How to have another value somewhere. A table that is a default has to be written whole, as
    /// what is in it would be gone otherwise.
    pub fn edit(&self, path: &[String], value: Option<Value>) -> Edit {
        let entry = path.first().and_then(|p| self.entry(p));
        let entry = entry.filter(|e| e.origin != Origin::Own && e.value.is_inline_table());
        match entry {
            Some(entry) if path.len() > 1 => {
                let mut whole = entry.value.clone();
                put(&mut whole, &path[1..], value);
                Edit {
                    path: path[..1].to_vec(),
                    value: Some(whole),
                }
            }
            _ => Edit {
                path: path.to_vec(),
                value,
            },
        }
    }

    /// Show a change at once, before the daemon has made it. It says what is really there after that.
    pub fn apply(&mut self, edit: &Edit) {
        let Some((first, rest)) = edit.path.split_first() else {
            return;
        };
        let at = self.entries.iter().position(|e| e.name == *first);
        let Some(at) = at else {
            let Some(value) = edit.value.clone().filter(|_| rest.is_empty()) else {
                return;
            };
            self.entries.push(Entry {
                name: first.clone(),
                value,
                origin: Origin::Own,
                default: None,
            });
            return self.entries.sort_by_cached_key(|e| e.name.to_lowercase());
        };
        let entry = &mut self.entries[at];
        match (&edit.value, rest) {
            (Some(value), []) => (entry.value, entry.origin) = (value.clone(), Origin::Own),
            (value, [_, ..]) => put(&mut entry.value, rest, value.clone()),
            (None, []) => match entry.default.clone() {
                Some(default) => (entry.value, entry.origin) = default,
                None => drop(self.entries.remove(at)),
            },
        }
    }
}

fn add_rows(
    rows: &mut Vec<Row>,
    path: &mut Path,
    value: &Value,
    is_own: bool,
    is_open: &impl Fn(&[String]) -> bool,
) {
    let table = value.as_inline_table();
    let opened = table.map(|_| is_open(path.as_slice()));
    rows.push(Row {
        path: path.clone(),
        kind: Kind::of(value),
        text: short(value),
        is_own,
        is_open: opened,
    });
    let Some(table) = table.filter(|_| opened == Some(true)) else {
        return;
    };
    let mut all: Vec<_> = table.iter().collect();
    all.sort_by_cached_key(|(name, _)| name.to_lowercase());
    for (name, value) in all {
        path.push(name.to_owned());
        add_rows(rows, path, value, is_own, is_open);
        path.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::written;

    fn path(text: &str) -> Path {
        read_path(text).unwrap()
    }

    fn dock() -> Domain {
        let mut dock = Domain::new("dock");
        let own = "size = 64 # large\n[Edge]\nside = 'top'\nmore = { a = 1 }\n";
        let base = "size = 48\nwheel = 3\nbase = { x = 1, y = 2 }\nstyle = 'pc'\n";
        dock.read(Some(own), base, "wheel");
        dock
    }

    #[test]
    fn paths() {
        assert_eq!(show_path(&path("a.'b c'.\"d.e\"")), "a.\"b c\".\"d.e\"");
        assert!(read_path("a b").is_none() && read_path("").is_none());
        assert!(is_name("org.x-1") && !is_name("") && !is_name("../a") && !is_name("a b"));
        assert!(mistake("a b", false).is_some() && mistake("a b", true).is_none());
        assert!(mistake("", true).is_some() && mistake("a\n", true).is_some());
    }

    #[test]
    fn all_keys_and_where_they_are_from() {
        let dock = dock();
        let names: Vec<_> = dock.entries.iter().map(|e| (&*e.name, e.origin)).collect();
        // `wheel` is only in `global`.
        let expected = [
            ("base", Origin::System),
            ("Edge", Origin::Own),
            ("size", Origin::Own),
            ("style", Origin::System),
        ];
        assert_eq!(names, expected);
        assert_eq!(dock.count(), 2);
        let (value, origin) = dock.default(&path("size")).unwrap();
        assert_eq!((&*written(value), origin), ("48", Origin::System));
        assert!(dock.default(&path("Edge")).is_none());

        let mut lock = Domain::new("lock");
        lock.read(None, "after = 5\n", "after");
        let after = lock.entry("after").unwrap();
        assert_eq!(
            (&*written(&after.value), after.origin),
            ("5", Origin::Global)
        );
        let sleep = lock.entry("sleep").unwrap();
        assert_eq!(sleep.origin, Origin::Program);
    }

    #[test]
    fn the_tree() {
        let dock = dock();
        let show = |open: &[&str], only_own| {
            let is_open = |p: &[String]| open.contains(&show_path(p).as_str());
            let rows = dock.rows(is_open, only_own).into_iter();
            let rows = rows.map(|r| format!("{} {}", show_path(&r.path), r.text));
            rows.collect::<Vec<_>>().join("\n")
        };
        assert_eq!(
            show(&[], false),
            "base 2 keys\nEdge 2 keys\nsize 64\nstyle pc"
        );
        assert_eq!(
            show(&["Edge", "Edge.more"], true),
            "Edge 2 keys\nEdge.more 1 key\nEdge.more.a 1\nEdge.side top\nsize 64"
        );
    }

    #[test]
    fn edits() {
        let mut dock = dock();
        let show = |edit: &Edit| {
            let value = edit.value.as_ref().map(written);
            (show_path(&edit.path), value.unwrap_or_default())
        };
        let edit = dock.edit(&path("Edge.side"), Some("left".into()));
        assert_eq!(show(&edit), ("Edge.side".into(), "\"left\"".into()));
        dock.apply(&edit);
        assert_eq!(dock.get(&path("Edge.side")).unwrap().as_str(), Some("left"));
        // All of a default is copied.
        let edit = dock.edit(&path("base.x"), None);
        assert_eq!(show(&edit), ("base".into(), "{ y = 2 }".into()));
        dock.apply(&edit);
        assert!(dock.is_own(&path("base")) && dock.get(&path("base.x")).is_none());
        let edit = dock.edit(&path("base.z.w"), Some(true.into()));
        dock.apply(&edit);
        assert!(dock.get(&path("base.z.w")).is_some());
        let edit = dock.edit(&path("size"), None);
        dock.apply(&edit);
        assert_eq!(written(dock.get(&path("size")).unwrap()), "48");
        let edit = dock.edit(&path("Edge"), None);
        dock.apply(&edit);
        assert!(dock.get(&path("Edge")).is_none());
        let edit = dock.edit(&path("new"), Some(1_i64.into()));
        dock.apply(&edit);
        assert_eq!(dock.count(), 2);
    }

    #[test]
    fn in_files() {
        let document = parse("[a.b]\nc = [1, 2] # two\n");
        let value = value_at(&document, &path("a.b.c")).unwrap();
        assert_eq!(written(&value), "[1, 2]");
        assert!(value_at(&document, &path("a.c")).is_none());
        let merged = merge(
            "# mine\na = 1\nb = 2 # two\n[t]\nx = 1\n",
            "a = 3\n[t]\ny = 2\n",
        );
        assert!(merged.starts_with("# mine"), "{merged}");
        assert!(merged.contains("b = 2 # two"), "{merged}");
        let merged = parse(&merged);
        let table = value_at(&merged, &path("t")).unwrap();
        assert_eq!(written(&table), "{ y = 2 }");
        assert_eq!(written(&value_at(&merged, &path("a")).unwrap()), "3");
    }
}

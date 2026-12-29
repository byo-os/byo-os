//! What restic writes. Types and fields that we don't know are ignored, and those without a value may be missing. Names in there
//! are from a repository, so they can be anything.

use jiff::Timestamp;
use serde_json::Value;

use super::{Restored, is_id};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32, pub u32, pub u32);

impl Version {
    /// From “restic 0.20.0 compiled with …”
    pub fn read(text: &str) -> Option<Self> {
        let version = text.strip_prefix("restic ")?.split_whitespace().next()?;
        let mut parts = version.split(['.', '-', '+']).map(|p| p.parse().ok());
        let [major, minor, patch] = [parts.next()??, parts.next()??, parts.next()??];
        Some(Self(major, minor, patch))
    }
}

/// How far something is, in bytes
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
    /// Seconds
    pub left: Option<u64>,
}

/// What a backup did
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Summary {
    pub snapshot: String,
    pub files: u64,
    pub bytes: u64,
    /// What it has added to the repository
    pub added: u64,
    /// How many files couldn't be read, and the first ones of them, with why
    pub unread: u64,
    pub errors: Vec<(String, String)>,
}

pub enum Said {
    Progress(Progress),
    Summary(Summary),
}

pub enum Back {
    Progress(Progress),
    Restored(Restored),
}

/// A snapshot in a repository
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub id: String,
    /// In seconds since 1970
    pub time: i64,
    pub host: String,
    pub is_partial: bool,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    File,
    Folder,
    Link,
    Other,
}

/// A file or folder in a snapshot
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub path: String,
    pub kind: NodeKind,
    pub size: u64,
    pub time: i64,
}

impl Node {
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or_default()
    }
}

/// So that a name only fits itself in a pattern
pub fn escape(name: &str) -> String {
    let mut text = String::with_capacity(name.len());
    for letter in name.chars() {
        if "*?[]\\".contains(letter) {
            text.push('\\');
        }
        text.push(letter);
    }
    text
}

fn number(value: &Value, name: &str) -> u64 {
    value[name].as_u64().unwrap_or_default()
}

fn text(value: &Value, name: &str) -> String {
    value[name].as_str().unwrap_or_default().to_owned()
}

fn time(value: &Value, name: &str) -> Option<i64> {
    let time: Timestamp = value[name].as_str()?.parse().ok()?;
    Some(time.as_second())
}

fn progress(value: &Value, done: &str) -> Progress {
    let total = number(value, "total_bytes");
    Progress {
        done: number(value, done).min(total),
        total,
        left: value["seconds_remaining"].as_u64().filter(|s| *s > 0),
    }
}

/// The lines that are messages of a kind
fn message(line: &[u8], kind: &str) -> Option<Value> {
    let value: Value = serde_json::from_slice(line).ok()?;
    (value["message_type"] == kind).then_some(value)
}

pub fn initialized(all: &[u8]) -> Option<String> {
    let mut lines = all.split(|b| *b == b'\n');
    let value = lines.find_map(|l| message(l, "initialized"))?;
    Some(text(&value, "id")).filter(|id| is_id(id))
}

pub fn config_id(all: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(all).ok()?;
    Some(text(&value, "id")).filter(|id| is_id(id))
}

pub fn backup(line: &[u8]) -> Option<Said> {
    if let Some(value) = message(line, "status") {
        return Some(Said::Progress(progress(&value, "bytes_done")));
    }
    let value = message(line, "summary")?;
    let snapshot = text(&value, "snapshot_id");
    is_id(&snapshot).then(|| {
        Said::Summary(Summary {
            snapshot,
            files: number(&value, "total_files_processed"),
            bytes: number(&value, "total_bytes_processed"),
            added: number(&value, "data_added"),
            ..Summary::default()
        })
    })
}

pub fn restore(line: &[u8]) -> Option<Back> {
    if let Some(value) = message(line, "status") {
        return Some(Back::Progress(progress(&value, "bytes_restored")));
    }
    let value = message(line, "summary")?;
    Some(Back::Restored(Restored {
        files: number(&value, "files_restored"),
        bytes: number(&value, "bytes_restored"),
        problems: 0,
    }))
}

pub fn snapshots(all: &[u8]) -> Option<Vec<Found>> {
    let value: Value = serde_json::from_slice(all).ok()?;
    // Without any, some versions write `null`.
    let none = Vec::new();
    let all = match &value {
        Value::Null => &none,
        value => value.as_array()?,
    };
    let texts = |value: &Value| -> Vec<String> {
        let all = value.as_array().into_iter().flatten();
        all.filter_map(|t| Some(t.as_str()?.to_owned())).collect()
    };
    let one = |value: &Value| {
        let id = text(value, "id");
        Some(Found {
            time: time(value, "time").filter(|_| is_id(&id))?,
            id,
            host: text(value, "hostname"),
            is_partial: texts(&value["tags"]).iter().any(|t| t == "partial"),
            paths: texts(&value["paths"]),
        })
    };
    let mut all: Vec<Found> = all.iter().filter_map(one).collect();
    // Steps of a first backup can be in the same second.
    all.sort_by(|a, b| (a.time, !a.is_partial, &a.id).cmp(&(b.time, !b.is_partial, &b.id)));
    Some(all)
}

fn node_of(value: &Value) -> Option<Node> {
    let path = text(value, "path");
    // Whatever isn't a plain path isn't one of ours, and could lead somewhere else.
    let is_plain = path.starts_with('/') && !path.split('/').any(|p| p == ".." || p == ".");
    is_plain.then(|| Node {
        kind: match value["type"].as_str() {
            Some("file") => NodeKind::File,
            Some("dir") => NodeKind::Folder,
            Some("symlink") => NodeKind::Link,
            _ => NodeKind::Other,
        },
        size: number(value, "size"),
        time: time(value, "mtime").unwrap_or_default(),
        path,
    })
}

pub fn node(line: &[u8]) -> Option<Node> {
    let value: Value = serde_json::from_slice(line).ok()?;
    let is_node = value["struct_type"] == "node" || value["message_type"] == "node";
    is_node.then(|| node_of(&value)).flatten()
}

/// For each snapshot, what has fit
pub fn matches(all: &[u8]) -> Option<Vec<(String, Vec<Node>)>> {
    let value: Value = serde_json::from_slice(all).ok()?;
    let one = |value: &Value| {
        let id = text(value, "snapshot");
        let nodes = value["matches"].as_array()?.iter().filter_map(node_of);
        is_id(&id).then(|| (id, nodes.collect()))
    };
    match &value {
        Value::Null => Some(Vec::new()),
        value => Some(value.as_array()?.iter().filter_map(one).collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "b3e61312c81a6b5b508abcbb79a5a14f17ca0acdc226318bbbca8c07e16c3033";

    #[test]
    fn versions() {
        let read = |text| Version::read(text);
        let old = read("restic 0.16.4 compiled with go1.22.2 on linux/amd64\n");
        assert_eq!(old, Some(Version(0, 16, 4)));
        assert_eq!(
            read("restic 0.18.0-dev (compiled manually)"),
            Some(Version(0, 18, 0))
        );
        assert!(read("restic 0.20.0").unwrap() > old.unwrap());
        assert_eq!(read("rustic 1.0.0"), None);
        assert_eq!(read("restic 1"), None);
    }

    #[test]
    fn what_a_backup_says() {
        let line = br#"{"message_type":"status","percent_done":0.5,"total_bytes":10,"bytes_done":50,"new":1}"#;
        let Some(Said::Progress(now)) = backup(line) else {
            panic!("no progress");
        };
        assert_eq!((now.done, now.total, now.left), (10, 10, None));
        let line = format!(r#"{{"message_type":"summary","snapshot_id":"{ID}","data_added":3}}"#);
        let Some(Said::Summary(last)) = backup(line.as_bytes()) else {
            panic!("no summary");
        };
        assert_eq!((last.added, last.files, &*last.snapshot), (3, 0, ID));
        for odd in [
            "",
            "a",
            "{}",
            "[]",
            r#"{"message_type":"summary","snapshot_id":"1"}"#,
        ] {
            assert!(backup(odd.as_bytes()).is_none());
        }
    }

    #[test]
    fn lists_of_snapshots() {
        let text = format!(
            r#"[{{"time":"2026-01-02T00:00:00.5+01:00","id":"{ID}","tags":["byo","partial"],"hostname":"d"}},
                {{"time":"?","id":"{ID}"}}, {{"time":"2026-01-02T00:00:00Z","id":"--help"}}]"#
        );
        let all = snapshots(text.as_bytes()).unwrap();
        assert_eq!(all.len(), 1);
        assert!(all[0].is_partial);
        assert_eq!(all[0].time, 1_767_308_400);
        assert_eq!(snapshots(b"null"), Some(Vec::new()));
        assert_eq!(snapshots(b"{}"), None);
    }

    #[test]
    fn nodes() {
        let line = br#"{"name":"a","type":"file","path":"/home/a","size":3,"mtime":"2026-01-02T00:00:00Z","struct_type":"node"}"#;
        let found = node(line).unwrap();
        assert_eq!(
            (found.name(), found.size, found.kind),
            ("a", 3, NodeKind::File)
        );
        assert!(node(br#"{"path":"/a/../../b","struct_type":"node"}"#).is_none());
        assert!(node(br#"{"path":"a","struct_type":"node"}"#).is_none());
        assert_eq!(escape(r"a[1]*?\"), r"a\[1\]\*\?\\");
    }
}

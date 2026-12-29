//! What is in snapshots, as lists for others. A snapshot never changes, so a list is only asked for once.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{fs, io};

use byo_kit::uri;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use sha2::{Digest as _, Sha256};

use crate::engine::{Node, NodeKind};
use crate::store::hex;

pub const SCHEME: &str = "backup";

/// What a snapshot is called in a place, such as `2026-12-29 14.05.09`. This sorts well, and says something to people.
pub fn name_of(time: i64, zone: &TimeZone) -> String {
    let time = Timestamp::from_second(time).unwrap_or_default();
    time.to_zoned(zone.clone())
        .strftime("%Y-%m-%d %H.%M.%S")
        .to_string()
}

/// `backup:/<place>/<snapshot>/home/ana`, taken apart. What isn't there is empty, and the path is `/` at least.
#[derive(Debug, Clone, PartialEq)]
pub struct Address {
    pub place: String,
    pub snapshot: String,
    pub path: String,
}

impl Address {
    pub fn read(text: &str) -> Option<Self> {
        let text = text.strip_prefix(SCHEME)?.strip_prefix(":/")?;
        let parts: Vec<&str> = text.split('/').filter(|p| !p.is_empty()).collect();
        if parts.iter().any(|p| [".", ".."].contains(p)) || text.contains('\0') {
            return None;
        }
        let part = |at: usize| parts.get(at).copied().unwrap_or_default().to_owned();
        Some(Self {
            place: part(0),
            snapshot: part(1),
            path: format!("/{}", parts.get(2..).unwrap_or_default().join("/")),
        })
    }

    /// The folder that it is in, and its name
    /// For what is directly in a folder, the path ends with a slash, and there is no name.
    pub fn split(&self) -> Option<(&str, &str)> {
        let (above, name) = self.path.rsplit_once('/')?;
        let above = if above.is_empty() { "/" } else { above };
        (!name.is_empty()).then_some((above, name))
    }
}

pub fn address(place: &str, snapshot: &str, path: &str) -> String {
    format!("{SCHEME}:/{place}/{snapshot}{path}")
}

/// The lines that a `file-source` answers with
pub fn entries(nodes: &[Node]) -> String {
    let mut text = String::new();
    for node in nodes {
        let kind = match node.kind {
            NodeKind::Folder => 'd',
            NodeKind::Link => 'l',
            NodeKind::File => 'f',
            // Sockets and so on
            NodeKind::Other => continue,
        };
        let size = match node.kind {
            NodeKind::File => node.size.to_string(),
            _ => "-".to_owned(),
        };
        let name = uri::encode(node.name().as_bytes());
        text.push_str(&format!("{kind} {size} {} {name}\n", node.time.max(0)));
    }
    text
}

/// Lists that were asked for before
#[derive(Clone)]
pub struct Lists(PathBuf);

impl Lists {
    pub fn new(folder: PathBuf) -> Self {
        Self(folder)
    }

    pub fn path(&self, place: &str, snapshot: &str, folder: &str) -> PathBuf {
        let name = Sha256::digest(folder.as_bytes());
        self.0.join(place).join(snapshot).join(&hex(&name)[..32])
    }

    pub fn save(&self, path: &Path, nodes: &[Node]) -> io::Result<()> {
        byo_kit::files::store(path, entries(nodes))
    }

    /// Remove those of snapshots that are gone.
    pub fn tidy(&self, place: &str, is_there: impl Fn(&str) -> bool) {
        for entry in fs::read_dir(self.0.join(place))
            .into_iter()
            .flatten()
            .flatten()
        {
            if entry.file_name().to_str().is_none_or(|n| !is_there(n)) {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }

    pub fn forget(&self, place: &str) {
        let _ = fs::remove_dir_all(self.0.join(place));
    }
}

/// A moment in which a folder or file was different from before
#[derive(Debug, Clone, PartialEq)]
pub struct Moment {
    pub snapshot: String,
    pub time: i64,
    /// Of a file, or of all files that are directly in a folder
    pub size: u64,
}

/// Those moments where something really was different, the oldest one first. `times` has all snapshots.
pub fn moments(found: &[(String, Vec<Node>)], times: &BTreeMap<String, i64>) -> Vec<Moment> {
    let mut all: Vec<_> = found
        .iter()
        .filter_map(|(id, nodes)| Some((*times.get(id)?, id, nodes)))
        .collect();
    all.sort_by_key(|(time, id, _)| (*time, *id));
    let mut last: Option<Vec<(&str, u64, i64)>> = None;
    let mut moments = Vec::new();
    for (time, id, nodes) in all {
        let about = |n: &Node| match n.kind {
            // A folder is another one if something in it is, which nobody sees here.
            NodeKind::Folder => (0, 0),
            _ => (n.size, n.time),
        };
        let mut now: Vec<_> = nodes
            .iter()
            .map(|n| (n.path.as_str(), about(n).0, about(n).1))
            .collect();
        now.sort_unstable();
        if last.as_ref() != Some(&now) {
            moments.push(Moment {
                snapshot: id.clone(),
                time,
                size: now.iter().map(|n| n.1).sum(),
            });
            last = Some(now);
        }
    }
    moments
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    fn node(path: &str, kind: NodeKind, size: u64, time: i64) -> Node {
        Node {
            path: path.into(),
            kind,
            size,
            time,
        }
    }

    #[test]
    fn addresses() {
        let read = Address::read;
        let all = read("backup:/disk/2026-12-29 14.05.09/home/ana/a b").unwrap();
        assert_eq!((&*all.place, &*all.path), ("disk", "/home/ana/a b"));
        assert_eq!(all.split(), Some(("/home/ana", "a b")));
        assert_eq!(
            address(&all.place, &all.snapshot, &all.path),
            "backup:/disk/2026-12-29 14.05.09/home/ana/a b"
        );
        let root = read("backup:/").unwrap();
        assert_eq!((&*root.place, &*root.path, root.split()), ("", "/", None));
        assert_eq!(
            read("backup:/disk/x/home").unwrap().split(),
            Some(("/", "home"))
        );
        assert_eq!(read("backup:/disk/x/../../y"), None);
        assert_eq!(read("archive:/a"), None);
        assert_eq!(name_of(0, &TimeZone::UTC), "1970-01-01 00.00.00");
    }

    #[test]
    fn lines() {
        let nodes = [
            node("/a/x y\n", NodeKind::File, 3, 5),
            node("/a/d", NodeKind::Folder, 0, 6),
            node("/a/s", NodeKind::Other, 0, 6),
        ];
        assert_eq!(entries(&nodes), "f 3 5 x%20y%0A\nd - 6 d\n");
        let folder = Folder::new("lists");
        let lists = Lists::new(folder.path().to_owned());
        let path = lists.path("disk", "abc", "/a");
        lists.save(&path, &nodes).unwrap();
        lists.tidy("disk", |id| id == "abc");
        assert!(path.exists());
        lists.tidy("disk", |_| false);
        assert!(!path.exists());
    }

    #[test]
    fn only_what_is_different() {
        let file = |size| vec![node("/a", NodeKind::File, size, 1)];
        let found = [
            ("c".to_owned(), file(2)),
            ("a".to_owned(), file(1)),
            ("b".to_owned(), file(1)),
            ("d".to_owned(), file(1)),
            ("unknown".to_owned(), file(9)),
        ];
        let times = ["a", "b", "c", "d"]
            .iter()
            .zip(1..)
            .map(|(id, t)| ((*id).to_owned(), t));
        let all = moments(&found, &times.collect());
        let ids: Vec<_> = all.iter().map(|m| &*m.snapshot).collect();
        assert_eq!(ids, ["a", "c", "d"]);
    }
}

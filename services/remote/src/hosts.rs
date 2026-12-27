//! Which computers there are: those of `~/.ssh/config`, and those that people have added.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Files that are included by others can include others in turn, but not without an end.
const DEEPEST: usize = 8;

/// One that someone has added
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Added {
    pub name: String,
    /// `name@host`, or only the host
    pub address: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    computer: Vec<Added>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Computer {
    /// It is in places of files, names of processes and so on, so it only has small letters, digits and `-`.
    pub id: String,
    pub name: String,
    pub address: String,
    pub port: Option<u16>,
    /// Someone has added it here, so it can be removed here.
    pub is_added: bool,
}

/// Whether `ssh` can have it as the name of a computer, with or without that of a person. It must not be taken for
/// an option.
pub fn is_address(text: &str) -> bool {
    let (person, host) = text.rsplit_once('@').unwrap_or(("me", text));
    let is_fine = |c: char| c.is_alphanumeric() || "._-:%[]".contains(c);
    let fits = |part: &str| !part.is_empty() && !part.starts_with('-') && part.chars().all(is_fine);
    text.len() < 256 && fits(person) && fits(host)
}

/// A name that can be anywhere
fn id_of(text: &str) -> String {
    let letter = |c: char| {
        if c.is_ascii_alphanumeric() {
            c.to_ascii_lowercase()
        } else {
            '-'
        }
    };
    let id: String = text.chars().map(letter).take(32).collect();
    match id.trim_matches('-') {
        "" => "computer".to_owned(),
        id if id.starts_with(|c: char| c.is_ascii_digit()) => format!("c{id}"),
        id => id.to_owned(),
    }
}

pub fn is_id(text: &str) -> bool {
    let is_fine = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    text.len() <= 40
        && text.starts_with(|c: char| c.is_ascii_lowercase())
        && text.bytes().all(is_fine)
}

/// All of them, each with an ID of its own. Those that were added come first.
pub fn all(added: &[Added], config: &[String]) -> Vec<Computer> {
    let mut all: Vec<Computer> = Vec::new();
    let of_config = config
        .iter()
        .map(|name| (name.as_str(), name.as_str(), None, false));
    let added = added.iter().map(|a| (&*a.name, &*a.address, a.port, true));
    for (name, address, port, is_added) in added.chain(of_config) {
        if !is_address(address) || all.iter().any(|c| c.address == address && c.port == port) {
            continue;
        }
        let name = if name.is_empty() { address } else { name };
        let first = id_of(name);
        let mut ids = std::iter::once(first.clone()).chain((2..).map(|n| format!("{first}-{n}")));
        let id = ids.find(|id| all.iter().all(|c| c.id != *id));
        all.push(Computer {
            id: id.unwrap_or(first),
            name: name.to_owned(),
            address: address.to_owned(),
            port,
            is_added,
        });
    }
    all
}

/// The names in the configuration of SSH that aren't patterns
pub fn of_config(home: &Path) -> Vec<String> {
    let mut names = Vec::new();
    read_config(&home.join(".ssh/config"), home, 0, &mut names);
    names
}

fn read_config(path: &Path, home: &Path, depth: usize, names: &mut Vec<String>) {
    let content = std::fs::read_to_string(path).unwrap_or_default();
    for line in content.lines() {
        let line = line.trim();
        let Some((key, rest)) = line.split_once(|c: char| c.is_whitespace() || c == '=') else {
            continue;
        };
        let rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '=');
        let words = rest.split_whitespace().map(|w| w.trim_matches('"'));
        if key.eq_ignore_ascii_case("host") {
            let is_plain = |w: &&str| !w.contains(['*', '?', '!']) && is_address(w);
            for name in words.filter(is_plain) {
                if !names.iter().any(|n| n == name) {
                    names.push(name.to_owned());
                }
            }
        } else if key.eq_ignore_ascii_case("include") && depth < DEEPEST {
            for word in words {
                for path in included(word, home) {
                    read_config(&path, home, depth + 1, names);
                }
            }
        }
    }
}

/// The files that `Include` means. Only the last part of a path can have a `*` here.
fn included(word: &str, home: &Path) -> Vec<PathBuf> {
    let path = match word.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => home.join(".ssh").join(word),
    };
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
    let (Some(name), Some(folder)) = (name, path.parent()) else {
        return Vec::new();
    };
    let Some((start, end)) = name.split_once('*') else {
        return vec![path];
    };
    let fits =
        |n: &str| n.len() >= start.len() + end.len() && n.starts_with(start) && n.ends_with(end);
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let files = files.filter(|f| f.file_name().to_str().is_some_and(fits));
    let mut files: Vec<PathBuf> = files.map(|f| f.path()).collect();
    files.sort();
    files
}

/// Where those are that people have added, such as `~/.config/byo-os/remote.toml`
pub struct Store {
    path: PathBuf,
    pub added: Vec<Added>,
}

impl Store {
    pub fn open(path: PathBuf) -> Self {
        let saved: Saved = match std::fs::read_to_string(&path) {
            Ok(content) => toml::from_str(&content).unwrap_or_else(|e| {
                tracing::error!("can't read {}: {e}", path.display());
                Saved::default()
            }),
            Err(_) => Saved::default(),
        };
        Self {
            path,
            added: saved.computer,
        }
    }

    pub fn add(&mut self, new: Added) -> io::Result<()> {
        let is_other = |a: &Added| a.address != new.address || a.port != new.port;
        self.added.retain(is_other);
        self.added.push(new);
        self.save()
    }

    pub fn remove(&mut self, computer: &Computer) -> io::Result<()> {
        let is_other = |a: &Added| a.address != computer.address || a.port != computer.port;
        self.added.retain(is_other);
        self.save()
    }

    fn save(&self) -> io::Result<()> {
        let saved = Saved {
            computer: self.added.clone(),
        };
        let content = toml::to_string(&saved).map_err(io::Error::other)?;
        write(&self.path, content.as_bytes())
    }
}

/// Others never see half of a file.
pub fn write(path: &Path, data: &[u8]) -> io::Result<()> {
    path.parent().map_or(Ok(()), std::fs::create_dir_all)?;
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".new");
    let new = path.with_file_name(name);
    std::fs::write(&new, data)?;
    std::fs::rename(new, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn added(name: &str, address: &str) -> Added {
        Added {
            name: name.into(),
            address: address.into(),
            port: None,
        }
    }

    #[test]
    fn addresses() {
        for fine in [
            "office",
            "ana@office.example",
            "10.0.0.1",
            "ana@fe80::1%eth0",
            "büro",
        ] {
            assert!(is_address(fine), "{fine}");
        }
        for wrong in [
            "",
            "-oProxyCommand=x",
            "a@-o",
            "a b",
            "a;b",
            "$(x)",
            "@a",
            "a@",
            "a'b",
        ] {
            assert!(!is_address(wrong), "{wrong}");
        }
    }

    #[test]
    fn each_has_an_id() {
        let own = [
            added("Büro", "ana@office"),
            added("", "10.0.0.1"),
            added("Evil", "-oX"),
        ];
        let config = ["b-ro".to_owned(), "nas".into(), "10.0.0.1".into()];
        let all = all(&own, &config);
        let ids: Vec<_> = all.iter().map(|c| (&*c.id, &*c.name, c.is_added)).collect();
        assert_eq!(
            ids,
            [
                ("b-ro", "Büro", true),
                ("c10-0-0-1", "10.0.0.1", true),
                ("b-ro-2", "b-ro", false),
                ("nas", "nas", false)
            ]
        );
        assert!(all.iter().all(|c| is_id(&c.id)));
        assert!(!is_id("a/b") && !is_id("") && !is_id("A") && !is_id("a_b"));
    }

    #[test]
    fn the_configuration_of_ssh() {
        let home = std::env::temp_dir().join(format!("byo-remote-config-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".ssh/more.d")).unwrap();
        let write = |name: &str, content: &str| {
            std::fs::write(home.join(".ssh").join(name), content).unwrap()
        };
        write(
            "config",
            "Include more.d/*.conf\nInclude config\n# Host no\nHost *\n  User ana\n\
             host=nas \"media\" !not *.x\n\tHostName 10.0.0.2\nMatch host other\n",
        );
        write("more.d/a.conf", "Host office\nHost nas\n");
        write("more.d/b.txt", "Host wrong\n");
        assert_eq!(of_config(&home), ["office", "nas", "media"]);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn what_was_added_stays() {
        let folder = std::env::temp_dir().join(format!("byo-remote-store-{}", std::process::id()));
        let path = folder.join("remote.toml");
        let mut store = Store::open(path.clone());
        store.add(added("Office", "office")).unwrap();
        store.add(added("NAS", "nas")).unwrap();
        store.add(added("Work", "office")).unwrap();
        let mut store = Store::open(path);
        assert_eq!(store.added, [added("NAS", "nas"), added("Work", "office")]);
        let all = all(&store.added, &[]);
        store.remove(&all[0]).unwrap();
        assert_eq!(store.added.len(), 1);
        std::fs::remove_dir_all(folder).unwrap();
    }
}

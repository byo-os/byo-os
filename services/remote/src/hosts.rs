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
    /// It stays the same, as places of files have it.
    pub id: String,
    pub name: String,
    /// `name@host`, or only the host
    pub address: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}

/// What we remember of a linked device, see `services/devices/CONNECTED.md`
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Known {
    /// That of the computer, which also stays the same if the device has another name
    pub id: String,
    pub device: String,
    /// The name to sign in with there, once it has told us
    #[serde(skip_serializing_if = "String::is_empty")]
    pub user: String,
    /// It belongs to someone else, and was added here by hand.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub added: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    computer: Vec<Added>,
    device: Vec<Known>,
}

/// A linked device that could be a computer here
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub is_own: bool,
}

/// Nobody has more devices than that. The oldest ones are forgotten.
const MOST_DEVICES: usize = 200;

#[derive(Debug, Clone, PartialEq)]
pub struct Computer {
    /// It is in places of files, names of processes and so on, so it only has small letters, digits and `-`.
    pub id: String,
    pub name: String,
    pub address: String,
    pub port: Option<u16>,
    /// Someone has added it here, so it can be removed here.
    pub is_added: bool,
    /// The ID of the linked device that it is, which needs no address, password or question about its key
    pub device: Option<String>,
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

fn free_id(first: &str, all: &[Computer], known: &[Known]) -> String {
    let others = (2..).map(|n| format!("{first}-{n}"));
    let mut ids = std::iter::once(first.to_owned()).chain(others);
    let is_free =
        |id: &String| all.iter().all(|c| c.id != *id) && known.iter().all(|k| k.id != *id);
    ids.find(is_free).unwrap_or_default()
}

/// All of them, each with an ID of its own. Those that were added come first. The IDs of linked devices are kept for them,
/// also while they aren't there.
fn all(added: &[Added], config: &[String], known: &[Known]) -> Vec<Computer> {
    let mut all: Vec<Computer> = Vec::new();
    let of_config = config.iter().map(|name| ("", &**name, &**name, None));
    let of_config = of_config.map(|c| (c, false));
    let added = added
        .iter()
        .map(|a| (&*a.id, &*a.name, &*a.address, a.port));
    for ((id, name, address, port), is_added) in added.map(|a| (a, true)).chain(of_config) {
        if !is_address(address) || all.iter().any(|c| c.address == address && c.port == port) {
            continue;
        }
        let name = if name.is_empty() { address } else { name };
        let first = match is_id(id) {
            true => id.to_owned(),
            false => id_of(name),
        };
        all.push(Computer {
            id: free_id(&first, &all, known),
            name: name.to_owned(),
            address: address.to_owned(),
            port,
            is_added,
            device: None,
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
                    // Those in there are linked devices, which are known already.
                    if path.ends_with(crate::terminals::FILE) {
                        continue;
                    }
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
    pub known: Vec<Known>,
}

impl Store {
    pub fn open(path: PathBuf) -> Self {
        let saved: Saved = match std::fs::read_to_string(&path) {
            Ok(content) => toml::from_str(&content).unwrap_or_else(|e| {
                // Someone may have changed it by hand. The next change would replace all that is in it.
                let old = path.with_extension("toml.broken");
                tracing::error!(
                    "can't read {}, so it is {} now: {e}",
                    path.display(),
                    old.display()
                );
                let _ = std::fs::rename(&path, old);
                Saved::default()
            }),
            Err(_) => Saved::default(),
        };
        let mut added = saved.computer;
        let mut known = saved.device;
        known.retain(|k| {
            let is_user = k.user.is_empty() || crate::keys::is_user(&k.user);
            is_id(&k.id) && crate::peers::is_device(&k.device) && is_user
        });
        // Those of older versions don't have one.
        for computer in all(&added, &[], &known) {
            let is_it = |a: &&mut Added| (&a.address, a.port) == (&computer.address, computer.port);
            if let Some(one) = added.iter_mut().find(is_it) {
                one.id = computer.id;
            }
        }
        Self { path, added, known }
    }

    /// All computers. A device that is new gets an ID, which is saved.
    pub fn all(&mut self, config: &[String], devices: &[Device]) -> Vec<Computer> {
        let mut all = all(&self.added, config, &self.known);
        let mut is_new = false;
        for device in devices {
            let known = self.known.iter().find(|k| k.device == device.id);
            if !device.is_own && known.is_none_or(|k| !k.added) {
                continue;
            }
            let id = match known {
                Some(known) => known.id.clone(),
                None => {
                    let id = free_id(&id_of(&device.name), &all, &self.known);
                    let known = Known {
                        id: id.clone(),
                        device: device.id.clone(),
                        ..Known::default()
                    };
                    self.remember(known);
                    is_new = true;
                    id
                }
            };
            // Only if someone has changed the file by hand
            if all.iter().any(|c| c.id == id) {
                continue;
            }
            all.push(Computer {
                id,
                name: device.name.clone(),
                address: crate::keys::host_of(&device.id),
                port: None,
                is_added: !device.is_own,
                device: Some(device.id.clone()),
            });
        }
        if is_new && let Err(e) = self.save() {
            tracing::error!("can't save the list of computers: {e}");
        }
        all
    }

    fn remember(&mut self, known: Known) {
        self.known.push(known);
        let over = self.known.len().saturating_sub(MOST_DEVICES);
        self.known.drain(..over);
    }

    pub fn user_of(&self, device: &str) -> Option<&str> {
        let known = self.known.iter().find(|k| k.device == device)?;
        (!known.user.is_empty()).then_some(&*known.user)
    }

    /// The device has told us who we are there.
    pub fn set_user(&mut self, device: &str, user: &str) -> io::Result<()> {
        match self.known.iter_mut().find(|k| k.device == device) {
            Some(known) if known.user != user => user.clone_into(&mut known.user),
            _ => return Ok(()),
        }
        self.save()
    }

    /// Have the device of someone else here, or no longer.
    pub fn set_added(
        &mut self,
        device: &Device,
        config: &[String],
        is_added: bool,
    ) -> io::Result<()> {
        match self.known.iter_mut().find(|k| k.device == device.id) {
            Some(known) => known.added = is_added,
            None => {
                let all = all(&self.added, config, &self.known);
                let known = Known {
                    id: free_id(&id_of(&device.name), &all, &self.known),
                    device: device.id.clone(),
                    user: String::new(),
                    added: is_added,
                };
                self.remember(known);
            }
        }
        self.save()
    }

    /// `config` has the others. None of them changes its ID because of this one.
    pub fn add(&mut self, mut new: Added, config: &[String]) -> io::Result<()> {
        let known = all(&self.added, config, &self.known);
        let same = known
            .iter()
            .find(|c| c.address == new.address && c.port == new.port);
        new.id = same.map_or_else(
            || {
                let name = match new.name.is_empty() {
                    true => &new.address,
                    false => &new.name,
                };
                free_id(&id_of(name), &known, &self.known)
            },
            |c| c.id.clone(),
        );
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
            device: self.known.clone(),
        };
        let content = toml::to_string(&saved).map_err(io::Error::other)?;
        byo_kit::files::store(&self.path, content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn added(name: &str, address: &str) -> Added {
        Added {
            id: String::new(),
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
        let all = all(&own, &config, &[]);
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
    fn ids_stay_the_same() {
        let folder = std::env::temp_dir().join(format!("byo-remote-ids-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("remote.toml");
        let old = "[[computer]]\nname = \"NAS\"\naddress = \"one\"\n";
        std::fs::write(&path, old).unwrap();
        let mut store = Store::open(path.clone());
        let config = ["office".to_owned()];
        store.add(added("NAS", "two"), &config).unwrap();
        store.add(added("Office", "three"), &config).unwrap();
        let ids = |store: &Store| -> Vec<String> {
            let all = all(&store.added, &config, &[]).into_iter();
            all.map(|c| format!("{}={}", c.id, c.address)).collect()
        };
        let all_ids = ["nas=one", "nas-2=two", "office-2=three", "office=office"];
        assert_eq!(ids(&store), all_ids);
        let first = all(&store.added, &config, &[]).remove(0);
        store.remove(&first).unwrap();
        assert_eq!(ids(&Store::open(path.clone())), all_ids[1..]);
        // What someone has written there isn't lost because of a mistake.
        std::fs::write(&path, "oops").unwrap();
        assert!(Store::open(path.clone()).added.is_empty());
        let kept = std::fs::read_to_string(folder.join("remote.toml.broken")).unwrap();
        assert_eq!(kept, "oops");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn linked_devices_keep_their_ids() {
        let folder = std::env::temp_dir().join(format!("byo-remote-linked-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let path = folder.join("remote.toml");
        let device = |id: &str, name: &str, is_own| Device {
            id: id.into(),
            name: name.into(),
            is_own,
        };
        let mut store = Store::open(path.clone());
        let laptop = device("d1", "Laptop", true);
        let theirs = device("d2", "Ben’s PC", false);
        let ids = |all: Vec<Computer>| -> Vec<String> {
            let one = |c: Computer| format!("{}={}", c.id, c.address);
            all.into_iter().map(one).collect()
        };
        let both = [laptop.clone(), theirs.clone()];
        assert_eq!(ids(store.all(&[], &both)), ["laptop=byo-d1"]);
        // One with the same name that comes later doesn't take its place, also while the device isn't there.
        let config = ["laptop".to_owned()];
        assert_eq!(ids(store.all(&config, &[])), ["laptop-2=laptop"]);
        let mut store = Store::open(path);
        let renamed = device("d1", "Old Laptop", true);
        assert_eq!(
            ids(store.all(&config, &[renamed])),
            ["laptop-2=laptop", "laptop=byo-d1"]
        );
        store.set_added(&theirs, &config, true).unwrap();
        assert_eq!(
            ids(store.all(&[], &both)),
            ["laptop=byo-d1", "ben-s-pc=byo-d2"]
        );
        store.set_user("d1", "ana").unwrap();
        assert_eq!(
            (store.user_of("d1"), store.user_of("d2")),
            (Some("ana"), None)
        );
        store.set_added(&theirs, &config, false).unwrap();
        assert_eq!(store.all(&[], &both).len(), 1);
        std::fs::remove_dir_all(folder).unwrap();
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
            "Include more.d/*.conf\nInclude config\nInclude \"../byo-os/ssh_config\"\n# Host no\nHost *\n  User ana\n\
             host=nas \"media\" !not *.x\n\tHostName 10.0.0.2\nMatch host other\n",
        );
        write("more.d/a.conf", "Host office\nHost nas\n");
        write("more.d/b.txt", "Host wrong\n");
        std::fs::create_dir_all(home.join("byo-os")).unwrap();
        std::fs::write(home.join("byo-os/ssh_config"), "Host laptop\n").unwrap();
        assert_eq!(of_config(&home), ["office", "nas", "media"]);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn what_was_added_stays() {
        let folder = std::env::temp_dir().join(format!("byo-remote-store-{}", std::process::id()));
        let path = folder.join("remote.toml");
        let mut store = Store::open(path.clone());
        store.add(added("Office", "office"), &[]).unwrap();
        store.add(added("NAS", "nas"), &[]).unwrap();
        store.add(added("Work", "office"), &[]).unwrap();
        let mut store = Store::open(path);
        let with_id = |id: &str, added: Added| Added {
            id: id.into(),
            ..added
        };
        // It keeps its ID with another name.
        let work = with_id("office", added("Work", "office"));
        assert_eq!(store.added, [with_id("nas", added("NAS", "nas")), work]);
        let all = all(&store.added, &[], &[]);
        store.remove(&all[0]).unwrap();
        assert_eq!(store.added.len(), 1);
        std::fs::remove_dir_all(folder).unwrap();
    }
}

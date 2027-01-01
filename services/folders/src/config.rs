//! Which folders are shared with whom, and which of others are kept here. It is a file that people can edit, and nothing is
//! in it before someone shares or keeps something.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::{fs, io};

use serde::{Deserialize, Serialize};

use crate::places;
use crate::sync::Which;
use byo_kit::tr;
use byo_transfer::door::{Peer, is_id, lock, new_id};
use byo_transfer::names::{clean, is_possible};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum May {
    /// For someone in a group that may do more
    #[default]
    Nothing,
    View,
    /// Also put new things into it
    Add,
    /// Also change and delete what is there
    Change,
}

impl May {
    pub fn word(self) -> &'static str {
        match self {
            Self::Nothing => "nothing",
            Self::View => "view",
            Self::Add => "add",
            Self::Change => "change",
        }
    }

    pub fn of(word: &str) -> Option<Self> {
        let all = [Self::Nothing, Self::View, Self::Add, Self::Change];
        all.into_iter().find(|m| m.word() == word)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct With {
    /// `own`, `group:<id>`, `group:<id>/child`, `person:<id>` or `device:<id>`
    pub to: String,
    pub may: May,
}

/// A folder of this device that others are members of
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Folder {
    pub id: String,
    /// What others see it as
    pub name: String,
    pub path: PathBuf,
    /// Nothing is synchronized for now.
    #[serde(skip_serializing_if = "is_false")]
    pub paused: bool,
    /// Also synchronize repositories of Git and so on
    #[serde(skip_serializing_if = "is_false")]
    pub repositories: bool,
    /// Devices of others that keep an encrypted copy
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub stored: Vec<String>,
    pub with: Vec<With>,
}

/// A folder of another device that has a copy here
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Kept {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    /// The device that shares it
    pub from: String,
    /// It is one's own device.
    pub own: bool,
    /// What the other device allows, as far as is known
    pub may: May,
    /// Which of its Syncthings has it
    #[serde(skip_serializing_if = "Option::is_none")]
    pub which: Option<Which>,
    #[serde(skip_serializing_if = "is_false")]
    pub paused: bool,
}

/// An encrypted copy for someone else
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Hosted {
    pub id: String,
    /// The device that it is for, and whose that is
    pub from: String,
    pub name: String,
    pub path: PathBuf,
    /// In bytes
    pub quota: u64,
    /// It has reached that.
    #[serde(skip_serializing_if = "is_false")]
    pub is_full: bool,
    /// The ID of the Syncthing that it is from
    pub owner: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct All {
    #[serde(rename = "folder", skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<Folder>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<Kept>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hosted: Vec<Hosted>,
}

fn is_false(value: &bool) -> bool {
    !value
}

/// The groups that each person is in now, with their role if the group has roles. This comes from `byo-devices` and not from
/// the connection, so that access ends as soon as someone isn't a member any more.
pub type Groups = HashMap<String, Vec<(String, String)>>;

/// The closest rule counts: that for the device, the person, their role in a group, or the group. Between equals, the
/// stricter one does.
fn may(with: &[With], peer: &Peer, groups: &Groups) -> May {
    let of = |to: &str| with.iter().filter(|w| w.to == to).map(|w| w.may).min();
    if !peer.device.is_empty()
        && let Some(may) = of(&format!("device:{}", peer.device))
    {
        return may;
    }
    if peer.own {
        return of("own").unwrap_or_default();
    }
    if peer.person.is_empty() {
        return May::Nothing;
    }
    let theirs = groups.get(&peer.person).map_or(&[][..], |g| g);
    let role = |(group, role): &(String, String)| of(&format!("group:{group}/{role}"));
    let group = |(group, _): &(String, String)| of(&format!("group:{group}"));
    of(&format!("person:{}", peer.person))
        .or_else(|| theirs.iter().filter_map(role).min())
        .or_else(|| theirs.iter().filter_map(group).min())
        .unwrap_or_default()
}

pub fn is_whom(to: &str) -> bool {
    let is_id = |id: &str| {
        let is_fine = |b: u8| b.is_ascii_alphanumeric() || b"-_.".contains(&b);
        (1..=100).contains(&id.len()) && id.bytes().all(is_fine)
    };
    match to.split_once(':') {
        None => to == "own",
        Some(("group", group)) => match group.split_once('/') {
            Some((group, role)) => is_id(group) && is_id(role),
            None => is_id(group),
        },
        Some((kind, id)) => matches!(kind, "person" | "device") && is_id(id),
    }
}

type Listener = Box<dyn Fn() -> bool + Send>;

pub struct Folders {
    path: PathBuf,
    home: PathBuf,
    all: Mutex<All>,
    groups: Mutex<Groups>,
    /// Called when something is different, until they return `false`
    listeners: Mutex<Vec<Listener>>,
}

impl Folders {
    pub fn open(path: PathBuf, home: PathBuf) -> Self {
        let new = Self {
            path,
            home,
            all: Mutex::default(),
            groups: Mutex::default(),
            listeners: Mutex::default(),
        };
        new.read_again();
        new
    }

    /// The file may be another one. If it can't be read, nothing is shared, as it could have said so.
    pub fn read_again(&self) {
        let text = match fs::read_to_string(&self.path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            Err(e) => {
                tracing::warn!("can't read {}: {e}", self.path.display());
                String::new()
            }
            Ok(text) => text,
        };
        let mut all = toml::from_str::<All>(&text).unwrap_or_else(|e| {
            let path = self.path.display();
            tracing::warn!("nothing is shared, as {path} has a mistake: {e}");
            All::default()
        });
        let mut names: Vec<String> = Vec::new();
        all.folders.retain(|f| {
            let name = f.name.to_lowercase();
            let is_new = !names.contains(&name);
            names.push(name);
            is_new && is_id(&f.id) && is_possible(&f.name) && clean(&f.name) == f.name
        });
        all.kept.retain(|k| is_id(&k.id));
        all.hosted.retain(|h| is_id(&h.id));
        let mut known = lock(&self.all);
        if *known != all {
            *known = all;
            drop(known);
            self.tell();
        }
    }

    fn tell(&self) {
        lock(&self.listeners).retain(|l| l());
    }

    pub fn listen(&self, listener: impl Fn() -> bool + Send + 'static) {
        lock(&self.listeners).push(Box::new(listener));
    }

    pub fn all(&self) -> All {
        lock(&self.all).clone()
    }

    /// What someone may open, and what they may do there
    pub fn of(&self, peer: &Peer) -> Vec<(Folder, May)> {
        let all = self.all().folders.into_iter();
        let groups = lock(&self.groups);
        let all = all.map(|f| (may(&f.with, peer, &groups), f));
        all.filter(|(may, _)| *may > May::Nothing)
            .map(|(may, f)| (f, may))
            .collect()
    }

    /// Someone has joined or left a group, or has another role in it.
    pub fn set_groups(&self, new: Groups) {
        let mut groups = lock(&self.groups);
        if *groups != new {
            *groups = new;
            drop(groups);
            self.tell();
        }
    }

    /// The folder without links, if it is still one that can be shared
    pub fn root(&self, path: &Path) -> Option<PathBuf> {
        places::check(path, &self.home).ok()
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    /// Change the file. Nothing is different if it can't be written.
    pub fn change(&self, f: impl FnOnce(&mut All)) -> Result<(), String> {
        let mut all = lock(&self.all);
        let mut new = all.clone();
        f(&mut new);
        let failed = |e: String| tr!("The list of folders can’t be saved: {error}.", error = e);
        let text = toml::to_string(&new).map_err(|e| failed(e.to_string()))?;
        byo_kit::files::store(&self.path, text).map_err(|e| failed(e.to_string()))?;
        *all = new;
        drop(all);
        self.tell();
        Ok(())
    }

    /// A new copy can't be in another synchronized folder, or around one, as each would get the files of the other.
    pub fn check_new(&self, path: &Path) -> Result<PathBuf, String> {
        let path = places::check(path, &self.home)?;
        let all = self.all();
        let folders = all.folders.iter().map(|f| &f.path);
        let copies = all.kept.iter().map(|k| &k.path);
        let hosted = all.hosted.iter().map(|h| &h.path);
        for other in folders.chain(copies).chain(hosted) {
            if path != *other && (path.starts_with(other) || other.starts_with(&path)) {
                let name = other.file_name().unwrap_or_default().to_string_lossy();
                return Err(tr!(
                    "This folder overlaps with “{folder}”.",
                    folder = clean(&name)
                ));
            }
        }
        places::check_not_synchronized(&path)?;
        // Another Syncthing than ours has this one. Ours takes that away with it.
        let is_known = all.folders.iter().any(|f| f.path == path);
        let is_known = is_known || all.kept.iter().any(|k| k.path == path);
        if !is_known && path.join(".stfolder").exists() {
            return Err(tr!("Another service already synchronizes this folder.").into());
        }
        Ok(path)
    }

    /// Share a folder, or change with whom it is shared. Returns its ID.
    pub fn share(&self, path: &Path, name: Option<&str>, with: With) -> Result<String, String> {
        if !is_whom(&with.to) {
            return Err(tr!("Nobody is known by that name.").into());
        }
        let path = self.check_new(path)?;
        if self.all().kept.iter().any(|k| k.path == path) {
            return Err(
                tr!("This is a copy of a folder of another device. Share the original.").into(),
            );
        }
        let known = self.all().folders.into_iter().find(|f| f.path == path);
        let id = known.as_ref().map_or_else(new_id, |f| f.id.clone());
        let name = name.map(clean).filter(|n| is_possible(n));
        let own = path.file_name().unwrap_or_default().to_string_lossy();
        let first = name.clone().unwrap_or_else(|| clean(&own));
        self.change(|all| {
            let all = &mut all.folders;
            let taken: Vec<String> = all
                .iter()
                .filter(|f| f.path != path)
                .map(|f| f.name.to_lowercase())
                .collect();
            let mut free = first.clone();
            for number in 2.. {
                if !taken.contains(&free.to_lowercase()) {
                    break;
                }
                free = format!("{first} {number}");
            }
            let at = match all.iter().position(|f| f.path == path) {
                Some(at) => at,
                None => {
                    all.push(Folder {
                        id: id.clone(),
                        name: free.clone(),
                        path,
                        ..Folder::default()
                    });
                    all.len() - 1
                }
            };
            let folder = &mut all[at];
            if name.is_some() {
                folder.name = free;
            }
            folder.with.retain(|w| w.to != with.to);
            folder.with.push(with);
        })?;
        Ok(id)
    }

    /// Stop sharing a folder with someone, or with everyone.
    pub fn unshare(&self, id: &str, to: Option<&str>) -> Result<(), String> {
        self.change(|all| {
            let all = &mut all.folders;
            for folder in all.iter_mut().filter(|f| f.id == id) {
                folder.with.retain(|w| to.is_some_and(|to| to != w.to));
            }
            all.retain(|f| f.id != id || !f.with.is_empty());
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Folder as Temporary;

    fn peer(device: &str, person: &str) -> Peer {
        Peer {
            device: device.into(),
            person: person.into(),
            own: person == "me",
            ..Peer::default()
        }
    }

    fn groups(all: &[(&str, &str, &str)]) -> Groups {
        let mut groups = Groups::new();
        for (person, group, role) in all {
            let theirs = groups.entry((*person).to_owned()).or_default();
            theirs.push(((*group).to_owned(), (*role).to_owned()));
        }
        groups
    }

    #[test]
    fn the_closest_rule() {
        let rule = |to: &str, may| With { to: to.into(), may };
        let with = [
            rule("group:friends", May::View),
            rule("group:home", May::Change),
            rule("group:home/child", May::Add),
            rule("person:ana", May::Change),
            rule("device:phone", May::Nothing),
            rule("own", May::Add),
        ];
        let all = groups(&[
            ("ana", "friends", ""),
            ("ben", "friends", ""),
            ("cleo", "home", "child"),
            ("dan", "home", "adult"),
            ("dan", "friends", ""),
        ]);
        let of = |device, person| may(&with, &peer(device, person), &all);
        assert_eq!(of("a", "ben"), May::View);
        assert_eq!(of("a", "ana"), May::Change);
        assert_eq!(of("phone", "ana"), May::Nothing);
        assert_eq!(of("a", "me"), May::Add);
        assert_eq!(of("a", "cleo"), May::Add);
        // In two groups, the stricter one counts.
        assert_eq!(of("a", "dan"), May::View);
        assert_eq!(of("a", "eve"), May::Nothing);
        assert_eq!(of("", ""), May::Nothing);
        // What the connection says about groups isn't enough, as it could be from before someone has left.
        let old = Peer {
            group: "friends".into(),
            ..peer("a", "eve")
        };
        assert_eq!(may(&with, &old, &all), May::Nothing);
        let twice = [
            rule("person:ana", May::Change),
            rule("person:ana", May::View),
        ];
        assert_eq!(may(&twice, &peer("a", "ana"), &all), May::View);
        for fine in [
            "own",
            "person:p1",
            "group:g1",
            "group:g1/child",
            "device:d1",
        ] {
            assert!(is_whom(fine), "{fine}");
        }
        for wrong in [
            "",
            "all",
            "person:",
            "group:/child",
            "group:a/",
            "device:a/b",
            "x:y",
        ] {
            assert!(!is_whom(wrong), "{wrong}");
        }
    }

    #[test]
    fn sharing() {
        let folder = Temporary::new("shares");
        let home = folder.at("home");
        for name in ["Photos", "work/photos", ".ssh"] {
            fs::create_dir_all(home.join(name)).unwrap();
        }
        let file = folder.at("folders.toml");
        let shares = Folders::open(file.clone(), home.clone());
        let (sender, heard) = std::sync::mpsc::channel();
        shares.set_groups(groups(&[
            ("ana", "friends", ""),
            ("ben", "family", "adult"),
        ]));
        shares.listen(move || sender.send(()).is_ok());
        let with = |to: &str, may| With { to: to.into(), may };
        let family = with("group:family", May::View);
        let id = shares
            .share(&home.join("Photos"), None, family.clone())
            .unwrap();
        assert!(heard.try_recv().is_ok());
        assert!(
            shares
                .share(&home.join(".ssh"), None, family.clone())
                .is_err()
        );
        assert!(shares.share(&home, None, family.clone()).is_err());
        assert!(
            shares
                .share(&home.join("Photos"), None, with("all", May::View))
                .is_err()
        );
        shares
            .share(&home.join("work/photos"), None, family)
            .unwrap();
        let again = shares.share(&home.join("Photos"), None, with("person:ana", May::Add));
        assert_eq!(again.as_ref(), Ok(&id));
        let names: Vec<_> = shares.all().folders.into_iter().map(|f| f.name).collect();
        assert_eq!(names, ["Photos", "photos 2"]);
        // It is the same after a restart.
        let shares = Folders::open(file.clone(), home);
        let count = |person: &str| shares.of(&peer("a", person)).len();
        assert_eq!((count("ana"), count("ben")), (1, 0));
        shares.set_groups(groups(&[("ben", "family", "adult")]));
        assert_eq!(count("ben"), 2);
        shares.set_groups(Groups::new());
        assert_eq!(count("ben"), 0);
        shares.set_groups(groups(&[("ben", "family", "child")]));
        shares.unshare(&id, Some("group:family")).unwrap();
        assert_eq!(count("ben"), 1);
        shares.unshare(&id, None).unwrap();
        assert_eq!(count("ana"), 0);
        // Nothing is shared if nobody knows what was meant.
        fs::write(&file, "[[folder]\nname=").unwrap();
        shares.read_again();
        assert!(shares.all() == All::default());
    }
}

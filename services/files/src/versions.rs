//! What `byo-versions` knows about files: which are different from the last commit, and on which branch they are.
//! It is asked about folders that are shown, and never waited for.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use byo::Prop;
use byo_kit::out::{SharedOut, val};
use byo_kit::props::get;

/// What it makes
pub const KINDS: [&str; 2] = ["versions", "repository"];

/// What a file has for each state: a letter, and its color
const BADGES: [(&str, &str, &str); 7] = [
    ("modified", "M", "text-warning"),
    ("added", "A", "text-success"),
    ("untracked", "U", "text-success"),
    ("renamed", "R", "text-success"),
    ("deleted", "D", "text-danger"),
    ("conflict", "!", "text-danger"),
    // Something in a folder is different.
    ("changed", "•", "text-warning"),
];

#[derive(Default)]
struct Repository {
    path: PathBuf,
    /// Its branch, and how far that is from what the server has
    branch: Option<String>,
    version: String,
}

struct Shown {
    /// The object that says that someone looks at it
    id: String,
    repository: Option<String>,
    states: HashMap<String, String>,
    /// It has to be asked about, again or for the first time.
    is_due: bool,
    is_asked: bool,
}

#[derive(Default)]
pub struct Versions {
    /// The object that answers
    all: Option<String>,
    repositories: HashMap<String, Repository>,
    shown: BTreeMap<PathBuf, Shown>,
    asked: HashMap<u64, PathBuf>,
    next: u64,
    /// Once there was a repository, all rows have a place for a badge, as they are used for other files later.
    pub is_used: bool,
}

impl Versions {
    /// Something that `byo-versions` has made is there, or is different.
    pub fn observe(&mut self, kind: &str, id: &str, props: &[Prop], is_patch: bool) {
        if kind == "versions" {
            self.all = Some(id.to_owned());
            self.shown.values_mut().for_each(|s| s.is_due = true);
            return;
        }
        self.is_used = true;
        let is_new = !self.repositories.contains_key(id);
        let one = self.repositories.entry(id.to_owned()).or_default();
        let before = one.version.clone();
        if !is_patch {
            *one = Repository::default();
        }
        if let Some(path) = get(props, "path") {
            one.path = path.into();
        }
        if let Some(version) = get(props, "version") {
            version.clone_into(&mut one.version);
        }
        if let Some(branch) = get(props, "branch") {
            let count = |name: &str, sign: &str| {
                let count = get(props, name).filter(|c| *c != "0");
                count.map(|c| format!(" {sign}{c}")).unwrap_or_default()
            };
            let branch = byo_kit::page::shorten(branch, 30);
            let far = [count("ahead", "↑"), count("behind", "↓")].concat();
            one.branch = Some(format!("{branch}{far}")).filter(|b| !b.is_empty());
        }
        let is_other = one.version != before;
        for shown in self.shown.values_mut() {
            let is_in = match &shown.repository {
                Some(repository) => repository == id && is_other,
                // It may have been made just now.
                None => is_new,
            };
            // What comes after this knows about it.
            shown.is_due |= is_in && !shown.is_asked;
        }
    }

    /// Returns what has no badge any more.
    pub fn forget(&mut self, kind: &str, id: &str) -> HashSet<PathBuf> {
        let is_all = kind == "versions";
        if is_all {
            self.all = None;
            self.asked.clear();
            self.repositories.clear();
        } else {
            self.repositories.remove(id);
        }
        let mut gone = HashSet::new();
        for (folder, shown) in &mut self.shown {
            if is_all || shown.repository.as_deref() == Some(id) {
                shown.repository = None;
                shown.is_asked &= !is_all;
                gone.extend(shown.states.drain().map(|(name, _)| folder.join(name)));
            }
        }
        gone
    }

    /// What is in a folder is different. If it is in a repository, `byo-versions` says that itself.
    pub fn changed(&mut self, folder: &Path) {
        if let Some(shown) = self.shown.get_mut(folder) {
            shown.is_due |= shown.repository.is_none() && !shown.is_asked;
        }
    }

    /// These folders are shown now. Ask about those that nothing is known about.
    pub fn show(&mut self, folders: BTreeSet<PathBuf>, out: &SharedOut) {
        let Some(all) = &self.all else { return };
        let gone: Vec<PathBuf> = self
            .shown
            .keys()
            .filter(|f| !folders.contains(*f))
            .cloned()
            .collect();
        for folder in gone {
            if let Some(shown) = self.shown.remove(&folder) {
                out.batch(|em| em.destroy("version-viewer", &shown.id));
            }
        }
        for folder in folders {
            let shown = self.shown.entry(folder).or_insert_with_key(|folder| {
                self.next += 1;
                let id = format!("versions{}", self.next);
                let path = [val("path", folder.to_string_lossy())];
                out.batch(|em| em.upsert("version-viewer", &id, &path));
                // Most likely. So the branch stays while someone goes from folder to folder.
                let around = self.repositories.iter();
                let around = around.filter(|(_, r)| folder.starts_with(&r.path));
                let nearest = around.max_by_key(|(_, r)| r.path.as_os_str().len());
                Shown {
                    id,
                    repository: nearest.map(|(id, _)| id.clone()),
                    states: HashMap::new(),
                    is_due: true,
                    is_asked: false,
                }
            });
            shown.is_asked |= shown.is_due;
        }
        for (folder, shown) in &mut self.shown {
            if std::mem::take(&mut shown.is_due) {
                self.next += 1;
                let seq = self.next;
                let path = [val("path", folder.to_string_lossy())];
                out.batch(|em| em.request("file-states", seq, all, &path));
                self.asked.insert(seq, folder.clone());
            }
        }
    }

    /// Returns the files whose badges are others now.
    pub fn answered(&mut self, seq: u64, props: &[Prop]) -> HashSet<PathBuf> {
        let Some(folder) = self.asked.remove(&seq) else {
            return HashSet::new();
        };
        let Some(shown) = self.shown.get_mut(&folder) else {
            return HashSet::new();
        };
        shown.is_asked = false;
        shown.repository = get(props, "repository").map(|id| {
            // It is said as its owner calls it.
            let owner = self.all.as_deref().and_then(|a| a.split_once(':'));
            match (id.contains(':'), owner) {
                (false, Some((owner, _))) => format!("{owner}:{id}"),
                _ => id.to_owned(),
            }
        });
        let list = |name: &str| get(props, name).unwrap_or_default().lines();
        let new = list("names").zip(list("states"));
        let new = new.map(|(name, state)| (name.to_owned(), state.to_owned()));
        let old = std::mem::replace(&mut shown.states, new.collect());
        let names = old.keys().chain(shown.states.keys());
        let others = names.filter(|n| old.get(*n) != shown.states.get(*n));
        others.map(|n| folder.join(n)).collect()
    }

    fn state(&self, path: &Path) -> Option<&str> {
        let name = path.file_name()?.to_str()?;
        let shown = self.shown.get(path.parent()?)?;
        shown.states.get(name).map(|s| &**s)
    }

    /// The letter that a file has next to its name, and its color
    pub fn badge(&self, path: &Path) -> Option<(&'static str, &'static str)> {
        let state = self.state(path)?;
        let badge = BADGES.iter().find(|(name, ..)| *name == state)?;
        Some((badge.1, badge.2))
    }

    pub fn branch(&self, folder: &Path) -> Option<&str> {
        let id = self.shown.get(folder)?.repository.as_ref()?;
        self.repositories.get(id)?.branch.as_deref()
    }

    pub fn is_in_repository(&self, folder: &Path) -> bool {
        let shown = self.shown.get(folder);
        shown.is_some_and(|s| s.repository.is_some())
    }

    /// Whether there can be older versions of a file
    pub fn has_versions(&self, file: &Path) -> bool {
        file.parent().is_some_and(|f| self.is_in_repository(f))
            && !matches!(self.state(file), Some("untracked" | "added"))
    }

    /// Open the window for the versions of a file, or the changes in a folder.
    pub fn open(&self, path: &Path, seat: &str, out: &SharedOut) {
        let Some(all) = &self.all else { return };
        let mut props = vec![val("path", path.to_string_lossy())];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        out.batch(|em| em.message("show", all, &props));
    }
}

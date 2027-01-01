//! What the page knows, from the objects of others. All names in them can come from other devices.

use byo::tree::ObjectTree;
use byo_kit::objects::{Object, is, text};
use byo_kit::page::cut;
use byo_kit::tr;

/// What the page looks at
pub const TYPES: [&str; 6] = [
    "folders",
    "shared-folder",
    "web-link",
    "linked-device",
    "linked-person",
    "linked-group",
];

/// How many of each are shown
const MOST: usize = 300;
const LONGEST: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Mine,
    Afar,
    Kept,
    Hosted,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Folder {
    /// Without the name of the program
    pub id: String,
    pub kind: Kind,
    pub name: String,
    /// Where Files finds it
    pub place: String,
    /// Members, and what they may do
    pub with: Vec<(String, String)>,
    pub device: String,
    pub may: String,
    pub state: String,
    pub text: String,
    pub is_keepable: bool,
    pub is_paused: bool,
    pub has_repositories: bool,
    pub is_large: bool,
    pub conflicts: usize,
    pub left_out: usize,
    /// Devices with an encrypted copy
    pub stored: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub id: String,
    pub name: String,
    pub is_ask: bool,
    pub state: String,
    pub text: String,
    pub got: usize,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Known {
    pub id: String,
    pub name: String,
    /// Of devices: one's own
    pub is_own: bool,
    /// Of groups
    pub is_family: bool,
}

#[derive(Debug, Default, PartialEq)]
pub struct Model {
    /// Whether `byo-folders` runs
    pub is_there: bool,
    pub folders: Vec<Folder>,
    pub links: Vec<Link>,
    pub devices: Vec<Known>,
    pub people: Vec<Known>,
    pub groups: Vec<Known>,
}

pub fn id_of(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or_default()
}

/// One line that isn't too long
pub fn clean(text: &str) -> String {
    let text: String = text.chars().take(4 * LONGEST).collect();
    let words: Vec<&str> = text
        .split(|c: char| c.is_control() || c.is_whitespace())
        .collect();
    let words: Vec<&str> = words.into_iter().filter(|w| !w.is_empty()).collect();
    cut(&words.join(" "), LONGEST)
}

fn count(object: &Object, name: &str) -> usize {
    text(object, name).parse().unwrap_or(0)
}

/// Objects of a type that this program has made. Any app can make some of these types.
fn all<'a>(tree: &'a ObjectTree, kind: &str, by: &str) -> Vec<(&'a str, &'a Object)> {
    let all = tree.objects_of_type(kind).into_iter();
    let ours = all.filter_map(|o| match o.id.split_once(':') {
        Some((program, id)) if program == by => Some((id, o)),
        _ => None,
    });
    ours.take(MOST).collect()
}

fn folder(id: &str, object: &Object) -> Option<Folder> {
    let kind = match text(object, "kind") {
        "mine" => Kind::Mine,
        "afar" => Kind::Afar,
        "kept" => Kind::Kept,
        "hosted" => Kind::Hosted,
        _ => return None,
    };
    let place = match text(object, "path") {
        "" => text(object, "place"),
        path => path,
    };
    let with = text(object, "with").lines().take(MOST);
    let with = with.filter_map(|l| l.rsplit_once('='));
    Some(Folder {
        id: id.to_owned(),
        kind,
        name: clean(text(object, "name")),
        place: place.to_owned(),
        with: with
            .map(|(to, may)| (to.to_owned(), may.to_owned()))
            .collect(),
        device: id_of(text(object, "device")).to_owned(),
        may: text(object, "may").to_owned(),
        state: text(object, "state").to_owned(),
        text: clean(text(object, "text")),
        is_keepable: is(object, "keepable"),
        is_paused: is(object, "paused"),
        has_repositories: is(object, "repositories"),
        is_large: is(object, "large"),
        conflicts: count(object, "conflicts"),
        left_out: count(object, "left-out"),
        stored: text(object, "stored")
            .lines()
            .take(MOST)
            .map(str::to_owned)
            .collect(),
    })
}

impl Model {
    pub fn read(tree: &ObjectTree) -> Self {
        let named = |id: &str, object: &Object| Known {
            id: id.to_owned(),
            name: clean(text(object, "name")),
            is_own: is(object, "own"),
            is_family: text(object, "kind") == "family",
        };
        let mut folders: Vec<_> = all(tree, "shared-folder", "folders")
            .into_iter()
            .filter_map(|(id, o)| folder(id, o))
            .collect();
        folders.sort_by_cached_key(|f| (f.name.to_lowercase(), f.id.clone()));
        let links = all(tree, "web-link", "transfer")
            .into_iter()
            .map(|(id, o)| Link {
                id: id.to_owned(),
                name: clean(text(o, "name")),
                is_ask: text(o, "kind") == "ask",
                state: text(o, "state").to_owned(),
                text: clean(text(o, "text")),
                got: count(o, "got"),
            });
        let devices = all(tree, "linked-device", "devices").into_iter();
        let people = all(tree, "linked-person", "devices").into_iter();
        let groups = all(tree, "linked-group", "devices").into_iter();
        let is_joined = |o: &Object| !is(o, "shared") || text(o, "state") == "member";
        Self {
            is_there: tree
                .objects_of_type("folders")
                .iter()
                .any(|o| o.id == "folders:folders"),
            folders,
            links: links.collect(),
            devices: devices
                .filter(|(_, o)| !is(o, "this"))
                .map(|(id, o)| named(id, o))
                .collect(),
            people: people
                .filter(|(_, o)| text(o, "state") == "accepted")
                .map(|(id, o)| named(id, o))
                .collect(),
            groups: groups
                .filter(|(_, o)| is_joined(o))
                .map(|(id, o)| named(id, o))
                .collect(),
        }
    }

    pub fn folder(&self, id: &str) -> Option<&Folder> {
        self.folders.iter().find(|f| f.id == id)
    }

    pub fn device(&self, id: &str) -> &str {
        let found = self.devices.iter().find(|d| d.id == id);
        found.map_or(tr!("A removed device"), |d| &*d.name)
    }

    /// What a member is called, such as `person:k3…` or `group:family/child`
    pub fn member(&self, to: &str) -> String {
        let name = |all: &[Known], id: &str| {
            let found = all.iter().find(|k| k.id == id).map(|k| k.name.clone());
            found.filter(|n| !n.is_empty())
        };
        let known = match to.split_once(':') {
            None if to == "own" => Some(tr!("Your devices").to_owned()),
            Some(("person", id)) => name(&self.people, id),
            Some(("device", id)) => name(&self.devices, id),
            Some(("group", id)) => match id.split_once('/') {
                Some((id, role)) => name(&self.groups, id).map(|group| only(&group, role)),
                None => name(&self.groups, id),
            },
            _ => None,
        };
        known.unwrap_or_else(|| tr!("No longer connected").to_owned())
    }

    /// With whom a folder could be shared, without those who have it already
    pub fn others(&self, with: &[(String, String)]) -> Vec<(String, String)> {
        let mut all = vec!["own".to_owned()];
        all.extend(self.people.iter().map(|p| format!("person:{}", p.id)));
        for group in &self.groups {
            all.push(format!("group:{}", group.id));
            if group.is_family {
                all.push(format!("group:{}/child", group.id));
            }
        }
        all.extend(self.devices.iter().map(|d| format!("device:{}", d.id)));
        all.retain(|to| with.iter().all(|(w, _)| w != to));
        let named = all.into_iter().map(|to| (self.member(&to), to));
        named.map(|(name, to)| (to, name)).collect()
    }
}

/// Those that `CONNECTED.md` has. Anyone can write another one into the file.
fn only(group: &str, role: &str) -> String {
    match role {
        "child" => tr!("{group} (children)", group),
        "adult" => tr!("{group} (adults)", group),
        "organizer" => tr!("{group} (organizers)", group),
        "administrator" => tr!("{group} (administrators)", group),
        "member" => tr!("{group} (members)", group),
        other => format!("{group} ({})", clean(other)),
    }
}

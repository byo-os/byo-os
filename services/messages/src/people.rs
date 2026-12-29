//! Who there is to write with, as `byo-devices` says it: devices, people, and who is in which group.

use std::collections::{BTreeMap, BTreeSet};

use byo::tree::ObjectTree;
use byo_kit::objects::{Object, is, text};

use crate::id::{is_name, line};
use crate::wire::Place;

/// All that is observed, also the letters that have come from them
pub const TYPES: [&str; 6] = [
    "link-account",
    "linked-device",
    "linked-person",
    "linked-group",
    "group-member",
    "mail-item",
];

/// How many of each are looked at. Nobody has that many.
const MOST: usize = 5000;
const LONGEST: usize = 80;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Device {
    pub name: String,
    /// Nothing for our own
    pub person: String,
    pub is_own: bool,
    pub is_this: bool,
    pub is_online: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Person {
    pub name: String,
    pub is_accepted: bool,
    pub is_blocked: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Group {
    pub name: String,
    /// All others who are in it, by ID, with their names
    pub members: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Roster {
    pub is_ready: bool,
    pub devices: BTreeMap<String, Device>,
    pub people: BTreeMap<String, Person>,
    /// Only shared ones that we are in
    pub groups: BTreeMap<String, Group>,
}

fn local(id: &str) -> String {
    id.rsplit(':').next().unwrap_or_default().to_owned()
}

/// A flag, which can also be written as `name=true`
fn is_on(object: &Object, name: &str) -> bool {
    is(object, name) && !matches!(text(object, name), "false" | "no" | "0")
}

fn named(object: &Object, otherwise: &str) -> String {
    let name = line(text(object, "name"), LONGEST);
    match name.is_empty() {
        true => otherwise.to_owned(),
        false => name,
    }
}

impl Roster {
    pub fn read(tree: &ObjectTree) -> Self {
        let all = |kind: &str| {
            let all = tree.objects_of_type(kind).into_iter().take(MOST);
            let all = all.map(|o| (local(&o.id), o));
            all.filter(|(id, _)| is_name(id)).collect::<Vec<_>>()
        };
        let mut roster = Self {
            is_ready: all("link-account")
                .iter()
                .any(|(_, o)| text(o, "state") == "ready"),
            ..Self::default()
        };
        for (id, object) in all("linked-device") {
            let is_own = is_on(object, "own") || is_on(object, "this");
            let person = local(text(object, "person"));
            // One that belongs to nobody gets nothing, nor does one that came in to the account without another device,
            // until someone has said that it is theirs.
            if !is_own && !is_name(&person) || is_own && is_on(object, "unconfirmed") {
                continue;
            }
            let device = Device {
                name: named(object, "Unnamed Device"),
                person: if is_own { String::new() } else { person },
                is_own,
                is_this: is_on(object, "this"),
                is_online: text(object, "state") == "online",
            };
            roster.devices.insert(id, device);
        }
        for (id, object) in all("linked-person") {
            let person = Person {
                name: named(object, "Unnamed Person"),
                is_accepted: text(object, "state") == "accepted",
                is_blocked: text(object, "state") == "blocked",
            };
            roster.people.insert(id, person);
        }
        for (id, object) in all("linked-group") {
            if is_on(object, "shared") && text(object, "state") == "member" {
                let name = named(object, "Unnamed Group");
                let members = BTreeMap::new();
                roster.groups.insert(id, Group { name, members });
            }
        }
        for (_, object) in all("group-member") {
            let person = local(text(object, "person"));
            let is_in = text(object, "state") == "member" && !is_on(object, "own");
            let group = roster.groups.get_mut(&local(text(object, "group")));
            if let Some(group) = group
                && is_in
                && is_name(&person)
            {
                let name = match roster.people.get(&person) {
                    Some(known) => known.name.clone(),
                    None => named(object, "Unnamed Person"),
                };
                group.members.insert(person, name);
            }
        }
        roster
    }

    pub fn this(&self) -> Option<&str> {
        let mut all = self.devices.iter();
        all.find(|(_, d)| d.is_this).map(|(id, _)| id.as_str())
    }

    pub fn own_others(&self) -> impl Iterator<Item = &str> {
        let own = self.devices.iter().filter(|(_, d)| d.is_own && !d.is_this);
        own.map(|(id, _)| id.as_str())
    }

    /// The devices of a person, or our other ones if that is nothing
    pub fn devices_of(&self, person: &str) -> Vec<&str> {
        let is_theirs = |d: &Device| d.person == person && d.is_own == person.is_empty();
        let all = self
            .devices
            .iter()
            .filter(|(_, d)| is_theirs(d) && !d.is_this);
        all.map(|(id, _)| id.as_str()).collect()
    }

    pub fn is_blocked(&self, person: &str) -> bool {
        self.people.get(person).is_some_and(|p| p.is_blocked)
    }

    /// All others who are in a conversation right now, whoever is blocked
    pub fn members(&self, talk: &str) -> BTreeSet<String> {
        match Place::of(talk) {
            Some(Place::Group(id)) => {
                let group = self.groups.get(&id);
                group
                    .into_iter()
                    .flat_map(|g| g.members.keys().cloned())
                    .collect()
            }
            Some(Place::With(id)) if self.people.get(&id).is_some_and(|p| p.is_accepted) => {
                BTreeSet::from([id])
            }
            _ => BTreeSet::new(),
        }
    }

    /// Who gets what is written there now
    pub fn audience(&self, talk: &str) -> BTreeSet<String> {
        let mut all = self.members(talk);
        all.retain(|p| !self.is_blocked(p));
        all
    }

    pub fn name(&self, person: &str) -> String {
        if let Some(person) = self.people.get(person) {
            return person.name.clone();
        }
        let groups = self.groups.values();
        let name = groups.filter_map(|g| g.members.get(person)).next();
        name.map_or_else(|| "Former Member".to_owned(), String::clone)
    }

    pub fn device_name(&self, device: &str) -> String {
        let device = self.devices.get(device);
        device.map_or_else(|| "a device".to_owned(), |d| d.name.clone())
    }

    pub fn title(&self, talk: &str) -> Option<String> {
        match Place::of(talk)? {
            Place::Group(id) => self.groups.get(&id).map(|g| g.name.clone()),
            Place::With(id) => self.people.get(&id).map(|p| p.name.clone()),
        }
    }

    /// The conversations that there can be, also if nobody has written anything yet
    pub fn talks(&self) -> Vec<String> {
        let people = self.people.iter().filter(|(_, p)| p.is_accepted);
        let people = people.map(|(id, _)| Place::With(id.clone()).talk());
        let groups = self.groups.keys().map(|id| Place::Group(id.clone()).talk());
        people.chain(groups).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_the_objects() {
        let mut tree = ObjectTree::new();
        let long = "Ana".repeat(100);
        let text = format!(
            r#"
            +link-account devices:account state=ready
            +linked-device devices:dme name=Desk own this state=online
            +linked-device devices:dphone name=Phone own state=asleep
            +linked-device devices:dnew name=New own unconfirmed state=online
            +linked-device devices:dana name=Laptop person=devices:aana state=online
            +linked-device devices:dnobody name=Laptop
            +linked-person devices:aana name="{long}" state=accepted
            +linked-person devices:aben name=Ben state=asked
            +linked-person devices:aeve name=Eve state=blocked
            +linked-group devices:gteam name=Team shared state=member
            +linked-group devices:gclub name=Club shared state=invited
            +linked-group devices:glist name=List state=member
            +group-member devices:m1 group=devices:gteam person=devices:aana state=member
            +group-member devices:m2 group=devices:gteam person=devices:acid name=Cid state=member
            +group-member devices:m3 group=devices:gteam person=devices:adan state=invited
            +group-member devices:m4 group=devices:gteam person=devices:ame own state=member
            +group-member devices:m5 group=devices:gteam person=devices:aeve state=member
            "#
        );
        let commands = byo::parser::parse(&text).unwrap();
        tree.apply(&commands, |id| id.to_owned(), |_, _| ());
        let roster = Roster::read(&tree);
        assert!(roster.is_ready);
        assert_eq!(roster.this(), Some("dme"));
        assert_eq!(roster.own_others().collect::<Vec<_>>(), ["dphone"]);
        assert_eq!(roster.devices_of(""), ["dphone"]);
        assert_eq!(roster.devices_of("aana"), ["dana"]);
        assert!(!roster.devices.contains_key("dnobody"));
        assert_eq!(roster.name("aana").len(), LONGEST);
        assert_eq!(roster.talks(), ["p-aana", "g-gteam"]);
        let names = |all: BTreeSet<String>| all.into_iter().collect::<Vec<_>>();
        assert_eq!(names(roster.members("g-gteam")), ["aana", "acid", "aeve"]);
        assert_eq!(names(roster.audience("g-gteam")), ["aana", "acid"]);
        assert!(roster.members("p-aben").is_empty() && roster.members("g-gclub").is_empty());
        assert_eq!(roster.name("acid"), "Cid");
    }
}

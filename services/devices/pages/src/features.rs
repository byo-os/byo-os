//! What others may do on this device, in words, and what they may if nobody has said anything about it. The table is that of
//! `services/devices/CONNECTED.md`. What counts in the end is up to `byo-devices`; this only shows it.

use jiff::Timestamp;
use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use serde_json::Value;

use crate::model::{Group, Model, OWN};
use byo_kit::{tr, tr_later};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Allow {
    Always,
    /// Asked the first time for each device
    Once,
    Ask,
    Never,
}

use Allow::{Always, Ask, Never, Once};

impl Allow {
    pub fn read(name: &str) -> Option<Self> {
        Some(match name {
            "always" => Always,
            "once" => Once,
            "ask" => Ask,
            "never" => Never,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Always => "always",
            Once => "once",
            Ask => "ask",
            Never => "never",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Always => tr!("Always"),
            Once => tr!("Ask the first time"),
            // Translators: An option in the settings: ask each time
            Ask => tr!("Ask"),
            Never => tr!("Never"),
        }
    }

    fn strictness(self) -> u8 {
        match self {
            Always => 0,
            Once => 1,
            Ask => 2,
            Never => 3,
        }
    }
}

pub struct Feature {
    pub name: &'static str,
    pub label: &'static str,
    pub note: &'static str,
    /// For own devices, family and friends
    usual: [Allow; 3],
    /// What it says in the list of what was used lately
    pub used: &'static str,
    /// To allow it always is a decision that shouldn't be made by accident.
    pub is_strong: bool,
}

const fn feature(
    name: &'static str,
    label: &'static str,
    note: &'static str,
    usual: [Allow; 3],
    used: &'static str,
) -> Feature {
    Feature {
        name,
        label,
        note,
        usual,
        used,
        is_strong: false,
    }
}

const fn strong(feature: Feature) -> Feature {
    Feature {
        is_strong: true,
        ..feature
    }
}

/// They are together as people think of them, not as programs do it.
pub static SECTIONS: [(&str, &[Feature]); 4] = [
    (
        // Translators: Heading: things for everyday life
        tr_later!("Everyday"),
        &[
            feature(
                "presence",
                tr_later!("See when I’m online"),
                "",
                [Always, Always, Always],
                tr_later!("Saw that you’re online"),
            ),
            feature(
                "send",
                tr_later!("Send me files, links, and text"),
                "",
                [Always, Ask, Ask],
                tr_later!("Sent you something"),
            ),
            feature(
                "chat",
                tr_later!("Send me messages"),
                "",
                [Always, Always, Always],
                tr_later!("Sent you a message"),
            ),
            feature(
                "clipboard",
                tr_later!("Shared clipboard"),
                tr_later!("Passwords are never shared."),
                [Always, Never, Never],
                tr_later!("Used the clipboard"),
            ),
            feature(
                "continue",
                tr_later!("Continue on other devices"),
                tr_later!("What you are working on can be continued on them."),
                [Always, Never, Never],
                tr_later!("Continued in an app"),
            ),
            feature(
                "notifications",
                tr_later!("Show and answer my notifications"),
                "",
                [Once, Never, Never],
                tr_later!("Showed notifications"),
            ),
            feature(
                "settings",
                tr_later!("Synchronize settings and themes"),
                "",
                [Always, Never, Never],
                tr_later!("Synchronized settings"),
            ),
        ],
    ),
    (
        tr_later!("Files and printing"),
        &[
            feature(
                "shares",
                tr_later!("Open shared folders"),
                tr_later!("Only folders that you share with them"),
                [Always, Always, Always],
                tr_later!("Opened a shared folder"),
            ),
            feature(
                "sync",
                tr_later!("Keep shared folders on their devices"),
                tr_later!("Only folders that you share with them"),
                [Always, Always, Always],
                tr_later!("Updated a copy of a shared folder"),
            ),
            feature(
                "print",
                tr_later!("Use my printers"),
                "",
                [Always, Always, Ask],
                // Translators: What a device has done here: “Printed”, in a list of what happened
                tr_later!("Printed"),
            ),
            feature(
                "store",
                tr_later!("Keep encrypted backups here"),
                tr_later!("You can’t see what is in them."),
                [Always, Ask, Ask],
                tr_later!("Stored a backup"),
            ),
            feature(
                "search",
                tr_later!("Search my files"),
                "",
                [Once, Never, Never],
                tr_later!("Searched your files"),
            ),
        ],
    ),
    (
        tr_later!("Sound and video"),
        &[
            feature(
                "media",
                tr_later!("See and control what is playing"),
                "",
                [Always, Ask, Never],
                tr_later!("Controlled what is playing"),
            ),
            feature(
                "play",
                tr_later!("Play sound and videos here"),
                "",
                [Always, Ask, Ask],
                tr_later!("Played something here"),
            ),
        ],
    ),
    (
        tr_later!("Screen and control"),
        &[
            feature(
                "screen",
                tr_later!("See my screen"),
                "",
                [Once, Ask, Ask],
                tr_later!("Saw your screen"),
            ),
            strong(feature(
                "control",
                tr_later!("Control the pointer and keyboard"),
                "",
                [Once, Ask, Ask],
                tr_later!("Controlled the pointer and keyboard"),
            )),
            feature(
                "app",
                tr_later!("Use an app together with me"),
                "",
                [Always, Ask, Ask],
                tr_later!("Used an app with you"),
            ),
            strong(feature(
                "shell",
                tr_later!("Use the terminal, apps, and all files"),
                tr_later!("This allows everything that you can do yourself."),
                [Once, Never, Never],
                tr_later!("Used the terminal, apps, or files"),
            )),
            strong(feature(
                "agents",
                tr_later!("Use my agents"),
                "",
                [Once, Never, Never],
                tr_later!("Used an agent"),
            )),
        ],
    ),
];

pub fn all() -> impl Iterator<Item = &'static Feature> {
    SECTIONS.iter().flat_map(|(_, features)| features.iter())
}

pub fn find(name: &str) -> Option<&'static Feature> {
    all().find(|f| f.name == name)
}

/// What the table says for something like `person:ana` and this feature
fn usual(to: &str, feature: &Feature, model: &Model) -> Allow {
    let [own, family, friends] = feature.usual;
    // Someone can be in several groups. The strictest one counts.
    let strictest = |all: Vec<Allow>| all.into_iter().max_by_key(|a| a.strictness());
    let of_group = |group: &Group| match &*group.kind {
        "family" if group.is_shared => family,
        // Who lives or works together also uses the same printers.
        _ if group.is_shared && feature.name == "print" => Always,
        _ => friends,
    };
    let of_person = |id: &str| {
        let lists = model.person(id).map(|p| &p.groups[..]).unwrap_or_default();
        let lists = lists.iter().filter_map(|g| model.group(g));
        let shared = model.roles_of(id).map(|(group, _)| group);
        strictest(lists.chain(shared).map(of_group).collect()).unwrap_or(friends)
    };
    match to.split_once(':') {
        Some(("group", OWN)) => own,
        Some(("group", group)) => {
            let group = group.split('/').next().unwrap_or_default();
            model.group(group).map_or(friends, of_group)
        }
        Some(("person", id)) => of_person(id),
        Some(("device", id)) => match model.device(id) {
            Some(device) if device.is_shared => family,
            Some(device) if device.is_own => own,
            Some(device) => of_person(&device.person),
            None => friends,
        },
        _ => friends,
    }
}

/// What someone may do, for one feature
#[derive(Debug, Clone, PartialEq)]
pub struct Grant {
    pub answer: Allow,
    /// What it would be without a choice for exactly this one
    pub usual: Allow,
    /// Someone has chosen it for exactly this one.
    pub is_chosen: bool,
    /// The day that it ends
    pub until: Option<End>,
}

impl Grant {
    /// What is chosen in the menu
    pub fn value(&self) -> &'static str {
        match self.is_chosen {
            true => self.answer.name(),
            false => "default",
        }
    }

    /// What the menu has. The default is always the first, and says what it is.
    pub fn options(&self) -> String {
        // Translators: {answer} is what counts if nobody chooses anything, such as “Ask”.
        let usual = tr!("{answer} (default)", answer = self.usual.label());
        let mut options = format!("default={usual}");
        for answer in [Always, Once, Ask, Never] {
            let is_present = self.is_chosen && self.answer == answer;
            // It is confusing next to “Ask”, so it is only there where it is usual.
            let is_offered = answer != self.usual && (answer != Once || self.usual == Once);
            if is_present || is_offered {
                options += &format!("\n{}={}", answer.name(), answer.label());
            }
        }
        options
    }
}

/// The grants of one group, person or device, from the answer to `?grants`
#[derive(Debug, Default)]
pub struct Grants {
    /// Such as `person:ana`
    pub to: String,
    entries: Vec<Entry>,
}

#[derive(Debug)]
struct Entry {
    feature: &'static str,
    answer: Allow,
    usual: Option<Allow>,
    /// Whose grant it is, if it says so
    from: Option<String>,
    until: Option<End>,
}

/// When a grant ends
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// With that day
    Day(Date),
    /// In seconds since 1970
    At(i64),
}

impl End {
    fn read(text: &str) -> Option<Self> {
        if text.len() == "2027-01-15".len() {
            return text.parse().ok().map(Self::Day);
        }
        let time = text.parse::<Timestamp>().ok().or_else(|| {
            // Without a zone, it is the time here.
            let time = text
                .parse::<DateTime>()
                .ok()
                .filter(|_| text.len() > "2027-01-15T".len())?;
            Some(time.to_zoned(TimeZone::system()).ok()?.timestamp())
        });
        time.map(|time| Self::At(time.as_second()))
    }
}

impl Grants {
    /// `None` if it isn't what it should be.
    pub fn read(to: &str, json: &str) -> Option<Self> {
        let Value::Array(all) = serde_json::from_str(json).ok()? else {
            return None;
        };
        let entry = |value: &Value| {
            let get = |name: &str| value.get(name).and_then(Value::as_str);
            Some(Entry {
                feature: find(get("feature")?)?.name,
                answer: Allow::read(get("answer")?)?,
                usual: get("default").and_then(Allow::read),
                from: get("from").map(str::to_owned),
                until: get("until").and_then(End::read),
            })
        };
        Some(Self {
            to: to.to_owned(),
            entries: all.iter().filter_map(entry).collect(),
        })
    }

    /// Whether something was chosen for exactly this one
    pub fn has_own(&self, model: &Model) -> bool {
        all().any(|f| self.of(f, model).is_chosen)
    }

    /// The same for children, who get what all members do if nothing was chosen for them.
    pub fn of_children(&self, feature: &Feature, all: &Self, model: &Model) -> Grant {
        let own = self.of(feature, model);
        let usual = all.of(feature, model);
        match own.is_chosen {
            true => Grant {
                usual: usual.answer,
                ..own
            },
            false => Grant {
                answer: usual.answer,
                usual: usual.answer,
                is_chosen: false,
                until: None,
            },
        }
    }

    pub fn of(&self, feature: &Feature, model: &Model) -> Grant {
        let usual = usual(&self.to, feature, model);
        let Some(entry) = self.entries.iter().find(|e| e.feature == feature.name) else {
            return Grant {
                answer: usual,
                usual,
                is_chosen: false,
                until: None,
            };
        };
        let is_chosen = match &entry.from {
            Some(from) => *from == self.to,
            None => entry.answer != entry.usual.unwrap_or(usual) || entry.until.is_some(),
        };
        Grant {
            answer: entry.answer,
            usual: match is_chosen {
                true => entry.usual.unwrap_or(usual),
                // It comes from a group, so that is the default here.
                false => entry.answer,
            },
            is_chosen,
            until: entry.until,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Device, Member, Person};

    fn model() -> Model {
        let person = |id: &str, groups: &[&str]| Person {
            id: id.into(),
            groups: groups.iter().map(|g| (*g).to_owned()).collect(),
            ..Person::default()
        };
        let device = |id: &str, is_own, is_shared| Device {
            id: id.into(),
            is_own,
            is_shared,
            ..Device::default()
        };
        let group = |id: &str, kind: &str| Group {
            id: id.into(),
            kind: kind.into(),
            is_shared: true,
            ..Group::default()
        };
        let member = |person: &str| Member {
            group: "lee".into(),
            person: person.into(),
            ..Member::default()
        };
        let friends = Group {
            id: "friends".into(),
            ..Group::default()
        };
        Model {
            people: vec![person("ana", &[]), person("bo", &["friends"])],
            groups: vec![friends, group("lee", "family"), group("work", "team")],
            members: ["ana", "bo"].map(member).into(),
            devices: vec![device("tv", true, true), device("phone", true, false)],
            ..Model::default()
        }
    }

    fn of(to: &str, json: &str, name: &str) -> Grant {
        let grants = Grants::read(to, json).unwrap();
        grants.of(find(name).unwrap(), &model())
    }

    #[test]
    fn what_is_usual() {
        let usual = |to: &str, name: &str| of(to, "[]", name).usual;
        assert_eq!(usual("group:own", "clipboard"), Always);
        assert_eq!(usual("device:phone", "shell"), Once);
        // One that everyone in the room uses gets less, also from its owner.
        assert_eq!(usual("device:tv", "shell"), Never);
        assert_eq!(usual("person:ana", "media"), Ask);
        // The strictest of the groups
        assert_eq!(usual("person:bo", "media"), Never);
        assert_eq!(usual("person:nobody", "print"), Ask);
        assert_eq!(usual("group:lee/child", "media"), Ask);
        assert_eq!(usual("group:friends", "print"), Ask);
        assert_eq!(usual("group:work", "print"), Always);
        assert_eq!(usual("group:work", "media"), Never);
        assert_eq!(all().count(), 19);
    }

    #[test]
    fn what_was_chosen() {
        let to = "person:ana";
        let print = of(
            to,
            r#"[{"feature":"print","answer":"never","from":"person:ana","until":"2027-01-15"}]"#,
            "print",
        );
        assert_eq!((print.value(), print.usual), ("never", Always));
        assert_eq!(print.until, Some(End::Day(jiff::civil::date(2027, 1, 15))));
        assert_eq!(
            End::read("2027-01-15T09:00:00Z"),
            Some(End::At(1_800_003_600))
        );
        assert_eq!(End::read("2027-01-15T"), None);
        assert_eq!(
            print.options(),
            "default=Always (default)\nask=Ask\nnever=Never"
        );
        // It is that of the group.
        let send = of(
            to,
            r#"[{"feature":"send","answer":"always","from":"group:lee"}]"#,
            "send",
        );
        assert_eq!((send.value(), send.usual), ("default", Always));
        // It doesn't say where it is from.
        let send = of(to, r#"[{"feature":"send","answer":"always"}]"#, "send");
        assert_eq!((send.value(), send.usual), ("always", Ask));
    }

    #[test]
    fn children_get_what_all_members_do() {
        let grants = |to: &str, json: &str| Grants::read(to, json).unwrap();
        let all = grants(
            "group:lee",
            r#"[{"feature":"print","answer":"ask","from":"group:lee"}]"#,
        );
        let none = grants("group:lee/child", "[]");
        let print = find("print").unwrap();
        let grant = none.of_children(print, &all, &model());
        assert_eq!((grant.value(), grant.answer), ("default", Ask));
        assert!(!none.has_own(&model()) && all.has_own(&model()));
        let some = grants(
            "group:lee/child",
            r#"[{"feature":"print","answer":"never","from":"group:lee/child"}]"#,
        );
        let grant = some.of_children(print, &all, &model());
        assert_eq!((grant.value(), grant.usual), ("never", Ask));
        assert!(some.has_own(&model()));
    }

    #[test]
    fn what_makes_no_sense() {
        for json in ["", "{}", "[", "null"] {
            assert!(Grants::read("group:own", json).is_none(), "{json}");
        }
        let odd = r#"[1, {"feature":"fly","answer":"always"}, {"feature":"send","answer":"maybe"},
                      {"feature":"print","answer":"ask","until":"é2027-01-1"}]"#;
        let grants = Grants::read("group:own", odd).unwrap();
        assert_eq!(grants.entries.len(), 1);
        assert_eq!(grants.entries[0].until, None);
    }
}

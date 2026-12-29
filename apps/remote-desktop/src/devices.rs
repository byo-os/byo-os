//! Linked devices, and what others say about them: `byo-devices` knows them, `byo-remote` how to log in there, and `byo-remote-host`
//! which of them show a screen of this computer.

use std::path::PathBuf;

use byo::Command;
use byo::tree::ObjectTree;
use byo_kit::objects::{is, text};
use byo_kit::out::clean;
use byo_remote::keys::SHELL;
use byo_remote::peers::device_of;
use byo_remote::screens::{DISPLAY, SCREEN};

use crate::computers::{Computer, Kind};

/// What to observe
pub const TYPES: [&str; 4] = [
    "linked-device",
    "remote-computer",
    "screen-host",
    "incoming-screen",
];

/// IDs of their cards start with this. No saved computer has a dash in its ID.
const CARD: &str = "device-";

#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub is_own: bool,
    /// `online`, `asleep` or `offline`
    pub state: String,
    /// It lets others see its screen.
    pub has_screen: bool,
    /// It can show a screen of this computer.
    pub has_display: bool,
    /// The `remote-computer` for logging in there
    pub shell: Option<String>,
    /// What it shows of this computer
    pub is_mirror: bool,
    pub is_extra: bool,
}

impl Device {
    /// It as one of the computers in the list
    pub fn computer(&self) -> Computer {
        Computer {
            id: format!("{CARD}{}", self.id),
            name: self.name.clone(),
            kind: Kind::Share,
            ..Computer::default()
        }
    }

    pub fn is_online(&self) -> bool {
        self.state == "online"
    }

    /// How it is, for people
    pub fn status(&self) -> &'static str {
        match self.state.as_str() {
            _ if self.is_extra => "Used as second display",
            _ if self.is_mirror => "Shows this screen",
            "online" => "Linked device",
            "asleep" => "Asleep",
            _ => "Offline",
        }
    }
}

/// A screen of another device that wants to be shown here
#[derive(Debug, Clone, PartialEq)]
pub struct Incoming {
    pub device: String,
    pub name: String,
    pub path: PathBuf,
    pub is_extra: bool,
}

#[derive(Default)]
pub struct Devices {
    tree: ObjectTree,
}

impl Devices {
    /// Returns whether it was about any of this.
    pub fn hear(&mut self, command: &Command) -> bool {
        let is_about = match command {
            Command::Upsert { kind, .. }
            | Command::Patch { kind, .. }
            | Command::Destroy { kind, .. } => TYPES.contains(&&**kind),
            _ => false,
        };
        if is_about {
            let command = std::slice::from_ref(command);
            self.tree.apply(command, str::to_owned, |_, _| ());
        }
        is_about
    }

    /// Those that have something to do with screens, by name
    pub fn all(&self) -> Vec<Device> {
        let host = self.tree.objects_of_type("screen-host");
        let shown = |name| {
            let all = host.first().map_or("", |h| text(h, name));
            all.split(' ').collect::<Vec<_>>()
        };
        let (mirrored, extended) = (shown("mirrored"), shown("extended"));
        let shells = self.tree.objects_of_type("remote-computer");
        let mut all = Vec::new();
        for object in self.tree.objects_of_type("linked-device") {
            let Some(id) = device_of(&object.id).filter(|_| !is(object, "this")) else {
                continue;
            };
            let services = text(object, "services").split([',', ' ', '\n']);
            let services: Vec<&str> = services.collect();
            let shell = shells.iter().find(|s| text(s, "device") == id);
            let shell = shell.filter(|_| services.contains(&SHELL));
            let name = clean(&text(object, "name").replace('\n', " "), 60);
            let device = Device {
                id: id.to_owned(),
                name: match name.trim() {
                    "" => "Another device".to_owned(),
                    name => name.to_owned(),
                },
                is_own: is(object, "own"),
                state: text(object, "state").to_owned(),
                has_screen: services.contains(&SCREEN),
                has_display: services.contains(&DISPLAY),
                shell: shell.map(|s| s.id.clone()),
                is_mirror: mirrored.contains(&id),
                is_extra: extended.contains(&id),
            };
            if device.has_screen || device.has_display {
                all.push(device);
            }
        }
        all.sort_by_key(|d| (!d.is_own, d.name.to_lowercase(), d.id.clone()));
        all
    }

    /// The one with this card
    pub fn of_card(&self, card: &str) -> Option<Device> {
        let id = card.strip_prefix(CARD)?;
        self.all().into_iter().find(|d| d.id == id)
    }

    /// What `byo-remote` says about logging in there
    pub fn note(&self, shell: &str) -> String {
        let object = self.tree.get(&shell.to_owned());
        clean(object.map_or("", |o| text(o, "note")), 300)
    }

    /// Who shows screens of this computer on others
    pub fn host(&self) -> Option<&str> {
        let host = self.tree.objects_of_type("screen-host");
        host.first().map(|h| h.id.as_str())
    }

    pub fn incoming(&self, id: &str) -> Option<Incoming> {
        let object = self.tree.get(&id.to_owned())?;
        let path = PathBuf::from(text(object, "path"));
        (object.kind.as_type() == Some("incoming-screen") && path.is_absolute()).then(|| Incoming {
            device: text(object, "device").to_owned(),
            name: clean(&text(object, "name").replace('\n', " "), 60),
            path,
            is_extra: text(object, "mode") == "extend",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;

    fn hears(devices: &mut Devices, text: &str) {
        for command in parse(text).unwrap() {
            assert!(devices.hear(&command));
        }
    }

    #[test]
    fn what_devices_can_do() {
        let mut devices = Devices::default();
        hears(
            &mut devices,
            "+linked-device devices:me name=Me own this state=online services=\"screen\"
             +linked-device devices:nas name=NAS own state=online services=\"shell\"
             +linked-device devices:ben name=\"Ben’s PC\" state=offline services=\"screen,display\"
             +linked-device devices:tv name=TV own state=online services=\"screen display shell\"
             +remote-computer remote:c-tv device=tv state=off
             +screen-host remote-host:host mirrored=tv extended=\"\"",
        );
        let all = devices.all();
        let ids: Vec<_> = all.iter().map(|d| &*d.id).collect();
        assert_eq!(ids, ["tv", "ben"]);
        assert_eq!(all[0].shell.as_deref(), Some("remote:c-tv"));
        assert_eq!(all[0].status(), "Shows this screen");
        assert_eq!((all[1].status(), &all[1].shell), ("Offline", &None));
        let card = all[0].computer();
        assert_eq!((card.title(), card.kind), ("TV", Kind::Share));
        assert_eq!(devices.of_card(&card.id), Some(all[0].clone()));
        assert_eq!(devices.of_card("c1"), None);
        assert_eq!(devices.host(), Some("remote-host:host"));
        hears(
            &mut devices,
            "+incoming-screen remote-host:in-3 name=TV device=tv mode=extend path=\"/x/in-3\"",
        );
        let incoming = devices.incoming("remote-host:in-3").unwrap();
        assert!(incoming.is_extra && incoming.name == "TV");
        assert_eq!(devices.incoming("devices:tv"), None);
    }
}

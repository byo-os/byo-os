//! What others say about the devices, screens and so on. Everything is as in their objects.

use byo::Command;
use byo::screens::{Place, Screens};
use byo::tree::ObjectTree;
use byo_kit::objects::{Object, is, text};

use crate::messages::{About, VERSION};
use crate::peers::{Service, device_of, services};
use crate::side::reachable;

pub const OBSERVED: [&str; 9] = [
    "linked-device",
    "screen",
    "lock",
    "key-bindings",
    "window-info",
    "media-player",
    "audio-device",
    "network",
    "remote-control",
];

/// A device that is connected with this one, or was before
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub is_own: bool,
    pub state: String,
    pub way: String,
    pub rtt: Option<f64>,
    pub has_input: bool,
    pub has_sound: bool,
}

impl Device {
    pub fn is_online(&self) -> bool {
        self.state == "online"
    }

    fn new(object: &Object) -> Self {
        let has = services(text(object, "services"));
        let one = |name: &str| byo_kit::out::clean(&text(object, name).replace('\n', " "), 60);
        Self {
            id: device_of(&object.id).to_owned(),
            name: one("name"),
            kind: one("kind"),
            is_own: is(object, "own"),
            state: one("state"),
            way: one("way"),
            rtt: text(object, "rtt")
                .parse()
                .ok()
                .filter(|r: &f64| r.is_finite()),
            has_input: has.contains(Service::Input.name()),
            has_sound: has.contains(Service::Sound.name()),
        }
    }
}

pub struct World {
    tree: ObjectTree,
    pub screens: Screens,
}

impl World {
    pub fn new() -> Self {
        Self {
            tree: ObjectTree::new(),
            screens: Screens::default(),
        }
    }

    pub fn apply(&mut self, commands: &[Command]) {
        self.tree.apply(commands, str::to_owned, |_, _| ());
        for command in commands {
            self.screens.apply(command);
        }
    }

    /// All but this one
    pub fn devices(&self) -> Vec<Device> {
        let all = self.tree.objects_of_type("linked-device");
        let others = all.into_iter().filter(|d| !is(d, "this"));
        let known = others.filter(|d| crate::side::is_id(device_of(&d.id)));
        known.map(Device::new).collect()
    }

    pub fn device(&self, id: &str) -> Option<Device> {
        self.devices().into_iter().find(|d| d.id == id)
    }

    pub fn is_locked(&self) -> bool {
        !self.tree.objects_of_type("lock").is_empty()
    }

    pub fn is_mac(&self) -> bool {
        let all = self.tree.objects_of_type("key-bindings");
        all.iter().any(|k| text(k, "style") == "mac")
    }

    /// The pointer that people here have. It belongs to whoever has the screens.
    pub fn pointer(&self) -> String {
        let main = self.screens.main();
        let compositor = main.and_then(|s| s.id.split_once(':'));
        format!(
            "{}:pointer",
            compositor.map_or("compositor", |(name, _)| name)
        )
    }

    pub fn reachable(&self) -> Vec<Place> {
        reachable(&self.screens)
    }

    pub fn about(&self) -> About {
        About {
            v: VERSION,
            mac: self.is_mac(),
            locked: self.is_locked(),
            screens: self.reachable().into_iter().map(Into::into).collect(),
        }
    }

    /// Whether an app fills this screen and is used right now, such as a game or a talk
    pub fn is_full(&self, screen: &str) -> bool {
        let is_main = self.screens.main().is_some_and(|s| s.id == screen);
        let all = self.tree.objects_of_type("window-info");
        all.iter().any(|w| {
            let on = text(w, "screen");
            let is_here = on == screen || on.is_empty() && is_main;
            is_here && is(w, "active") && text(w, "mode") == "fullscreen"
        })
    }

    /// Whether what goes over the network may cost something
    pub fn is_metered(&self) -> bool {
        let all = self.tree.objects_of_type("network");
        let mut on = all.iter().filter(|n| text(n, "state") == "connected");
        on.any(|n| is(n, "metered"))
    }

    /// Whether this is where sound goes now
    pub fn is_chosen(&self, output: &str) -> bool {
        let all = self.tree.objects_of_type("audio-device");
        let is_it = |d: &&&Object| text(d, "name") == output && is(d, "chosen");
        all.iter()
            .filter(is_it)
            .any(|d| text(d, "direction") != "input")
    }

    pub fn playing(&self) -> Vec<String> {
        let all = self.tree.objects_of_type("media-player");
        let on = all.iter().filter(|p| text(p, "status") == "playing");
        on.map(|p| p.id.clone()).collect()
    }

    pub fn is_there(&self, id: &str) -> bool {
        self.tree.get(&id.to_owned()).is_some()
    }

    /// The `remote-control` objects, with the device that each is about
    pub fn controls(&self) -> Vec<(String, String)> {
        let all = self.tree.objects_of_type("remote-control");
        let of = |c: &Object| (c.id.clone(), device_of(text(c, "device")).to_owned());
        all.into_iter().map(of).collect()
    }
}

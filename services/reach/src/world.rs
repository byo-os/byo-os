//! What others say about the devices, screens and so on. Everything is as in their objects.

use byo::Command;
use byo::screens::{Place, Screens};
use byo::tree::ObjectTree;
use byo_kit::linked::{self, Device};
use byo_kit::objects::{self, Object, is, text};

use crate::messages::{About, VERSION};
use crate::peers::device_of;
use crate::side::reachable;

pub const OBSERVED: [&str; 10] = [
    "linked-device",
    "screen",
    "lock",
    "key-bindings",
    "window-info",
    "media-player",
    "audio-device",
    "network",
    "remote-control",
    "controller-system",
];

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
        let mut all = linked::read(&self.tree);
        all.retain(|d| !d.is_this && crate::side::is_id(&d.id));
        all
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
        objects::is_metered(self.tree.objects_of_type("network"))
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

    /// What the game wants that is played here, for devices that are controllers
    pub fn game(&self) -> String {
        let all = self.tree.objects_of_type("controller-system");
        all.first()
            .map_or_else(String::new, |c| text(c, "wants").to_owned())
    }

    /// Whether a `remote-control` is the controller of a game
    pub fn is_pad(&self, control: &str) -> bool {
        let found = self.tree.get(&control.to_owned());
        found.is_some_and(|c| text(c, "kind") == "controller")
    }

    /// The `remote-control` objects, with the device that each is about
    pub fn controls(&self) -> Vec<(String, String)> {
        let all = self.tree.objects_of_type("remote-control");
        let of = |c: &Object| (c.id.clone(), device_of(text(c, "device")).to_owned());
        all.into_iter().map(of).collect()
    }
}

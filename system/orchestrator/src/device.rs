//! What objects are on, such as a phone. Daemons hear of it in `?expand`, as they draw larger controls for fingers. See
//! `DEVICES.md`.
//!
//! It is what the closest object around says with `device`, as observers see the tree, so an expansion of another daemon
//! can say it, too. Without one, it is that of the screen of the object at the top level, or else of the main screen.

use std::collections::HashMap;

use byo::protocol::{Command, Prop};
use byo::screens;
use byo::tree::PropValue;

use crate::id::QualifiedId;
use crate::state::{Author, Kind, Object, ObjectTree};

/// Such as `phone`, or nothing for a desktop
pub type Device = Option<&'static str>;

/// The devices that there are now
#[derive(Debug, Clone, PartialEq)]
pub struct Devices {
    /// The main one first
    screens: Vec<(QualifiedId, Device)>,
    /// All of them are the same, and so is what objects say. Then nobody has to look where anything is.
    same: Option<Device>,
}

impl Default for Devices {
    fn default() -> Self {
        Self {
            screens: Vec::new(),
            same: Some(None),
        }
    }
}

fn prop<'a>(object: &'a Object, name: &str) -> Option<&'a str> {
    match object.props.get(name) {
        Some(PropValue::Str(value)) => Some(value),
        _ => None,
    }
}

fn known(name: &str) -> Option<Device> {
    screens::is_device(name).then(|| screens::device(name))
}

/// What an object says about itself and all that is in it. There are some that only say what something else is on.
pub fn said_by(object: &Object) -> Option<Device> {
    match object.kind.as_type()? {
        "screen" | "screen-settings" | "appearance" | "window-info" => None,
        _ => known(prop(object, "device")?),
    }
}

impl Devices {
    /// What there is now. While there is no compositor, everything stays as it was.
    pub fn of(tree: &ObjectTree, before: &Self) -> Self {
        let mut screens: Vec<_> = tree.screens().collect();
        screens.sort_by_key(|(_, screen)| !screen.props.contains_key("main"));
        let device = |screen: &Object| prop(screen, "device").and_then(screens::device);
        let mut screens: Vec<_> = screens
            .into_iter()
            .map(|(id, screen)| (id.clone(), device(screen)))
            .collect();
        if screens.is_empty() {
            screens.clone_from(&before.screens);
        }
        let mut new = Self {
            screens,
            same: None,
        };
        let main = new.main();
        let is_same = new.screens.iter().all(|(_, device)| *device == main)
            && tree
                .saying_device()
                .all(|object| said_by(object) == Some(main));
        new.same = is_same.then_some(main);
        new
    }

    pub fn is_same(&self) -> bool {
        self.same.is_some()
    }

    fn main(&self) -> Device {
        self.screens.first().and_then(|(_, device)| *device)
    }

    fn of_screen(&self, name: &str) -> Option<Device> {
        let is_it = |id: &QualifiedId| id.as_str() == name || id.local_id() == name;
        let found = self.screens.iter().find(|(id, _)| is_it(id));
        found.map(|(_, device)| *device)
    }

    /// What an object is on, or `None` if nobody sees it.
    pub fn place(&self, tree: &ObjectTree, id: &QualifiedId) -> Option<Device> {
        if self.same.is_some() {
            return self.same;
        }
        let mut id = id;
        // What is drawn for something at the top level is there instead of it.
        let mut screen = None;
        loop {
            let object = tree.get(id)?;
            let Some(parent_id) = &object.parent else {
                let screen = screen.or_else(|| prop(object, "screen"));
                let device = screen.and_then(|name| self.of_screen(name));
                return Some(device.unwrap_or_else(|| self.main()));
            };
            let parent = tree.get(parent_id)?;
            if parent.expansion.is_some() {
                if object.scope.as_ref() == Some(parent_id) {
                    screen = screen.or_else(|| prop(object, "screen"));
                    id = parent_id;
                    continue;
                }
                // Content for a slot, which is wherever the daemon put it
                let name = match &object.kind {
                    Kind::Slot(name) => name,
                    Kind::Type(_) => "_",
                };
                id = tree.placeholder(parent_id, name)?;
                screen = None;
                continue;
            }
            if let Kind::Slot(_) = parent.kind
                && tree.is_placeholder(parent)
                && tree.filled_by(parent_id, parent).is_some()
            {
                return None; // Unused fallback
            }
            let said = said_by(parent);
            if said.is_some() {
                return said;
            }
            screen = None;
            id = parent_id;
        }
    }

    /// What there is for something that is put into an object
    fn inside(&self, tree: &ObjectTree, id: &QualifiedId) -> Option<Device> {
        let object = tree.get(id)?;
        if object.expansion.is_some() {
            return self.place(tree, tree.placeholder(id, "_")?);
        }
        said_by(object).or_else(|| self.place(tree, id))
    }

    /// What the objects in some commands are going to be on, as far as one can know before all daemons have answered. If
    /// that turns out to be wrong, they are asked again. `around` is what an expansion is on, if that is one.
    pub fn expected(
        &self,
        tree: &ObjectTree,
        author: Author,
        commands: &[Command],
        around: Option<Device>,
        is_claimed: impl Fn(&str) -> bool,
    ) -> HashMap<QualifiedId, Device> {
        let mut found = HashMap::new();
        if self.is_same() {
            return found;
        }
        let usual = around.unwrap_or_else(|| self.main());
        let mut open: Vec<Device> = Vec::new();
        let mut last = usual;
        for command in commands {
            match command {
                Command::Upsert { kind, id, props } | Command::Patch { kind, id, props } => {
                    last = open.last().copied().unwrap_or(usual);
                    let id = match id.contains(':') {
                        true => QualifiedId::parse(id),
                        false => author.own_id(id),
                    };
                    let Some(id) = id else { continue };
                    let value = |name: &str| {
                        props.iter().rev().find_map(|p| match p {
                            Prop::Value { key, value } if key == name => Some(value.as_ref()),
                            _ => None,
                        })
                    };
                    // One that is in an expansion is new for all that one knows here.
                    let old = tree.get(&id).filter(|_| around.is_none());
                    if open.is_empty() {
                        let screen = value("screen").and_then(|name| self.of_screen(name));
                        let stays = old.filter(|o| o.parent.is_some() || screen.is_none());
                        last = match stays {
                            Some(_) => self.place(tree, &id).unwrap_or(usual),
                            None => screen.unwrap_or(usual),
                        };
                    }
                    found.insert(id.clone(), last);
                    if is_claimed(kind) {
                        if open.is_empty() && old.is_some() {
                            last = self.inside(tree, &id).unwrap_or(last);
                        }
                        continue;
                    }
                    let is_patch = matches!(command, Command::Patch { .. });
                    let is_named = props.iter().any(|p| p.key() == "device");
                    let said = value("device").and_then(known);
                    let before = old.filter(|_| is_patch && !is_named).and_then(said_by);
                    last = said.or(before).unwrap_or(last);
                }
                // What is in a slot is in the object as well.
                Command::Push { slot: Some(_) } => {
                    open.push(open.last().copied().unwrap_or(usual));
                }
                Command::Push { slot: None } => open.push(last),
                Command::Pop => {
                    open.pop();
                }
                _ => {}
            }
        }
        found
    }

    /// The same for one object
    pub fn of_object(
        &self,
        tree: &ObjectTree,
        id: &QualifiedId,
        expected: &HashMap<QualifiedId, Device>,
    ) -> Device {
        let found = self.same.or_else(|| expected.get(id).copied());
        let found = found.or_else(|| self.place(tree, id));
        found.unwrap_or_else(|| self.main())
    }
}

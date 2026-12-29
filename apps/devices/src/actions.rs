//! What can be done with another device, and who does it. This is the only place that knows the programs for that.
//!
//! A device says in `services` what it has. What isn't there isn't offered, so a line here can wait for its program.

use byo::Prop;
use byo_kit::out::val;

use crate::model::{Device, State};

/// Who does it, and how they are asked. They get `device=<id>` with it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum How {
    /// Files are chosen first, and are in `paths`.
    Files {
        target: &'static str,
        kind: &'static str,
    },
    /// Its files, as a place in Files
    Folder,
    /// An app opens, with the device as its address: `byo-device:<id>`.
    App(&'static str),
    Ask {
        target: &'static str,
        kind: &'static str,
    },
}

#[derive(Debug, PartialEq)]
pub struct Action {
    pub name: &'static str,
    pub label: &'static str,
    /// The device needs one of these.
    services: &'static [&'static str],
    pub how: How,
    /// It also makes sense with the device of somebody else.
    is_for_people: bool,
    /// It waits for the device if that isn't there now.
    can_wait: bool,
    /// What couldn't be done, if it fails
    pub failed: &'static str,
}

const REACH: &str = "reach:all";

pub static ACTIONS: [Action; 9] = [
    Action {
        name: "send",
        label: "Send Files…",
        services: &["transfer", "send"],
        how: How::Files {
            target: "transfer:all",
            kind: "send",
        },
        is_for_people: true,
        can_wait: true,
        failed: "Can’t send the files",
    },
    Action {
        name: "files",
        label: "Open Files",
        services: &["shell"],
        how: How::Folder,
        is_for_people: false,
        can_wait: false,
        failed: "Can’t open the files",
    },
    Action {
        name: "apps",
        label: "Remote Apps",
        services: &["shell"],
        how: How::App("apps:byo-remote-apps"),
        is_for_people: false,
        can_wait: false,
        failed: "Can’t open Remote Apps",
    },
    Action {
        name: "desktop",
        label: "Remote Desktop",
        services: &["screen"],
        how: How::App("apps:byo-remote-desktop"),
        is_for_people: true,
        can_wait: false,
        failed: "Can’t open Remote Desktop",
    },
    Action {
        name: "mirror",
        label: "Show My Screen There",
        services: &["mirror"],
        how: How::Ask {
            target: REACH,
            kind: "mirror",
        },
        is_for_people: true,
        can_wait: false,
        failed: "Can’t show your screen there",
    },
    Action {
        name: "input",
        label: "Use as Trackpad and Keyboard",
        services: &["input"],
        how: How::Ask {
            target: REACH,
            kind: "control",
        },
        is_for_people: false,
        can_wait: false,
        failed: "Can’t control this device",
    },
    Action {
        name: "sound",
        label: "Play Sound There",
        services: &["sound"],
        how: How::Ask {
            target: REACH,
            kind: "sound",
        },
        is_for_people: true,
        can_wait: false,
        failed: "Can’t play sound there",
    },
    Action {
        name: "backup",
        label: "Back Up There…",
        services: &["store"],
        how: How::Ask {
            target: "backup:backups",
            kind: "add",
        },
        is_for_people: true,
        can_wait: false,
        failed: "Can’t set up a backup there",
    },
    Action {
        name: "ring",
        label: "Ring",
        services: &["ring"],
        how: How::Ask {
            target: "devices:link",
            kind: "ring",
        },
        is_for_people: false,
        can_wait: false,
        failed: "Can’t ring this device",
    },
];

pub fn find(name: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|a| a.name == name)
}

impl Action {
    /// Whether it makes sense with this device at all
    pub fn is_there(&self, device: &Device) -> bool {
        let has = |service: &&str| device.services.iter().any(|s| s == service);
        !device.is_this && (device.is_own || self.is_for_people) && self.services.iter().any(has)
    }

    /// Whether it can be done now
    pub fn is_possible(&self, device: &Device) -> bool {
        self.is_there(device) && (self.can_wait || device.state == State::Online)
    }

    /// The request for it: who gets it, its kind and its props. `None` for what the `opener` opens, if there is none.
    pub fn request(
        &self,
        device: &str,
        paths: &str,
        opener: Option<&str>,
    ) -> Option<(String, &'static str, Vec<Prop>)> {
        let about = val("device", device);
        Some(match self.how {
            How::Files { target, kind } => {
                (target.to_owned(), kind, vec![about, val("paths", paths)])
            }
            How::Folder => {
                let place = format!("remote://{device}/");
                let props = vec![val("paths", place), val("type", "inode/directory")];
                (opener?.to_owned(), "open", props)
            }
            How::App(app) => {
                let url = val("url", format!("byo-device:{device}"));
                (app.to_owned(), "launch", vec![url])
            }
            How::Ask { target, kind } => (target.to_owned(), kind, vec![about]),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_there() {
        let mut device = Device {
            id: "phone".into(),
            is_own: true,
            state: State::Online,
            services: ["transfer", "shell"].map(str::to_owned).into(),
            ..Device::default()
        };
        let names = |device: &Device, f: fn(&Action, &Device) -> bool| -> Vec<_> {
            let all = ACTIONS.iter().filter(|a| f(a, device));
            all.map(|a| a.name).collect()
        };
        assert_eq!(names(&device, Action::is_there), ["send", "files", "apps"]);
        device.state = State::Offline;
        assert_eq!(names(&device, Action::is_possible), ["send"]);
        device.is_own = false;
        assert_eq!(names(&device, Action::is_there), ["send"]);
        device.is_this = true;
        assert!(names(&device, Action::is_there).is_empty());
    }

    #[test]
    fn who_is_asked() {
        let request = |name: &str| find(name).unwrap().request("d1", "/a", None);
        assert_eq!(request("send").unwrap().0, "transfer:all");
        assert_eq!(request("apps").unwrap().1, "launch");
        // Nobody could open it.
        assert_eq!(request("files"), None);
    }
}

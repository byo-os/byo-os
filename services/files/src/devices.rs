//! Linked devices, for the sidebar and for “Send To” in the menu of files. `byo-remote` connects to them and has their
//! files, and `byo-transfer` does the sending, and shows how far it is.
//!
//! A device that isn't connected has a place of its own, `device://<id>`, which only we know. Once someone opens it, we have
//! `byo-remote` connect, and the view goes on to the home folder there. Merely showing a device never does that.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use byo::{Command, Prop};
use byo_kit::alert::Alert;
use byo_kit::linked::{self, COMPUTERS, Device, Linked, SEND};
use byo_kit::out::{SharedOut, val};
use byo_kit::props::get;
use byo_kit::{tr, tr_later};

use crate::folder::{About, Place};
use crate::place;

const SCHEME: &str = "device";
/// Where files of `byo-remote` are
const REMOTE: &str = "remote";
/// What gets the request
pub const TO: &str = "transfer:files";
/// What the answer is to
pub const REQUEST: &str = "send";
/// The IDs of alerts begin with that.
pub const FAILED: &str = "unsent";

/// What `byo-remote` is asked
pub const ADD: &str = "add";
pub const CONNECT: &str = "connect";
pub const DISCONNECT: &str = "disconnect";

/// How far a connection is that someone wants
#[derive(Debug, PartialEq)]
enum Try {
    /// `byo-remote` first has to know the device.
    Adding(u64),
    /// It does, but the computer may still be on its way here.
    Added,
    /// Until `is_heard`, what is said about the computer is still about the time before.
    Connecting {
        seq: u64,
        is_heard: bool,
    },
    Failed(String),
}

/// How it is with a device that someone has opened
#[derive(Debug, PartialEq)]
pub enum Standing {
    /// Its files are there.
    Home(PathBuf),
    Waits(String),
    Failed(String),
}

/// What becomes of files that are dropped on a device that isn't connected
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Takes {
    Copies,
    /// They get there once it is online.
    Sent,
}

/// Files that are copied to a device once it is connected, and the view that they were dropped in
pub struct Waiting {
    pub device: String,
    pub object: String,
    pub paths: Vec<PathBuf>,
    /// What the view says about it
    pub said: String,
}

/// What has to be sent to `byo-remote`: a kind of request, its target, and props
pub type Wish = (&'static str, String, Vec<Prop>);

#[derive(Default)]
pub struct Devices {
    linked: Linked,
    tries: HashMap<String, Try>,
    pub waiting: Vec<Waiting>,
    failed: u32,
}

/// The device that a place stands for as long as that isn't connected
pub fn device_in(path: &Path) -> Option<&str> {
    let (scheme, rest) = place::split(path)?;
    let id = rest.to_str()?.trim_matches('/');
    (scheme == SCHEME && linked::is_id(id)).then_some(id)
}

fn place_of(device: &str) -> PathBuf {
    format!("{SCHEME}://{device}").into()
}

/// The first part of a place on another computer
fn computer_in(path: &Path) -> Option<&str> {
    let (scheme, rest) = place::split(path)?;
    let id = rest.to_str()?.trim_start_matches('/').split('/').next()?;
    (scheme == REMOTE).then_some(id)
}

/// Something that another app does with a device
#[derive(Debug, PartialEq)]
pub struct Use {
    pub name: &'static str,
    pub label: &'static str,
    /// What the device has to offer
    service: Option<&'static str>,
    pub app: &'static str,
    scheme: &'static str,
}

impl Use {
    pub fn find(name: &str) -> Option<&'static Self> {
        USES.iter().find(|u| u.name == name)
    }

    pub fn url(&self, device: &str) -> Prop {
        val("url", format!("{}:{device}", self.scheme))
    }
}

static USES: [Use; 3] = [
    Use {
        name: "terminal",
        label: tr_later!("Open Terminal"),
        service: Some(linked::SHELL),
        app: "apps:byo-terminal",
        scheme: "byo-device",
    },
    Use {
        name: "screen",
        label: tr_later!("Show Screen"),
        service: Some(linked::SCREEN),
        app: "apps:byo-remote-desktop",
        scheme: "byo-device",
    },
    Use {
        name: "settings",
        label: tr_later!("Device Settings…"),
        service: None,
        app: "apps:byo-device-center",
        scheme: "byo-devices",
    },
];

impl Devices {
    /// Whether a command was about devices. Also returns the places whose files are there again because of it.
    pub fn observe(&mut self, command: &Command) -> Option<Option<PathBuf>> {
        let (Command::Upsert { kind, id, .. }
        | Command::Patch { kind, id, .. }
        | Command::Destroy { kind, id }) = command
        else {
            return None;
        };
        if &**kind != linked::COMPUTER {
            return self.linked.observe(command).then_some(None);
        }
        let of = |linked: &Linked| {
            let computers = linked.others().into_iter();
            let mut all = computers.filter_map(|d| Some((linked.computer_of(&d.id)?, d.id)));
            all.find(|(c, _)| *c.object == **id)
        };
        let was_there = of(&self.linked).is_some_and(|(c, _)| c.home.is_some());
        self.linked.observe(command);
        let Some((computer, device)) = of(&self.linked) else {
            return Some(None);
        };
        if let Some(Try::Connecting { is_heard, .. }) = self.tries.get_mut(&device) {
            *is_heard = true;
        }
        let is_back = !was_there && computer.home.is_some();
        Some(is_back.then(|| computer.root()))
    }

    // -- Sending ------------------------------------------------------------------

    /// The IDs and names of one's own devices that something can be sent to now
    pub fn others(&self) -> Vec<(String, String)> {
        let all = self.linked.with(SEND).into_iter();
        let all = all.filter(|d| d.is_own && d.is_online());
        all.map(|d| (d.id, d.name)).collect()
    }

    fn can_send(&self, id: &str) -> bool {
        let device = self.linked.get(id);
        device.is_some_and(|d| d.is_own && !d.is_this && d.offers(SEND))
    }

    /// The props for sending these, if the device is still there
    pub fn wanted(&self, id: &str, files: &[PathBuf]) -> Option<[Prop; 2]> {
        let paths: Vec<_> = files.iter().map(|p| p.to_string_lossy()).collect();
        self.can_send(id).then(|| {
            [
                val("to", format!("device:{id}")),
                val("paths", paths.join("\n")),
            ]
        })
    }

    /// Say so if it isn't possible. Everything after that is a `task` of `byo-transfer`.
    pub fn answered(&mut self, props: &[Prop], out: &SharedOut) {
        let text = match get(props, "error") {
            None => return,
            Some("unhandled") => tr!("The service for sending files isn’t running."),
            Some(_) => get(props, "text").unwrap_or_default(),
        };
        self.failed += 1;
        let id = format!("{FAILED}{}", self.failed);
        out.page(|page| {
            Alert::new(tr!("The files couldn’t be sent"))
                .text(text)
                .put(&id, page)
        });
    }

    // -- At the side --------------------------------------------------------------

    /// What else its menu has for a device that it is about, with whether that works now
    pub fn uses(&self, path: &Path) -> Vec<(&'static Use, bool)> {
        let device = self.device_of(path).and_then(|id| self.linked.get(&id));
        let Some(device) = device else {
            return Vec::new();
        };
        let uses = USES
            .iter()
            .filter(|u| u.service.is_none_or(|s| device.offers(s)));
        let is_possible = |u: &Use| u.service.is_none() || device.is_online();
        uses.map(|u| (u, is_possible(u))).collect()
    }

    /// Those whose files one may open
    pub fn at_side(&self) -> Vec<Place> {
        let all = self.linked.with(linked::SHELL).into_iter();
        all.map(|d| self.side_place(d)).collect()
    }

    fn side_place(&self, device: Device) -> Place {
        let home = self.linked.computer_of(&device.id).and_then(|c| c.home);
        let away = device.away().filter(|_| home.is_none());
        Place {
            path: home.unwrap_or_else(|| place_of(&device.id)),
            kind: device.icon().to_owned(),
            label: device.name,
            can_go: false,
            about: About::Device { away },
        }
    }

    /// Whether a place is of a device that is at the side anyway
    pub fn has(&self, path: &Path) -> bool {
        let device = computer_in(path).and_then(|c| self.linked.device_of(c));
        device.is_some_and(|d| self.linked.has_shell(&d))
    }

    /// What devices are called that have a place of their own
    pub fn names(&self) -> HashMap<PathBuf, String> {
        let all = self.linked.with(linked::SHELL).into_iter();
        all.map(|d| (place_of(&d.id), d.name)).collect()
    }

    /// Others only know the ID of a device, not what `byo-remote` calls it. So `remote://<id of a device>` is that device, too.
    pub fn translated(&self, path: PathBuf) -> PathBuf {
        let id = computer_in(&path).filter(|c| self.linked.device_of(c).is_none());
        match id.filter(|id| self.linked.get(id).is_some_and(|d| !d.is_this)) {
            Some(id) => place_of(id),
            None => path,
        }
    }

    // -- Connecting -----------------------------------------------------------------

    /// The device that a place is on, connected or not
    pub fn device_of(&self, path: &Path) -> Option<String> {
        if let Some(id) = device_in(path) {
            return Some(id.to_owned());
        }
        Some(self.linked.device_of(computer_in(path)?)?.id)
    }

    pub fn is_tried(&self, id: &str) -> bool {
        self.tries.contains_key(id)
    }

    pub fn forget_try(&mut self, id: &str) {
        self.tries.remove(id);
    }

    /// Nobody wants that connection any more. Returns what to ask `byo-remote`.
    pub fn stop(&mut self, id: &str) -> Option<(&'static str, String)> {
        let was_tried = matches!(self.tries.get(id), Some(Try::Connecting { .. }));
        let text = tr!("Not connected to “{name}”.", name = self.name_of(id));
        self.tries.insert(id.to_owned(), Try::Failed(text));
        self.waiting.retain(|w| w.device != id);
        let computer = self.linked.computer_of(id)?;
        was_tried.then_some((DISCONNECT, computer.object))
    }

    /// Whether [`Self::connect`] is what comes next for a device that someone wants
    pub fn is_due(&self, id: &str) -> bool {
        match self.tries.get(id) {
            None => true,
            Some(Try::Added) => self.linked.computer_of(id).is_some(),
            Some(_) => false,
        }
    }

    /// Connect to a device. `seq` is the number that the request will have.
    pub fn connect(&mut self, id: &str, seq: u64) -> Option<Wish> {
        let Some(device) = self.linked.get(id).filter(|d| !d.is_this) else {
            let text = tr!("This device is no longer linked with this one.");
            self.tries.insert(id.to_owned(), Try::Failed(text.into()));
            return None;
        };
        if let Some(computer) = self.linked.computer_of(id) {
            let is_heard = false;
            let new = Try::Connecting { seq, is_heard };
            self.tries.insert(id.to_owned(), new);
            return Some((CONNECT, computer.object, Vec::new()));
        }
        self.tries.insert(id.to_owned(), Try::Adding(seq));
        Some((ADD, COMPUTERS.to_owned(), linked::add(&device.id).into()))
    }

    /// `byo-remote` has answered.
    pub fn heard(&mut self, seq: u64, props: &[Prop]) {
        let is_it = |t: &Try| match t {
            Try::Adding(s) | Try::Connecting { seq: s, .. } => *s == seq,
            Try::Added | Try::Failed(_) => false,
        };
        let Some(id) = self.tries.iter().find(|(_, t)| is_it(t)) else {
            return;
        };
        let id = id.0.clone();
        let was_added = matches!(self.tries.get(&id), Some(Try::Adding(_)));
        let name = self.name_of(&id);
        let why = match was_added {
            true => linked::not_added(props, &name),
            false => linked::failure(props, &name),
        };
        if let Some(why) = why {
            self.tries.insert(id, Try::Failed(why));
        } else if was_added {
            self.tries.insert(id, Try::Added);
        }
    }

    pub fn icon(&self, id: &str) -> &'static str {
        let device = self.linked.get(id);
        device.map_or(linked::icon_of(""), |d| d.icon())
    }

    fn name_of(&self, id: &str) -> String {
        let device = self.linked.get(id);
        device.map_or_else(|| tr!("this device").to_owned(), |d| d.name)
    }

    pub fn standing(&self, id: &str) -> Standing {
        let name = self.name_of(id);
        let computer = self.linked.computer_of(id);
        let connecting = || tr!("Connecting to “{name}”…", name);
        if let Some(home) = computer.as_ref().and_then(|c| c.home.clone()) {
            return Standing::Home(home);
        }
        let is_heard = match self.tries.get(id) {
            Some(Try::Failed(why)) => return Standing::Failed(why.clone()),
            Some(Try::Connecting { is_heard, .. }) => *is_heard,
            _ => false,
        };
        let Some(computer) = computer.filter(|_| is_heard) else {
            return Standing::Waits(connecting());
        };
        let or = |other: String| match computer.note.is_empty() {
            true => other,
            false => computer.note.clone(),
        };
        if computer.is_connected() {
            return Standing::Failed(tr!("The files on “{name}” aren’t available.", name));
        }
        if computer.is_asking {
            // If nobody there is asked, it is `byo-devices` here that wants the passphrase.
            let device = self.linked.get(id);
            return Standing::Waits(match device.is_some_and(|d| d.has_granted(linked::SHELL)) {
                true => tr!("Waiting for the passphrase…").to_owned(),
                false => {
                    tr!(
                        "Waiting for “{name}”\nAllow access on “{name}” to see its files.",
                        name
                    )
                }
            });
        }
        match computer.is_trying {
            true => Standing::Waits(or(connecting())),
            false => Standing::Failed(or(tr!("Couldn’t connect to “{name}”.", name))),
        }
    }

    /// Whether to offer a button for connecting to where a place is
    pub fn can_retry(&self, path: &Path) -> bool {
        let Some(id) = self.device_of(path) else {
            return false;
        };
        match self.standing(&id) {
            Standing::Home(_) => false,
            Standing::Failed(_) => true,
            // Nobody has tried, and the connection from before is gone.
            Standing::Waits(_) => !self.is_tried(&id) && device_in(path).is_none(),
        }
    }

    /// Whether to offer a button for not waiting any longer
    pub fn can_stop(&self, path: &Path) -> bool {
        let id = self.device_of(path).filter(|id| self.is_tried(id));
        id.is_some_and(|id| matches!(self.standing(&id), Standing::Waits(_)))
    }

    /// Whoever comes back to the others tries it anew.
    pub fn keep(&mut self, shown: &HashSet<String>) {
        let waiting = &self.waiting;
        self.tries
            .retain(|id, _| shown.contains(id) || waiting.iter().any(|w| w.device == *id));
    }

    // -- Files that are dropped on them ------------------------------------------------

    pub fn takes(&self, id: &str, paths: &[PathBuf]) -> Option<Takes> {
        let device = self.linked.get(id)?;
        if device.is_online() && self.linked.has_shell(&device) {
            return Some(Takes::Copies);
        }
        let are_here = paths.iter().all(|p| place::is_local(p));
        (are_here && self.can_send(id)).then_some(Takes::Sent)
    }

    /// The devices that files wait for
    pub fn awaited(&self) -> HashSet<String> {
        self.waiting.iter().map(|w| w.device.clone()).collect()
    }
}

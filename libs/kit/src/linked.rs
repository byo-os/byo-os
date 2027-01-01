//! Devices that are linked with this one, for programs that have something to do with them: which there are, what they are
//! called and look like, whether they can be reached, and what they offer. `byo-devices` says all that, and `byo-remote` who
//! of them it can sign in on. Nothing is decided or kept here.
//!
//! Without a linked device, all lists are empty, and nobody should show anything about devices then.

use std::path::{Path, PathBuf};

use byo::tree::ObjectTree;
use byo::{Command, Prop};

use crate::objects::{Object, is, text};
use crate::out::val;
use crate::page::shorten;
use crate::plain::line;
use crate::props::get;
use crate::tr;

pub const DEVICE: &str = "linked-device";
/// Whose the devices of others are
pub const PERSON: &str = "linked-person";
/// What `byo-remote` makes of those that one can sign in on
pub const COMPUTER: &str = "remote-computer";
/// What to observe for devices, and signing in on them
pub const OBSERVED: [&str; 2] = [DEVICE, COMPUTER];

/// Files, apps and terminals of a device
pub const SHELL: &str = "shell";
/// It takes files.
pub const SEND: &str = "send";
/// Its screens can be seen.
pub const SCREEN: &str = "screen";

/// What says which computers there are
pub const COMPUTERS: &str = "remote:all";

/// So many are in a list at most.
const MOST: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Online,
    Asleep,
    Offline,
}

impl State {
    /// As in objects
    pub fn word(self) -> &'static str {
        match self {
            Self::Online => "online",
            Self::Asleep => "asleep",
            Self::Offline => "offline",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub id: String,
    /// One line that isn't long. The device has it from its owner.
    pub name: String,
    pub kind: String,
    /// The ID of whose it is, if it isn't one's own. See [`person_name`].
    pub person: Option<String>,
    pub is_own: bool,
    pub is_this: bool,
    /// It is only there for a while, with a guest pass.
    pub is_guest: bool,
    /// It says it is one's own, but nobody has agreed to that on this device yet.
    pub is_unconfirmed: bool,
    /// Someone has locked it, as it is lost.
    pub is_lost: bool,
    pub state: State,
    /// How the connection is made: `local`, `direct` or `relayed`. Empty without one
    pub way: String,
    /// How long it takes there and back, in milliseconds
    pub rtt: Option<f64>,
    services: Vec<String>,
    /// `None` if that isn't known yet
    may: Option<Vec<String>>,
    granted: Vec<String>,
}

impl Device {
    fn of(object: &Object) -> Option<Self> {
        let words = |name: &str| {
            let all = text(object, name).split([',', ' ', '\n']);
            let all = all.filter(|w| !w.is_empty());
            all.map(str::to_owned).collect::<Vec<_>>()
        };
        Some(Self {
            id: id_in(&object.id, "devices:")?.to_owned(),
            name: name_of(text(object, "name")),
            kind: text(object, "kind").to_owned(),
            person: Some(plain_id(text(object, "person")))
                .filter(|p| is_id(p))
                .map(str::to_owned),
            is_own: is(object, "own"),
            is_this: is(object, "this"),
            is_guest: is(object, "guest"),
            is_unconfirmed: is(object, "unconfirmed"),
            is_lost: is(object, "lost"),
            state: match text(object, "state") {
                "online" => State::Online,
                "asleep" => State::Asleep,
                _ => State::Offline,
            },
            way: text(object, "way").to_owned(),
            rtt: text(object, "rtt")
                .parse()
                .ok()
                .filter(|r: &f64| r.is_finite() && *r >= 0.0),
            services: words("services"),
            may: is(object, "may").then(|| words("may")),
            granted: words("granted"),
        })
    }

    /// The names of a symbol for its kind
    pub fn icon(&self) -> &'static str {
        icon_of(&self.kind)
    }

    pub fn is_online(&self) -> bool {
        self.state == State::Online
    }

    /// Whether anything can be done with it now
    pub fn is_usable(&self) -> bool {
        self.is_online() && !self.is_unconfirmed && !self.is_lost
    }

    /// Why it can't be reached now, if that is so
    pub fn away(&self) -> Option<&'static str> {
        match self.state {
            State::Online => None,
            // Translators: The state of a device
            State::Asleep => Some(tr!("Asleep")),
            State::Offline => Some(tr!("Offline")),
        }
    }

    /// Whether it has something that we may use, perhaps after someone there was asked. The device itself decides in the
    /// end, so this is only about what to show. Nothing goes to one that is lost, but one can still get things back from it.
    pub fn offers(&self, service: &str) -> bool {
        if self.is_unconfirmed || self.is_lost && !matches!(service, SHELL | SCREEN) {
            return false;
        }
        let has = |all: &[String]| all.iter().any(|w| w == service);
        has(&self.services) && self.may.as_deref().map_or(self.is_own, has)
    }

    /// Whether it has a service at all. This is for those whose feature has another name, as [`Self::offers`] looks for the
    /// same word in both.
    pub fn has(&self, service: &str) -> bool {
        self.services.iter().any(|w| w == service)
    }

    /// Whether nobody there is asked about it
    pub fn has_granted(&self, service: &str) -> bool {
        self.granted.iter().any(|w| w == service)
    }
}

/// The names of a symbol for a kind of device
pub fn icon_of(kind: &str) -> &'static str {
    match kind {
        "laptop" => "sf:laptopcomputer fd:computer-laptop fd:computer",
        "phone" => "sf:iphone fd:phone",
        "tablet" => "sf:ipad fd:tablet fd:phone",
        "tv" => "sf:tv fd:video-television fd:video-display",
        "server" => "sf:server.rack fd:network-server fd:computer",
        _ => "sf:desktopcomputer fd:computer",
    }
}

/// What a kind of device is called
pub fn word_of(kind: &str) -> &'static str {
    match kind {
        "laptop" => tr!("Laptop"),
        "desktop" => tr!("Desktop computer"),
        "phone" => tr!("Phone"),
        "tablet" => tr!("Tablet"),
        "tv" => "TV",
        "server" => tr!("Server"),
        _ => tr!("Device"),
    }
}

/// All devices, also this one, for programs that have a tree of objects anyway. Own ones are first, and then it goes by name.
pub fn read(tree: &ObjectTree) -> Vec<Device> {
    let all = tree.objects_of_type(DEVICE).into_iter();
    let mut all: Vec<_> = all.filter_map(Device::of).collect();
    all.sort_by_cached_key(|d| (!d.is_own, d.name.to_lowercase(), d.id.clone()));
    all
}

/// What the person of a device is called. For that, [`PERSON`] has to be observed, too.
pub fn person_name(tree: &ObjectTree, id: &str) -> Option<String> {
    let person = tree.get(&format!("devices:{}", plain_id(id)))?;
    let name = line(text(person, "name"), 200);
    (person.kind.to_string() == PERSON && !name.is_empty()).then(|| shorten(&name, 40))
}

/// A device that `byo-remote` can sign in on
#[derive(Debug, Clone, PartialEq)]
pub struct Computer {
    /// The one to ask `?connect` and `?reach`, such as `remote:c-laptop`
    pub object: String,
    /// As in places: `remote://laptop/…`
    pub id: String,
    /// `off`, `connecting`, `connected`, `lost` or `failed`
    pub state: String,
    /// The connection is being made.
    pub is_trying: bool,
    /// Someone has to agree first, there or with a passphrase here.
    pub is_asking: bool,
    /// What there is to say to people about that, or nothing
    pub note: String,
    /// The home folder there, as long as its files can be opened
    pub home: Option<PathBuf>,
}

impl Computer {
    fn of(object: &Object) -> Option<Self> {
        let id = text(object, "computer");
        let state = text(object, "state");
        let is_fine = id_in(&object.id, "remote:c-") == Some(id);
        let home = Path::new(text(object, "home"));
        let has_files = state == "connected" && is(object, "files");
        let root = format!("remote://{id}");
        is_fine.then(|| Self {
            object: object.id.clone(),
            id: id.to_owned(),
            state: state.to_owned(),
            is_trying: is(object, "trying"),
            is_asking: is(object, "asking"),
            note: line(text(object, "note"), 300),
            home: (has_files && home.starts_with(&root)).then(|| home.to_owned()),
        })
    }

    pub fn is_connected(&self) -> bool {
        self.state == "connected"
    }

    /// All that is on it
    pub fn root(&self) -> PathBuf {
        format!("remote://{}", self.id).into()
    }
}

fn name_of(text: &str) -> String {
    match line(text, 200) {
        name if name.is_empty() => tr!("Unnamed Device").to_owned(),
        name => shorten(&name, 40),
    }
}

/// The ID in that of an object of `byo-devices`, if it is one
fn plain_id(id: &str) -> &str {
    id.strip_prefix("devices:").unwrap_or(id)
}

/// Whether it can be the ID of a device or a computer. They are in places and commands.
pub fn is_id(id: &str) -> bool {
    let is_fine = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.');
    (1..=128).contains(&id.len()) && !id.starts_with(['-', '.']) && id.bytes().all(is_fine)
}

fn id_in<'a>(object: &'a str, start: &str) -> Option<&'a str> {
    object.strip_prefix(start).filter(|id| is_id(id))
}

/// The device of an address such as `byo-device:<id>`, with which apps open something of it
pub fn of_address(url: &str) -> Option<&str> {
    url.strip_prefix("byo-device:").filter(|id| is_id(id))
}

#[derive(Default)]
pub struct Linked {
    tree: ObjectTree,
}

impl Linked {
    /// Take in what has come. Returns whether it was about these.
    pub fn observe(&mut self, command: &Command) -> bool {
        let (Command::Upsert { kind, .. }
        | Command::Patch { kind, .. }
        | Command::Destroy { kind, .. }) = command
        else {
            return false;
        };
        let is_ours = [DEVICE, COMPUTER, PERSON].contains(&&**kind);
        if is_ours {
            let command = std::slice::from_ref(command);
            self.tree.apply(command, str::to_owned, |_, _| ());
        }
        is_ours
    }

    /// For [`read`] and [`person_name`]
    pub fn tree(&self) -> &ObjectTree {
        &self.tree
    }

    /// Also this device
    pub fn get(&self, id: &str) -> Option<Device> {
        let object = self.tree.get(&format!("devices:{id}"))?;
        // People have such IDs, too.
        Device::of(object).filter(|_| object.kind.to_string() == DEVICE)
    }

    /// All others, own ones first, and by their names
    pub fn others(&self) -> Vec<Device> {
        let mut all = read(&self.tree);
        all.retain(|d| !d.is_this);
        all
    }

    /// Those that have something that we may use
    pub fn with(&self, service: &str) -> Vec<Device> {
        let mut all = self.others();
        all.retain(|d| match service {
            SHELL => self.has_shell(d),
            service => d.offers(service),
        });
        all.truncate(MOST);
        all
    }

    /// Whether one can sign in there
    pub fn has_shell(&self, device: &Device) -> bool {
        // One that was away since the start hasn't said anything yet, but `byo-remote` knows it.
        let is_unknown =
            device.services.is_empty() && device.may.is_none() && !device.is_unconfirmed;
        !device.is_this
            && (device.offers(SHELL) || is_unknown && self.computer_of(&device.id).is_some())
    }

    fn computers(&self) -> impl Iterator<Item = (&str, Computer)> {
        let all = self.tree.objects_of_type(COMPUTER).into_iter();
        let all = all.filter(|o| is(o, "device"));
        all.filter_map(|o| Some((text(o, "device"), Computer::of(o)?)))
    }

    /// What `byo-remote` has for a device. Those of others are only there after [`Self::add`].
    pub fn computer_of(&self, device: &str) -> Option<Computer> {
        let mut all = self.computers();
        all.find(|(d, _)| *d == device).map(|(_, c)| c)
    }

    /// The device that a computer is
    pub fn device_of(&self, computer: &str) -> Option<Device> {
        let mut all = self.computers();
        let device = all.find(|(_, c)| c.id == computer)?.0;
        self.get(device)
    }
}

/// The props of `?add` for [`COMPUTERS`], which has `byo-remote` know the device of someone else. It does nothing if that is
/// so already.
pub fn add(device: &str) -> [Prop; 1] {
    [val("device", device)]
}

/// What to say if `byo-remote` has answered with an error. `None` if it hasn't.
pub fn failure(answer: &[Prop], name: &str) -> Option<String> {
    let text = match (get(answer, "error")?, get(answer, "message")) {
        ("unhandled", _) => tr!("The service for remote connections isn’t running.").to_owned(),
        ("gone", _) => tr!("“{name}” is no longer linked with this device.", name),
        (_, Some(message)) if !message.trim().is_empty() => line(message, 300),
        _ => tr!("Couldn’t connect to “{name}”.", name),
    };
    Some(text)
}

/// The same for the answer to [`add`]. If there is no computer in it, one can't sign in there.
pub fn not_added(answer: &[Prop], name: &str) -> Option<String> {
    let is_there = get(answer, "computer").is_some();
    let other = || (!is_there).then(|| tr!("“{name}” doesn’t allow remote access.", name));
    failure(answer, name).or_else(other)
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;

    fn linked(commands: &str) -> Linked {
        let mut linked = Linked::default();
        for command in parse(commands).unwrap() {
            assert!(linked.observe(&command));
        }
        linked
    }

    fn names(all: &[Device]) -> Vec<&str> {
        all.iter().map(|d| &*d.name).collect()
    }

    #[test]
    fn who_offers_what() {
        let mut linked = linked(
            "+linked-device devices:me name=Me own this state=online services=\"shell,send\"
             +linked-device devices:b name=office own state=online kind=desktop services=\"shell,send\" may=\"shell,send\"
             +linked-device devices:a name=Laptop own state=asleep kind=laptop services=shell
             +linked-device devices:c name=\"Ana’s Mac\" person=ana state=online services=\"shell,send\" may=send
             +linked-device devices:d name=\"Ben’s PC\" person=ben state=offline services=shell may=shell
             +linked-device devices:e name=New person=eve state=online services=shell
             +linked-device devices:f name=Off own state=online services=\"shell\" may=\"\"
             +linked-device evil:x name=Evil own services=shell",
        );
        assert_eq!(names(&linked.with(SHELL)), ["Laptop", "office", "Ben’s PC"]);
        assert_eq!(names(&linked.with(SEND)), ["office", "Ana’s Mac"]);
        let away: Vec<_> = linked.with(SHELL).iter().map(Device::away).collect();
        assert_eq!(away, [Some("Asleep"), None, Some("Offline")]);
        assert!(linked.with(SHELL)[0].icon().contains("laptop"));

        for command in
            parse("@linked-device devices:a state=online -linked-device devices:b").unwrap()
        {
            linked.observe(&command);
        }
        assert!(linked.get("a").unwrap().is_online());
        assert!(linked.get("b").is_none());
        assert!(Linked::default().with(SHELL).is_empty());
    }

    #[test]
    fn lost_and_unconfirmed_ones() {
        let linked = linked(
            "+linked-device devices:a name=A own state=online services=\"shell,send,screen\" lost=locked
             +linked-device devices:b name=B own state=online services=\"shell,send\" unconfirmed
             +linked-device devices:c name=C person=ana guest state=online services=play may=play way=local rtt=1.5
             +linked-device devices:d name=D person=devices:ana rtt=x
             +linked-person devices:ana name=Ana",
        );
        assert_eq!(names(&linked.with(SHELL)), ["A"]);
        assert!(linked.with(SEND).is_empty());
        let all = read(linked.tree());
        assert_eq!(names(&all), ["A", "B", "C", "D"]);
        let usable: Vec<_> = all.iter().map(Device::is_usable).collect();
        assert_eq!(usable, [false, false, true, false]);
        assert!(all[0].is_lost && all[1].is_unconfirmed && all[2].is_guest);
        assert_eq!(
            (&*all[2].way, all[2].rtt, all[3].rtt),
            ("local", Some(1.5), None)
        );
        assert_eq!(all[2].person.as_deref(), Some("ana"));
        assert_eq!(all[3].person.as_deref(), Some("ana"));
        assert!(all[2].has("play") && all[1].has(SEND) && !all[3].has(SEND));
        assert_eq!(person_name(linked.tree(), "ana").as_deref(), Some("Ana"));
        assert_eq!(person_name(linked.tree(), "a"), None);
        assert_eq!((word_of("tv"), word_of("toaster")), ("TV", "Device"));
    }

    #[test]
    fn computers_of_devices() {
        let linked = linked(
            "+linked-device devices:a name=Laptop own state=offline
             +linked-device devices:b name=Desk own state=offline
             +remote-computer remote:c-laptop computer=laptop device=a state=connected files home=\"remote://laptop/home/ana\"
             +remote-computer remote:c-nas computer=nas address=nas state=off
             +remote-computer evil:c-desk computer=desk device=b state=connected files home=\"remote://desk/\"",
        );
        let laptop = linked.computer_of("a").unwrap();
        assert_eq!(laptop.home, Some("remote://laptop/home/ana".into()));
        assert_eq!(laptop.object, "remote:c-laptop");
        assert_eq!(linked.device_of("laptop").unwrap().id, "a");
        assert!(linked.device_of("nas").is_none() && linked.computer_of("b").is_none());
        assert_eq!(names(&linked.with(SHELL)), ["Laptop"]);
    }

    #[test]
    fn what_others_write() {
        let linked = linked(
            "+linked-device devices:a name=\"a\\nb\\e[1m\u{202e}\" +linked-device devices:b",
        );
        assert_eq!(names(&linked.others()), ["a b[1m", "Unnamed Device"]);
        assert_eq!(of_address("byo-device:abc-1"), Some("abc-1"));
        for wrong in [
            "byo-device:",
            "byo-device:-oProxy",
            "byo-device:a/b",
            "x:abc",
            "byo-device:a b",
        ] {
            assert_eq!(of_address(wrong), None, "{wrong}");
        }
        assert_eq!(failure(&[], "x"), None);
        let error = [val("error", "failed"), val("message", "No\u{1b} way.\n")];
        assert_eq!(failure(&error, "x").unwrap(), "No way.");
        assert!(not_added(&[], "x").is_some());
        assert_eq!(not_added(&[val("computer", "x")], "x"), None);
    }
}

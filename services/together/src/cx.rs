//! What all parts have in common: the time, the devices that there are, and what goes out. Nothing in here waits for
//! anything. What takes a while is [`Work`] for others, and what comes of it is a [`Done`].

use std::collections::{BTreeMap, BTreeSet, HashMap};

use byo::Prop;
use byo_kit::out::clean;
use byo_kit::page::Page;
use byo_kit::tr;

use crate::objects::{FAR, HERE, Object, Objects, is_id, local, owner};
use crate::themes::Bundle;

/// The ID of a device, without `devices:`
pub type Device = String;

/// Each has a stream of its own to each device, with rules of its own there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Feature {
    Clipboard,
    Notifications,
    Media,
    Continue,
    Settings,
    Print,
}

pub type Link = (Device, Feature);

impl Feature {
    pub const ALL: [Self; 6] = [
        Self::Clipboard,
        Self::Notifications,
        Self::Media,
        Self::Continue,
        Self::Settings,
        Self::Print,
    ];

    /// What `byo-devices` calls it
    pub fn name(self) -> &'static str {
        match self {
            Self::Clipboard => "clipboard",
            Self::Notifications => "notifications",
            Self::Media => "media",
            Self::Continue => "continue",
            Self::Settings => "settings",
            Self::Print => "print",
        }
    }

    /// What is observed there
    pub fn types(self) -> &'static [&'static str] {
        match self {
            Self::Clipboard => &["shared-clipboard"],
            Self::Notifications => &["notification", "action", "device-use"],
            Self::Media => &["media-player"],
            Self::Continue => &["shared-activity"],
            Self::Settings => &["shared-settings"],
            Self::Print => &["printer", "shared-printing"],
        }
    }

    /// Whether a device that several people use, such as a TV, has it as well
    fn is_for_shared(self) -> bool {
        matches!(self, Self::Media | Self::Print)
    }
}

/// Another device, as `byo-devices` says. Nothing here is from the device itself.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Peer {
    pub name: String,
    /// `laptop`, `phone` and so on
    pub kind: String,
    pub is_own: bool,
    pub is_shared: bool,
    pub is_family: bool,
    pub is_online: bool,
    /// Someone has lost it.
    pub is_lost: bool,
    /// Nobody has confirmed here yet that it is ours.
    pub is_unconfirmed: bool,
    /// What we may do there without anybody being asked
    pub granted: BTreeSet<Feature>,
}

/// What people have chosen in the domain `together`
#[derive(Debug, Clone, PartialEq)]
pub struct Choices {
    off: BTreeSet<Feature>,
    /// Names or IDs of apps whose notifications stay where they are, in lowercase
    pub quiet_apps: Vec<String>,
}

impl Default for Choices {
    /// Notifications say so much about someone that they stay where they are until someone chooses otherwise.
    fn default() -> Self {
        Self {
            off: BTreeSet::from([Feature::Notifications]),
            quiet_apps: Vec::new(),
        }
    }
}

impl Choices {
    pub fn has(&self, feature: Feature) -> bool {
        !self.off.contains(&feature)
    }

    pub fn set(&mut self, feature: Feature, is_on: bool) {
        match is_on {
            true => self.off.remove(&feature),
            false => self.off.insert(feature),
        };
    }
}

/// With which devices settings are the same
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Partners {
    /// The settings are only for this device. Others can still ask for them.
    #[default]
    Nobody,
    Everyone,
    /// While its settings are fetched for the first time
    Only(Device),
}

/// What others have to do, as it takes a while or touches files
#[derive(Debug)]
pub enum Work {
    /// Open a stream with what `?pass` was answered with.
    Open(Link, u64, Vec<Prop>),
    Close(Link, u64),
    /// Read a file that someone has copied.
    Read(u64, String, u64),
    /// Put data into shared memory, for whoever pastes it.
    Stash(u64, Vec<u8>),
    /// Remember something on the disk.
    Save(&'static str, String),
    /// Find out which contents a file has.
    Hash(String),
    /// A part of a file that was hashed before, for the request with that number
    ReadFile {
        seq: u64,
        name: String,
        at: u64,
    },
    /// Put a part of a file from another device into our folder.
    KeepPart(Part),
    /// Look at the themes in the person's folder.
    Themes,
    Install(String, Bundle),
    /// Remove all files from other devices but these.
    Tidy(BTreeSet<String>),
    /// Keep the settings as they were.
    BackUp,
    /// Open a PDF that will be printed on another device.
    OpenPdf(u64, String),
    ReadPdf(u64, u64),
    ClosePdf(u64),
    /// Keep a part of one that will be printed here.
    KeepPdf {
        job: String,
        at: u64,
        data: Vec<u8>,
    },
    PrintPdf(crate::lp::Job),
    DropPdf(String),
    /// The computer may sleep now.
    MaySleep,
}

/// A part of a file from another device
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub name: String,
    pub at: u64,
    pub data: Vec<u8>,
    /// It is the last one, so one can check whether all of it is right.
    pub is_last: bool,
}

#[derive(Debug)]
pub enum Done {
    Read(u64, Result<Vec<u8>, &'static str>),
    Stash(u64, Option<String>),
    /// The path, and the name that the file has for all devices, see `themes.rs`
    Hash(String, Option<String>),
    ReadFile(u64, Option<(u64, Vec<u8>)>),
    /// The name, and the path once it is complete
    KeepPart(String, Result<Option<String>, ()>),
    Themes(BTreeMap<String, Bundle>),
    Install(String, bool),
    BackUp(bool),
    /// How large it is
    OpenPdf(u64, Result<u64, &'static str>),
    ReadPdf(u64, u64, Option<Vec<u8>>),
    /// How much of it is there now
    KeepPdf(String, Option<u64>),
    PrintPdf(String, Result<(), &'static str>),
}

/// How long answers are waited for before nobody cares about them any more
const FORGET: u64 = 180_000;

pub struct Cx {
    /// In milliseconds. It goes on while the computer sleeps, and never back.
    pub now: u64,
    /// In milliseconds since 1970, if the clock is right
    pub clock: i64,
    /// Our name
    pub client: String,
    pub here: Page,
    there: BTreeMap<Link, Page>,
    /// Ours
    pub objects: Objects,
    far: BTreeMap<Link, Objects>,
    pub devices: BTreeMap<Device, Peer>,
    /// Which one this is
    pub me: Device,
    /// The kind of this device, such as `laptop`
    pub kind: String,
    pub choices: Choices,
    pub partners: Partners,
    pub work: Vec<Work>,
    next: u64,
    /// Whom each number was sent to. Nobody can answer what someone else was asked.
    asked: HashMap<u64, (Option<Link>, u64)>,
    /// When something has to be done, each until then
    wakes: BTreeSet<u64>,
}

impl Cx {
    pub fn new(client: String) -> Self {
        Self {
            now: 0,
            clock: 0,
            client,
            here: Page::new(()),
            there: BTreeMap::new(),
            objects: Objects::new(HERE),
            far: BTreeMap::new(),
            devices: BTreeMap::new(),
            me: String::new(),
            kind: String::new(),
            choices: Choices::default(),
            partners: Partners::default(),
            work: Vec::new(),
            next: 0,
            asked: HashMap::new(),
            wakes: BTreeSet::new(),
        }
    }

    // -- Time -------------------------------------------------------------------

    /// Have all parts look again at that time.
    pub fn wake_at(&mut self, at: u64) {
        self.wakes.insert(at);
    }

    /// The next time, without those that are over. What was asked for stays, whatever else is heard before.
    pub fn next_wake(&self) -> Option<u64> {
        self.wakes.first().copied()
    }

    /// All of them up to now are being done.
    pub fn woke_up(&mut self) {
        self.wakes = self.wakes.split_off(&(self.now + 1));
    }

    // -- Asking -----------------------------------------------------------------

    pub fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    pub fn ask(&mut self, kind: &str, target: &str, props: &[Prop]) -> u64 {
        let seq = self.number();
        self.asked.insert(seq, (None, self.now));
        self.here.write(|em| em.request(kind, seq, target, props));
        seq
    }

    /// `None` if there is no connection.
    pub fn ask_there(
        &mut self,
        device: &str,
        feature: Feature,
        kind: &str,
        target: &str,
        props: &[Prop],
    ) -> Option<u64> {
        let seq = self.number();
        let page = self.there(device, feature).filter(|_| is_id(target))?;
        page.write(|em| em.request(kind, seq, target, props));
        let link = (device.to_owned(), feature);
        self.asked.insert(seq, (Some(link), self.now));
        Some(seq)
    }

    pub fn event_there(
        &mut self,
        device: &str,
        feature: Feature,
        kind: &str,
        target: &str,
        props: &[Prop],
    ) -> bool {
        let seq = self.number();
        let Some(page) = self.there(device, feature).filter(|_| is_id(target)) else {
            return false;
        };
        page.write(|em| em.event(kind, seq, target, props));
        true
    }

    /// Whether this answer is from where the question went. It counts once.
    pub fn is_answer(&mut self, seq: u64, from: Option<&Link>) -> bool {
        match self.asked.get(&seq) {
            Some((asked, _)) if asked.as_ref() == from => self.asked.remove(&seq).is_some(),
            _ => false,
        }
    }

    pub fn answer(&mut self, kind: &str, seq: u64, props: &[Prop]) {
        self.here.write(|em| em.response(kind, seq, props));
    }

    pub fn forget_old(&mut self) {
        let now = self.now;
        self.asked.retain(|_, (_, at)| *at + FORGET > now);
    }

    // -- Other devices ----------------------------------------------------------

    pub fn there(&mut self, device: &str, feature: Feature) -> Option<&mut Page> {
        self.there.get_mut(&(device.to_owned(), feature))
    }

    pub fn is_open(&self, device: &str, feature: Feature) -> bool {
        self.there.contains_key(&(device.to_owned(), feature))
    }

    /// The devices with an open stream for that
    pub fn open(&self, feature: Feature) -> Vec<Device> {
        let all = self.there.keys().filter(|(_, f)| *f == feature);
        all.map(|(device, _)| device.clone()).collect()
    }

    pub fn far(&self, device: &str, feature: Feature) -> Option<&Objects> {
        self.far.get(&(device.to_owned(), feature))
    }

    pub fn far_mut(&mut self, link: &Link) -> Option<&mut Objects> {
        self.far.get_mut(link)
    }

    pub fn add_link(&mut self, link: Link) {
        let mut page = Page::new(());
        page.write(|em| em.observe_many(link.1.types()));
        self.there.insert(link.clone(), page);
        self.far.insert(link, Objects::new(FAR));
    }

    pub fn remove_link(&mut self, link: &Link) {
        self.there.remove(link);
        self.far.remove(link);
        self.asked
            .retain(|_, (from, _)| from.as_ref() != Some(link));
    }

    /// What has to be sent to each device
    pub fn take_there(&mut self) -> Vec<(Link, Vec<u8>)> {
        let all = self
            .there
            .iter_mut()
            .filter(|(_, p)| !p.commands.is_empty());
        all.map(|(link, page)| {
            (
                link.clone(),
                std::mem::replace(page, Page::new(())).commands,
            )
        })
        .collect()
    }

    /// What has to be sent to our own orchestrator. A page remembers all that is put on it, so it begins with a new one.
    pub fn take_here(&mut self) -> Vec<u8> {
        std::mem::replace(&mut self.here, Page::new(())).commands
    }

    /// Whether there should be a stream to it. Nothing here may lead to a question there that nobody has asked for.
    pub fn may_link(&self, device: &str, feature: Feature) -> bool {
        let Some(peer) = self.devices.get(device) else {
            return false;
        };
        let is_right = match peer.is_own {
            true => !peer.is_shared || feature.is_for_shared(),
            // Printers are for everyone at home, all else is only between one's own.
            false => peer.is_family && feature == Feature::Print,
        };
        let (is_partner, is_chosen) = match &self.partners {
            // Someone has just chosen the settings of that device, so it may ask about that.
            Partners::Only(partner) if feature == Feature::Settings => (partner == device, true),
            Partners::Nobody if feature == Feature::Settings => (false, false),
            _ => (true, false),
        };
        let is_granted = is_chosen || peer.granted.contains(&feature);
        // That switch is about our own ones. Theirs is on the other device.
        let is_on = feature == Feature::Notifications || self.choices.has(feature);
        is_right && is_partner && is_granted && peer.is_online && is_on
    }

    pub fn name(&self, device: &str) -> String {
        let name = self.devices.get(device).map(|d| d.name.as_str());
        name.filter(|n| !n.is_empty())
            .unwrap_or(tr!("Another Device"))
            .to_owned()
    }

    /// Read `linked-device` objects.
    pub fn read_devices(&mut self) {
        let mut all = BTreeMap::new();
        for (id, object) in self.objects.of("linked-device") {
            let id = local(id).to_owned();
            if !is_device(&id) {
                continue;
            }
            if object.has("this") {
                self.me = id;
                self.kind = object.text("kind").to_owned();
                continue;
            }
            let person = object.text("person");
            let mut people = self.objects.of("linked-person").into_iter();
            let person = people.find(|(id, _)| !person.is_empty() && local(id) == local(person));
            let groups = person.map(|(_, p)| p.text("groups")).unwrap_or_default();
            let mut groups = groups.split([' ', ',', '\n']);
            let granted = object.text("granted");
            let is_granted = |f: &Feature| granted.split([' ', ',', '\n']).any(|g| g == f.name());
            let peer = Peer {
                name: line(object.text("name"), 60),
                kind: object.text("kind").to_owned(),
                is_own: object.has("own"),
                is_shared: object.has("shared"),
                is_family: groups.any(|g| local(g) == "family"),
                // Whoever has a lost one gets nothing, also if it is about to be locked.
                is_online: object.text("state") == "online" && !object.has("lost"),
                is_lost: object.has("lost"),
                is_unconfirmed: object.has("unconfirmed"),
                granted: Feature::ALL.into_iter().filter(is_granted).collect(),
            };
            all.insert(id, peer);
        }
        self.devices = all;
    }

    // -- Objects of our own orchestrator ----------------------------------------

    pub fn is_ours(&self, id: &str) -> bool {
        owner(id) == self.client
    }

    /// The part of the ID after our name, if it is one of our objects
    pub fn own<'a>(&self, id: &'a str) -> Option<&'a str> {
        match id.split_once(':') {
            Some((client, id)) => (client == self.client).then_some(id),
            None => Some(id),
        }
    }

    pub fn first(&self, kind: &str) -> Option<(&String, &Object)> {
        self.objects.of(kind).into_iter().next()
    }

    /// The person that things from other devices are for. If several use this computer at once, that is the first one.
    pub fn seat(&self) -> String {
        let first = self.first("seat").map(|(id, _)| id.clone());
        first.unwrap_or_else(|| "compositor:seat".into())
    }

    /// Whether someone else could see the screen, or nobody has unlocked it
    pub fn is_watched(&self) -> bool {
        let kinds = ["lock", "screen-recording", "screen-copy"];
        kinds.iter().any(|kind| self.first(kind).is_some())
    }
}

fn is_device(id: &str) -> bool {
    let is_fine = |c: char| c.is_ascii_alphanumeric() || "_-".contains(c);
    (1..=100).contains(&id.len()) && id.chars().all(is_fine)
}

/// A single line of text from elsewhere
pub fn line(text: &str, limit: usize) -> String {
    let text = clean(text, limit * 2).replace('\n', " ");
    text.trim().chars().take(limit).collect()
}

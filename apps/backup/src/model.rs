//! What `byo-backup` and `byo-devices` say, as the app needs it. See `services/backup/BACKUP.md`.

use byo::tree::ObjectTree;
use byo_kit::objects::{Object, is, text};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Main {
    pub is_there: bool,
    /// restic isn't installed, or is too old for other devices.
    pub is_missing: bool,
    pub is_old: bool,
    pub is_automatic: bool,
    pub paused_until: Option<i64>,
    pub is_sealed: bool,
    pub is_measuring: bool,
    /// How much is backed up, if that is known
    pub size: Option<(u64, usize)>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Place {
    pub id: String,
    pub name: String,
    pub kind: String,
    /// The ID of the one that it is on, if it is on another device
    pub device: String,
    pub state: String,
    pub message: String,
    pub first: Option<i64>,
    pub last: Option<i64>,
    pub next: Option<i64>,
    pub count: usize,
    pub newest: String,
    pub home: String,
    pub size: u64,
    pub progress: Option<u8>,
    pub space: Option<(u64, u64)>,
    pub unread: usize,
    pub lost: usize,
    /// It only waits because the network may cost something.
    pub is_metered: bool,
}

impl Place {
    pub fn is_read_only(&self) -> bool {
        self.state == "read-only"
    }

    pub fn is_running(&self) -> bool {
        self.state == "running"
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rule {
    pub id: String,
    pub name: String,
    pub bytes: u64,
    pub is_choice: bool,
    pub is_included: bool,
}

/// What a device stores here
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Kept {
    pub device: String,
    pub name: String,
    pub bytes: u64,
    pub seen: i64,
    /// Days on which something was deleted: the number, the time, and how many files
    pub deleted: Vec<(u32, i64, usize)>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Offer {
    pub id: String,
    pub to: String,
    pub name: String,
    pub quota: u64,
    pub used: u64,
    pub folder: String,
    pub message: String,
    pub is_away: bool,
    pub kept: Vec<Kept>,
}

/// Another device that is linked with this one
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub person: String,
    pub is_own: bool,
    pub is_online: bool,
    /// It stores backups of others, or can.
    pub has_storage: bool,
    pub recovery: Recovery,
}

/// Who can read the backups that a device of ours stores, if all others are lost
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Recovery {
    /// After how many days a new device can, or `never`. Nothing if the device doesn't say it
    pub after: String,
    /// It can't be changed from here.
    pub is_fixed: bool,
    /// The new device that wants to do that now, or can
    pub reader: String,
}

/// A device from before our account was recovered on this one
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Before {
    pub id: String,
    pub name: String,
    pub is_online: bool,
    /// `never`, `possible`, `waiting`, `ready` or `refused`
    pub reading: String,
    pub days: usize,
    pub until: i64,
}

impl Device {
    /// Whether backups could go there. Of one's own devices, only computers have space for them.
    pub fn can_store(&self) -> bool {
        self.has_storage && (!self.is_own || matches!(&*self.kind, "desktop" | "laptop" | "server"))
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Model {
    pub main: Main,
    pub places: Vec<Place>,
    pub rules: Vec<Rule>,
    /// What people leave out, and what they have added
    pub paths: Vec<String>,
    pub folders: Vec<String>,
    pub offers: Vec<Offer>,
    pub devices: Vec<Device>,
    pub before: Vec<Before>,
    /// The ID of this device, if it is linked with others
    pub this: String,
    pub own_recovery: Recovery,
    /// IDs and names
    pub people: Vec<(String, String)>,
}

pub const TYPES: [&str; 7] = [
    "backup",
    "backup-place",
    "backup-rule",
    "backup-offer",
    "backup-source",
    "linked-device",
    "linked-person",
];

fn number<T: std::str::FromStr + Default>(object: &Object, name: &str) -> T {
    text(object, name).parse().unwrap_or_default()
}

fn time(object: &Object, name: &str) -> Option<i64> {
    text(object, name).parse().ok()
}

fn local(object: &Object) -> String {
    object.id.rsplit(':').next().unwrap_or_default().to_owned()
}

/// Whether a list of words has the one for storing backups
fn has_store(object: &Object, name: &str) -> bool {
    let mut words = text(object, name).split(|c: char| c.is_whitespace() || c == ',');
    words.any(|w| w == "store")
}

fn lines(object: &Object, name: &str) -> Vec<String> {
    text(object, name).lines().map(str::to_owned).collect()
}

fn recovery(object: &Object) -> Recovery {
    Recovery {
        after: text(object, "backup-recovery").to_owned(),
        is_fixed: is(object, "backup-recovery-fixed"),
        reader: text(object, "reading").to_owned(),
    }
}

fn place(object: &Object) -> Place {
    let of = |name| text(object, name).to_owned();
    Place {
        id: of("place"),
        name: of("name"),
        kind: of("kind"),
        device: of("device"),
        state: of("state"),
        message: of("message"),
        first: time(object, "first"),
        last: time(object, "last"),
        next: time(object, "next"),
        count: number(object, "count"),
        newest: of("newest"),
        home: of("home"),
        size: number(object, "size"),
        progress: text(object, "progress").parse().ok(),
        space: is(object, "total").then(|| (number(object, "free"), number(object, "total"))),
        unread: number(object, "unread"),
        lost: number(object, "lost"),
        is_metered: is(object, "metered"),
    }
}

fn offer(object: &Object) -> Offer {
    let of = |name| text(object, name).to_owned();
    let (names, sizes, seen) = (
        lines(object, "names"),
        lines(object, "sizes"),
        lines(object, "seen"),
    );
    let deleted = lines(object, "deleted");
    let day = |line: &String, device: &str| -> Option<(u32, i64, usize)> {
        let mut words = line.strip_prefix(device)?.strip_prefix(' ')?.split(' ');
        let mut next = || words.next();
        Some((
            next()?.parse().ok()?,
            next()?.parse().ok()?,
            next()?.parse().ok()?,
        ))
    };
    let devices = lines(object, "devices").into_iter().enumerate();
    let kept = devices.map(|(i, device)| Kept {
        name: names.get(i).cloned().unwrap_or_default(),
        bytes: sizes.get(i).and_then(|s| s.parse().ok()).unwrap_or(0),
        seen: seen.get(i).and_then(|s| s.parse().ok()).unwrap_or(0),
        deleted: deleted.iter().filter_map(|l| day(l, &device)).collect(),
        device,
    });
    Offer {
        id: of("offer"),
        to: of("to"),
        name: of("name"),
        quota: number(object, "quota"),
        used: number(object, "used"),
        folder: of("folder"),
        message: of("message"),
        is_away: is(object, "away"),
        kept: kept.collect(),
    }
}

impl Model {
    pub fn read(tree: &ObjectTree) -> Self {
        let mut model = Self::default();
        if let Some(main) = tree.objects_of_type("backup").first() {
            model.main = Main {
                is_there: true,
                is_missing: is(main, "missing"),
                is_old: is(main, "old"),
                is_automatic: is(main, "automatic"),
                paused_until: time(main, "paused-until"),
                is_sealed: is(main, "sealed"),
                is_measuring: is(main, "measuring"),
                size: is(main, "size").then(|| (number(main, "size"), number(main, "files"))),
            };
        }
        let places = tree.objects_of_type("backup-place");
        model.places = places.into_iter().map(place).collect();
        for rule in tree.objects_of_type("backup-rule") {
            if text(rule, "rule") == "own" {
                model.paths = lines(rule, "paths");
                model.folders = lines(rule, "folders");
            }
            model.rules.push(Rule {
                id: text(rule, "rule").to_owned(),
                name: text(rule, "name").to_owned(),
                bytes: number(rule, "bytes"),
                is_choice: is(rule, "choice"),
                is_included: is(rule, "included"),
            });
        }
        model.offers = tree
            .objects_of_type("backup-offer")
            .into_iter()
            .map(offer)
            .collect();
        let devices = tree.objects_of_type("linked-device");
        if let Some(this) = devices.iter().find(|d| is(d, "this")) {
            (model.this, model.own_recovery) = (local(this), recovery(this));
        }
        let before = tree.objects_of_type("backup-source").into_iter();
        let before = before.map(|b| Before {
            id: text(b, "device").to_owned(),
            name: text(b, "name").to_owned(),
            is_online: text(b, "state") == "online",
            reading: text(b, "reading").to_owned(),
            days: number(b, "days"),
            until: number(b, "until"),
        });
        model.before = before.collect();
        let devices = devices.into_iter().filter(|d| !is(d, "this"));
        let devices = devices.map(|d| Device {
            id: local(d),
            name: text(d, "name").to_owned(),
            kind: text(d, "kind").to_owned(),
            person: text(d, "person").to_owned(),
            is_own: is(d, "own"),
            is_online: text(d, "state") == "online",
            // `may` isn't there until both have talked.
            has_storage: has_store(d, "services") && (!is(d, "may") || has_store(d, "may")),
            recovery: recovery(d),
        });
        model.devices = devices.collect();
        // Those that can be used now first, and then one's own
        model
            .devices
            .sort_by_key(|d| (!d.is_online, !d.is_own, d.name.to_lowercase()));
        let people = tree.objects_of_type("linked-person").into_iter();
        let people = people.filter(|p| text(p, "state") == "accepted");
        model.people = people
            .map(|p| (local(p), text(p, "name").to_owned()))
            .collect();
        model.people.sort_by_key(|(_, name)| name.to_lowercase());
        model
    }

    /// Whether there is already a place for the backups of this computer
    pub fn has_backups(&self) -> bool {
        self.places.iter().any(|p| !p.is_read_only())
    }

    pub fn device(&self, id: &str) -> Option<&Device> {
        self.devices.iter().find(|d| d.id == id)
    }

    pub fn person(&self, id: &str) -> &str {
        let person = self.people.iter().find(|(i, _)| i == id);
        person.map_or("", |(_, name)| name)
    }
}

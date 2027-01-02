//! Shows backups, sets them up, and restores files.
//!
//! `byo-backup` does all of it, see `services/backup/BACKUP.md`. This only shows its objects, and asks it for things.

mod draw;
mod kit;
mod model;
mod settings;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::sync::mpsc;

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer};
use byo_kit::component::{self, Component, Installer, list};
use byo_kit::formats::{self, bytes};
use byo_kit::out::{Image, SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::routes;
use byo_kit::settings::{Heard, Settings};
use byo_kit::{tr, trn};
use kit::Kit;
use model::{Before, Device, Model, Place, TYPES};

const APP: &str = "org.byo.Backups";
const SERVICE: &str = "backup:backups";
const LINK: &str = "devices:link";
/// The devices of the account, as those who can use storage
const OWN: &str = "own";
const DAY: &str = "86400";
const GB: u64 = 1_000_000_000;

static COMPONENT: LazyLock<&Component> = LazyLock::new(|| list::component("restic"));

/// What is at the side
#[derive(Debug, Clone, PartialEq)]
enum Shown {
    Place(String),
    Add,
    Files,
    Offers,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Disk {
    path: String,
    name: String,
    free: u64,
    size: u64,
}

/// The backup of a computer that is on another device
#[derive(Debug, Clone, PartialEq)]
struct Stored {
    of: String,
    name: String,
    bytes: u64,
    seen: i64,
}

/// What we know about backups on another device
#[derive(Debug, Clone, PartialEq)]
enum Source {
    Asked,
    Failed(String),
    Found(Space),
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Space {
    /// Nothing if none was offered yet
    quota: u64,
    free: u64,
    stores: Vec<Stored>,
}

/// What is decided before the first backup to one of our own devices
#[derive(Debug, Clone, PartialEq)]
struct SetUp {
    device: String,
    /// After how many days a new device can read it, if that can be chosen from here
    recovery: Option<String>,
}

/// Files as they were
#[derive(Debug, Default)]
struct Look {
    place: String,
    /// The folder that is shown, such as `backup:/disk/2026-03-01 12.00.00/home/ana`
    path: String,
    /// When it was different, and what it is called then, the oldest one first
    moments: Vec<(i64, String)>,
    at: usize,
    /// Where the slider is while someone moves it
    dragged: Option<usize>,
    is_asking: bool,
    selected: Vec<String>,
}

/// What was chosen for a new offer. `disk` is the number of one, or nothing for this computer.
#[derive(Debug, Clone, PartialEq)]
struct Offering {
    to: String,
    size: u64,
    disk: String,
}

/// What was asked for
enum Asked {
    Disks,
    Space(String),
    /// With what it was, as it may need a password
    Added(Vec<Prop>),
    Moments(String),
    Restored,
    Kit,
    Password,
    Offered,
    /// What `byo-devices` has to do, and what to say if it doesn't
    Link(&'static str),
    /// Something of which one only hears if it fails
    Other(&'static str),
}

/// What an `alert` is about
#[derive(Debug, Clone, PartialEq)]
enum Question {
    Remove(String),
    RestoreAll(String),
    /// One of one's own for new backups
    Password,
    /// The one of a backup from elsewhere
    Unlock(Vec<Prop>),
    Quota(String),
    Withdraw(String),
    Undo(String, String, u32),
    Forget(String, String),
    Note,
}

/// What a folder is chosen for
#[derive(Debug, Clone, PartialEq)]
enum Choosing {
    Place,
    Source,
    LeaveOut,
    Include,
    RestoreTo(Vec<String>),
}

enum Input {
    Commands(Vec<Command>),
    Component(component::News),
    Gone,
}

struct App {
    out: SharedOut,
    is_open: bool,
    is_full: bool,
    /// What there is at the side is shown, if there isn't space for both.
    is_choosing: bool,
    tree: ObjectTree,
    model: Model,
    shown: Shown,
    installer: Installer,
    settings: Settings,
    disks: Vec<Disk>,
    sources: Vec<(String, Source)>,
    is_adding: bool,
    is_restoring: bool,
    look: Option<Look>,
    question: Option<Question>,
    choosing: Option<Choosing>,
    offering: Option<Offering>,
    setup: Option<SetUp>,
    /// What was chosen in it, until the place is there
    recovery_after: Option<String>,
    /// How often something that was chosen didn't work
    failures: usize,
    kit: Option<(Kit, Option<Image>)>,
    /// The dialog for printing or saving it
    paper: Option<[&'static str; 2]>,
    folder: PathBuf,
    opener: Option<String>,
    asked: HashMap<u64, Asked>,
    next: u64,
    drawn: draw::Drawn,
}

/// `undo-1-2` is about the second device of the first offer or so.
fn indexes_of(id: &str, start: &str) -> Option<(usize, usize)> {
    let (a, b) = id.strip_prefix(start)?.split_once('-')?;
    Some((a.parse().ok()?, b.parse().ok()?))
}

fn index_of(id: &str, start: &str) -> Option<usize> {
    id.strip_prefix(start)?.parse().ok()
}

fn lines<'a>(props: &'a [Prop], name: &str) -> Vec<&'a str> {
    get(props, name).unwrap_or_default().lines().collect()
}

/// The number in a line, or 0 if there is none
fn number_at<T: std::str::FromStr + Default>(lines: &[&str], at: usize) -> T {
    let text = lines.get(at).copied().unwrap_or_default();
    text.parse().unwrap_or_default()
}

/// The snapshot that something is in, and where it was. `None` for a list of snapshots
fn parts_of(address: &str) -> Option<(&str, &str)> {
    let rest = address.strip_prefix("backup:/")?;
    let (_, rest) = rest.split_once('/')?;
    let at = rest.find('/').unwrap_or(rest.len());
    let (snapshot, path) = rest.split_at(at);
    let path = if path.is_empty() { "/" } else { path };
    (!snapshot.is_empty()).then_some((snapshot, path))
}

impl App {
    fn new(out: SharedOut, folder: PathBuf) -> Self {
        out.batch(|em| {
            em.observe_many(&TYPES)?;
            em.observe_many(&["opener", "storage"])?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let settings = Settings::new(
            byo_kit::here!(),
            settings::DOMAIN,
            APP,
            byo_kit::tr_later!("Backups"),
            &settings::CARDS,
        );
        formats::observe(&out);
        settings.start(&out);
        Self {
            out,
            is_open: false,
            is_full: false,
            is_choosing: false,
            tree: ObjectTree::new(),
            model: Model::default(),
            shown: Shown::Add,
            installer: Installer::new(&COMPONENT, APP),
            settings,
            disks: Vec::new(),
            sources: Vec::new(),
            is_adding: false,
            is_restoring: false,
            look: None,
            question: None,
            choosing: None,
            offering: None,
            setup: None,
            recovery_after: None,
            failures: 0,
            kit: None,
            paper: None,
            folder,
            opener: None,
            asked: HashMap::new(),
            next: 0,
            drawn: draw::Drawn::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn show(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.page(draw::window);
        self.draw();
    }

    fn close(&mut self) {
        self.end_look();
        self.end_question();
        self.end_choosing();
        self.end_offering();
        self.end_setup();
        self.end_kit();
        self.settings.close(&self.out);
        self.is_open = false;
        self.drawn = draw::Drawn::default();
        self.page(|page| {
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
    }

    fn draw(&mut self) {
        if !self.is_open {
            return;
        }
        let mut page = Page::new(());
        // It is only away while someone looks at the rest.
        let mut drawn = std::mem::take(&mut self.drawn);
        drawn.update(self, &mut page);
        self.drawn = drawn;
        page.send(&self.out);
    }

    // -- What there is ------------------------------------------------------------------

    fn with_id(&self, id: &str) -> Option<&Place> {
        self.model.places.iter().find(|p| p.id == id)
    }

    fn shown(&self) -> Shown {
        self.shown.clone()
    }

    fn place(&self) -> Option<&Place> {
        match &self.shown {
            Shown::Place(id) => self.with_id(id),
            _ => None,
        }
    }

    fn sides(&self) -> Vec<Shown> {
        let places = self.model.places.iter().map(|p| Shown::Place(p.id.clone()));
        let offers = (!self.model.offers.is_empty()).then_some(Shown::Offers);
        let rest = [Shown::Add, Shown::Files].into_iter().chain(offers);
        places.chain(rest).collect()
    }

    /// Whether there is anyone who could store something here
    fn has_others(&self) -> bool {
        !self.model.people.is_empty() || self.model.devices.iter().any(|d| d.is_own)
    }

    fn source(&self, device: &str) -> Option<&Source> {
        let found = self.sources.iter().find(|(id, _)| id == device);
        found.map(|(_, source)| source)
    }

    /// Whether backups can go to a device now. One's own don't have to offer anything before.
    fn has_space(&self, device: &Device) -> bool {
        let Some(Source::Found(space)) = self.source(&device.id) else {
            return false;
        };
        let is_enough = space.quota > 0 || (device.is_own && space.free >= GB);
        is_enough && device.is_online && !self.model.main.is_old
    }

    fn name_of(&self, device: &str) -> &str {
        let before = self.model.before.iter().find(|b| b.id == device);
        let device = self.model.device(device).map(|d| &*d.name);
        device.or(before.map(|b| &*b.name)).unwrap_or_default()
    }

    /// Ask how much space there is on other devices, and whose backups they have, once for each.
    fn look_for_space(&mut self) {
        let model = &self.model;
        let devices = model
            .devices
            .iter()
            .filter(|d| d.is_online && d.can_store());
        let is_ready = |b: &&Before| b.is_online && b.reading == "ready";
        let before = model.before.iter().filter(is_ready).map(|b| &b.id);
        let all: Vec<String> = devices.map(|d| &d.id).chain(before).cloned().collect();
        // Those that come back are asked again.
        self.sources.retain(|(id, _)| all.contains(id));
        let main = &self.model.main;
        let can_ask = main.is_there && !main.is_missing && !main.is_old;
        if !can_ask || !self.is_open || self.shown != Shown::Add {
            return;
        }
        for device in all {
            if self.source(&device).is_none() {
                self.sources.push((device.clone(), Source::Asked));
                let props = [val("device", &*device), val("name", self.name_of(&device))];
                self.ask(SERVICE, "space", &props, Asked::Space(device));
            }
        }
    }

    /// Those who don't have storage here yet: IDs and names
    fn can_get_offers(&self) -> Vec<(String, String)> {
        let own = self.model.devices.iter().any(|d| d.is_own);
        let own = own.then(|| (OWN.to_owned(), tr!("My Devices").to_owned()));
        let all = own.into_iter().chain(self.model.people.iter().cloned());
        all.filter(|(id, _)| self.model.offers.iter().all(|o| o.to != *id))
            .collect()
    }

    /// Look at what `byo-backup` and others say.
    fn learn(&mut self) {
        let was_there = self.model.main.is_there;
        let was_empty = self.model.places.is_empty();
        let had_offers = !self.model.offers.is_empty();
        self.model = Model::read(&self.tree);
        let is_gone = matches!(&self.shown, Shown::Place(id) if self.with_id(id).is_none());
        let is_gone =
            is_gone || (self.shown == Shown::Offers && had_offers && self.model.offers.is_empty());
        let is_first = was_empty && self.shown == Shown::Add && !self.is_adding;
        if is_gone || is_first {
            let first = self.model.places.first();
            self.shown = first.map_or(Shown::Add, |p| Shown::Place(p.id.clone()));
        }
        if is_gone {
            self.end_look();
        }
        if self.model.main.is_there && !was_there {
            self.ask_for_disks();
        }
        self.look_for_space();
        self.draw();
    }

    /// The files of a backup aren't in it, as their paths are nothing for addresses.
    fn route(&self) -> String {
        match &self.shown {
            Shown::Place(id) => routes::of(["locations", id]),
            Shown::Add => routes::of(["add"]),
            Shown::Files => routes::of(["files"]),
            Shown::Offers => routes::of(["offers"]),
        }
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn navigate(&mut self, route: &str) -> bool {
        let Some(parts) = routes::parts(route) else {
            return false;
        };
        let parts: Vec<_> = parts.iter().map(String::as_str).collect();
        let shown = match parts.as_slice() {
            [] => self.sides().into_iter().next(),
            ["locations", id] => Some(Shown::Place((*id).to_owned())),
            ["add"] => Some(Shown::Add),
            ["files"] => Some(Shown::Files),
            ["offers"] => Some(Shown::Offers),
            _ => None,
        };
        let Some(shown) = shown.filter(|s| self.sides().contains(s)) else {
            return false;
        };
        self.select(shown);
        true
    }

    fn select(&mut self, shown: Shown) {
        self.end_look();
        match shown {
            Shown::Add => self.ask_for_disks(),
            // It takes a while, so only if someone wants to know it.
            Shown::Files if !self.model.main.is_measuring => self.say("measure", &[]),
            _ => {}
        }
        self.shown = shown;
        self.is_choosing = false;
        self.sources.retain(|(_, s)| *s == Source::Asked);
        self.look_for_space();
        self.draw();
    }

    fn ask(&mut self, target: &str, kind: &str, props: &[Prop], asked: Asked) {
        self.next += 1;
        self.asked.insert(self.next, asked);
        let seq = self.next;
        self.out.batch(|em| em.request(kind, seq, target, props));
    }

    fn say(&self, kind: &str, props: &[Prop]) {
        self.page(|page| page.message(kind, SERVICE, props));
    }

    fn ask_for_disks(&mut self) {
        if self.model.main.is_there && !self.asked.values().any(|a| matches!(a, Asked::Disks)) {
            self.ask(SERVICE, "disks", &[], Asked::Disks);
        }
    }

    fn answer(&mut self, asked: Asked, props: &[Prop]) {
        let word = get(props, "error");
        let error = word.map(|_| match get(props, "message") {
            Some(message) => message.to_owned(),
            None => tr!("The backup service isn’t responding.").to_owned(),
        });
        match (asked, error) {
            (Asked::Disks, None) => {
                let (names, free) = (lines(props, "names"), lines(props, "free"));
                let sizes = lines(props, "sizes");
                let paths = lines(props, "paths").into_iter().enumerate();
                let disks = paths.map(|(i, path)| Disk {
                    path: path.to_owned(),
                    name: names.get(i).copied().unwrap_or(path).to_owned(),
                    free: number_at(&free, i),
                    size: number_at(&sizes, i),
                });
                let disks: Vec<Disk> = disks.collect();
                // The sheet knows them by their numbers.
                if self.offering.is_none() {
                    self.disks = disks;
                }
            }
            (Asked::Disks, Some(_)) => {}
            (Asked::Space(device), error) => {
                let found = match error {
                    Some(error) => Source::Failed(error),
                    None => {
                        let (names, sizes) = (lines(props, "names"), lines(props, "sizes"));
                        let seen = lines(props, "seen");
                        let all = lines(props, "devices").into_iter().enumerate();
                        let all = all.map(|(i, of)| Stored {
                            of: of.to_owned(),
                            name: names.get(i).copied().unwrap_or_default().to_owned(),
                            bytes: number_at(&sizes, i),
                            seen: number_at(&seen, i),
                        });
                        let of = |name| {
                            let text = get(props, name).unwrap_or_default();
                            text.parse().unwrap_or(0)
                        };
                        Source::Found(Space {
                            quota: of("quota"),
                            free: of("free"),
                            stores: all.collect(),
                        })
                    }
                };
                self.sources.retain(|(id, _)| *id != device);
                self.sources.push((device, found));
            }
            (Asked::Added(what), None) => {
                self.is_adding = false;
                let chosen = self.recovery_after.take();
                if let (Some(days), Some(device)) = (chosen, get(&what, "device")) {
                    self.choose_recovery(Some(device), &days);
                }
                if let Some(place) = get(props, "place") {
                    // It may not have been announced yet.
                    let is_there = self.with_id(place).is_some();
                    self.shown = if is_there {
                        Shown::Place(place.to_owned())
                    } else {
                        Shown::Add
                    };
                }
            }
            (Asked::Added(what), Some(error)) => {
                self.is_adding = false;
                self.recovery_after = None;
                let is_source = has(&what, "read-only");
                if word == Some("password") && is_source {
                    // Whether one was tried already
                    let is_wrong = has(&what, "password");
                    let title = if is_wrong {
                        tr!("The password is wrong")
                    } else {
                        tr!("This backup has a password")
                    };
                    let text = tr!("Enter the password from the backup key of the other computer.");
                    let alert = Alert::new(title).text(text).field("", tr!("Password"));
                    let alert = alert
                        .with("purpose", "password")
                        .button("open", tr!("Open"));
                    self.question(Question::Unlock(what), alert.cancel());
                } else {
                    let title = if is_source {
                        tr!("Can’t open the backup")
                    } else {
                        tr!("Can’t set up backups")
                    };
                    self.tell(title, &error);
                }
            }
            (Asked::Moments(path), error) => {
                if let Some(look) = self.look.as_mut().filter(|l| l.path == path) {
                    look.is_asking = false;
                    if error.is_none() {
                        let places = lines(props, "places");
                        let times = lines(props, "times").into_iter().zip(places);
                        let times =
                            times.filter_map(|(t, p)| Some((t.parse().ok()?, p.to_owned())));
                        look.moments = times.collect();
                        // The folder has been like this since the last time before that it was different.
                        let now = parts_of(&path).map(|(snapshot, _)| snapshot);
                        let is_before = |p: &str| parts_of(p).map(|(s, _)| s) <= now;
                        let at = look.moments.iter().rposition(|(_, p)| is_before(p));
                        (look.at, look.dragged) = (at.unwrap_or(0), None);
                    }
                }
            }
            (Asked::Restored, error) => {
                self.is_restoring = false;
                match (error, word) {
                    // Whoever has stopped it knows that.
                    (_, Some("cancelled")) => {}
                    (Some(error), _) => self.tell(tr!("Can’t restore the files"), &error),
                    (None, _) => self.tell_restored(props),
                }
            }
            (Asked::Kit, None) => self.show_kit(props),
            (Asked::Kit, Some(error)) => self.tell(tr!("Can’t show the backup key"), &error),
            (Asked::Password, None) => {
                if self.setup.is_some() {
                    self.page(draw::password_is_chosen);
                }
                let text = tr!(
                    "It’s used for all backups that you set up from now on. Without it, nobody can open them, so keep it \
                            somewhere safe."
                );
                self.tell(tr!("Your password is set"), text);
            }
            (Asked::Password, Some(error)) => self.tell(tr!("Can’t use this password"), &error),
            (Asked::Offered, None) => {
                self.end_offering();
                self.select(Shown::Offers);
            }
            (Asked::Offered, Some(error)) => {
                if self.offering.is_some() {
                    self.page(|page| draw::offer_note(&error, page));
                }
            }
            (Asked::Link(_), None) => {}
            (Asked::Link(title), Some(_)) => {
                self.failures += 1;
                let text = match word {
                    // Whoever has stopped it knows that.
                    Some("cancelled") => return self.draw(),
                    Some("offline") => tr!("The device is offline."),
                    Some("denied") => tr!("You can only change this on the device itself."),
                    Some("version") => tr!("The other device has an older version of BYO/OS."),
                    Some("unhandled") => tr!("The service for connected devices isn’t running."),
                    _ => tr!("Something went wrong. Try again."),
                };
                self.tell(title, text);
            }
            (Asked::Other(title), Some(error)) => self.tell(title, &error),
            (Asked::Other(_), None) => {}
        }
        self.draw();
    }

    fn tell_restored(&mut self, props: &[Prop]) {
        let of = |name| {
            get(props, name)
                .and_then(|n| n.parse::<usize>().ok())
                .unwrap_or(0)
        };
        let (restored, same) = (of("restored"), of("same"));
        let (renamed, problems) = (of("renamed"), of("problems"));
        let replaced = of("replaced");
        let mut text = Vec::new();
        if same > 0 {
            text.push(trn!(
                "{count} file didn’t need to be restored.",
                "{count} files didn’t need to be restored.",
                same
            ));
        }
        if renamed > 0 {
            text.push(trn!(
                "{count} file got another name, as there’s a different one with the same name.",
                "{count} files got another name, as there’s a different one with the same name.",
                renamed
            ));
        }
        if replaced > 0 {
            text.push(tr!("To use the restored settings, log out, and log in again.").to_owned());
        }
        if problems > 0 {
            text.push(trn!(
                "{count} file couldn’t be restored.",
                "{count} files couldn’t be restored.",
                problems
            ));
        }
        self.tell(
            &trn!(
                "{count} file restored",
                "{count} files restored",
                restored + renamed + replaced
            ),
            &text.join(" "),
        );
    }

    // -- Questions -------------------------------------------------------------------------

    fn question(&mut self, question: Question, alert: Alert) {
        self.end_question();
        if !self.is_open {
            return;
        }
        self.question = Some(question);
        let parent = match (&self.kit, &self.offering, &self.setup) {
            (Some(_), ..) => "kit-sheet",
            (_, Some(_), _) => "offer-sheet",
            (.., Some(_)) => "setup-sheet",
            _ => "w",
        };
        let alert = alert.parent(parent).with("app-id", APP);
        self.page(|page| alert.put("ask", page));
    }

    fn end_question(&mut self) {
        if self.question.take().is_some() {
            self.page(|page| page.remove("alert", "ask"));
        }
    }

    fn tell(&mut self, title: &str, text: &str) {
        self.question(Question::Note, Alert::new(title).text(text));
    }

    fn answered(&mut self, answer: Answer) {
        let question = self.question.take();
        self.page(|page| page.remove("alert", "ask"));
        match (question, answer.button) {
            (Some(Question::Remove(id)), "remove") => self.say("remove", &[val("place", id)]),
            (Some(Question::RestoreAll(id)), "restore") => {
                self.restore(&[val("all-of", id)]);
            }
            (Some(Question::Password), "set") => {
                self.ask(
                    SERVICE,
                    "password",
                    &[val("text", answer.text)],
                    Asked::Password,
                );
            }
            (Some(Question::Unlock(mut what)), "open") => {
                what.retain(|p| !has(std::slice::from_ref(p), "password"));
                what.push(val("password", answer.text));
                self.add(what);
            }
            (Some(Question::Quota(id)), "change") => {
                // As people write it, such as “1,000” or “500 GB”
                let digits = answer
                    .text
                    .trim()
                    .trim_end_matches("GB")
                    .trim()
                    .replace([',', ' '], "");
                match digits
                    .parse::<u64>()
                    .ok()
                    .filter(|n| (1..=1_000_000).contains(n))
                {
                    Some(size) => {
                        let size = (size * GB).to_string();
                        self.say("quota", &[val("offer", id), val("bytes", size)]);
                    }
                    None => self.tell(
                        tr!("Can’t change the size"),
                        tr!("Enter a whole number of at least 1 GB."),
                    ),
                }
            }
            (Some(Question::Withdraw(id)), "stop") => self.say("withdraw", &[val("offer", id)]),
            (Some(Question::Undo(offer, device, day)), "undo") => {
                let props = [
                    val("offer", offer),
                    val("device", device),
                    val("day", day.to_string()),
                ];
                self.say("undo", &props);
            }
            (Some(Question::Forget(offer, device)), "delete") => {
                self.say("forget", &[val("offer", offer), val("device", device)]);
            }
            _ => {}
        }
        self.draw();
    }

    // -- Folders that are chosen ----------------------------------------------------------------

    fn choose(&mut self, what: Choosing) {
        self.end_choosing();
        let (title, accept) = match what {
            Choosing::Place => (tr!("Choose a Folder for Backups"), tr!("Use")),
            Choosing::Source => (tr!("Choose a Disk or Folder with a Backup"), tr!("Open")),
            Choosing::LeaveOut => (tr!("Leave Out a Folder"), tr!("Leave Out")),
            Choosing::Include => (tr!("Add a Folder"), tr!("Add")),
            Choosing::RestoreTo(_) => (tr!("Restore To"), tr!("Restore")),
        };
        self.choosing = Some(what);
        let props = [
            val("mode", "folder"),
            val("title", title),
            val("accept", accept),
            val("parent", "w"),
        ];
        self.page(|page| page.put("file-dialog", "choose", &props));
    }

    fn end_choosing(&mut self) -> Option<Choosing> {
        let choosing = self.choosing.take()?;
        self.page(|page| page.remove("file-dialog", "choose"));
        Some(choosing)
    }

    fn chosen(&mut self, path: &str) {
        let Some(what) = self.end_choosing() else {
            return;
        };
        if !path.starts_with('/') {
            return self.tell(
                tr!("Can’t use this folder"),
                tr!("Choose a folder on this computer."),
            );
        }
        match what {
            Choosing::Place => self.add(vec![val("path", path)]),
            Choosing::Source => self.add(vec![val("path", path), flag("read-only")]),
            Choosing::LeaveOut => self.leave_out("path", path, true),
            Choosing::Include => self.leave_out("folder", path, true),
            Choosing::RestoreTo(places) => {
                self.restore(&[val("places", places.join("\n")), val("to", path)]);
            }
        }
        self.draw();
    }

    fn add(&mut self, what: Vec<Prop>) {
        if self.is_adding {
            return;
        }
        self.is_adding = true;
        let props = what.clone();
        self.ask(SERVICE, "add", &props, Asked::Added(what));
        self.draw();
    }

    /// Before the first backup to one of our own devices, there is something to decide.
    fn use_device(&mut self, id: &str) {
        let Some(device) = self.model.device(id) else {
            return;
        };
        let recovery = &device.recovery;
        if !device.is_own || self.model.has_backups() || self.is_adding {
            return self.add(vec![val("device", id)]);
        }
        let can_choose = !recovery.is_fixed && !recovery.after.is_empty();
        let setup = SetUp {
            device: id.to_owned(),
            recovery: can_choose.then(|| recovery.after.clone()),
        };
        let name = device.name.clone();
        self.end_setup();
        self.page(|page| {
            draw::set_up(&name, &setup, page);
            page.focus("setup-sheet-body", "");
        });
        self.setup = Some(setup);
    }

    fn end_setup(&mut self) -> Option<SetUp> {
        let setup = self.setup.take()?;
        self.end_question();
        self.page(|page| page.remove("app-window", "setup-sheet"));
        Some(setup)
    }

    fn finish_setup(&mut self) {
        let Some(setup) = self.end_setup() else {
            return;
        };
        let now = self.model.device(&setup.device).map(|d| &d.recovery.after);
        self.recovery_after = setup.recovery.filter(|r| now != Some(r));
        self.add(vec![val("device", setup.device)]);
    }

    /// After how many days a recovered account can read what is stored on one of our devices, or on this one
    fn choose_recovery(&mut self, device: Option<&str>, days: &str) {
        let mut props = vec![val("days", days)];
        props.extend(device.map(|d| val("device", d)));
        let asked = Asked::Link(tr!("Can’t change what happens after account recovery"));
        self.ask(LINK, "backup-recovery", &props, asked);
    }

    fn leave_out(&mut self, kind: &str, what: &str, is_on: bool) {
        let mut props = vec![val(kind, what)];
        props.extend((!is_on).then(|| val("on", "false")));
        self.say("leave-out", &props);
        self.say("measure", &[]);
    }

    fn restore(&mut self, props: &[Prop]) {
        self.is_restoring = true;
        self.ask(SERVICE, "restore", props, Asked::Restored);
    }

    // -- Files as they were ------------------------------------------------------------------------

    fn start_look(&mut self) {
        let Some(place) = self.place() else {
            return;
        };
        let start = format!("backup:/{}", place.id);
        let path = match place.newest.is_empty() {
            true => start.clone(),
            false => format!("{start}/{}{}", place.newest, place.home),
        };
        self.look = Some(Look {
            place: place.id.clone(),
            path: path.clone(),
            ..Look::default()
        });
        let props = [
            val("path", path),
            val("within", start),
            val("view", "list"),
            val("class", "w-full h-full"),
            flag("multiple"),
            flag("autofocus"),
        ];
        self.draw();
        self.page(|page| {
            page.patch_with("view", "look-files", |page| {
                page.put("file-view", "files", &props)
            });
        });
        self.ask_for_moments();
    }

    fn end_look(&mut self) {
        if self.look.take().is_some() {
            self.page(|page| page.remove("file-view", "files"));
        }
    }

    fn ask_for_moments(&mut self) {
        let Some(look) = &mut self.look else {
            return;
        };
        look.moments.clear();
        (look.at, look.dragged) = (0, None);
        let path = parts_of(&look.path).map(|(_, path)| path.to_owned());
        look.is_asking = path.is_some();
        if let Some(path) = path {
            let props = [
                val("place", &*look.place),
                val("path", path),
                flag("folder"),
            ];
            let asked = Asked::Moments(look.path.clone());
            self.ask(SERVICE, "moments", &props, asked);
        }
        self.draw();
    }

    /// Someone went to another folder, unless it was us.
    fn moved(&mut self, path: &str) {
        let Some(look) = self.look.as_mut().filter(|l| l.path != path) else {
            return;
        };
        look.path = path.to_owned();
        look.selected.clear();
        self.ask_for_moments();
    }

    /// The same folder at another time
    fn go_to(&mut self, at: usize) {
        let Some(look) = &mut self.look else {
            return;
        };
        look.dragged = None;
        if let Some((_, path)) = look.moments.get(at).filter(|_| at != look.at) {
            let path = path.clone();
            (look.at, look.path) = (at, path.clone());
            look.selected.clear();
            self.page(|page| page.message("navigate", "files", &[val("path", path)]));
        }
        self.draw();
    }

    // -- The backup key ----------------------------------------------------------------------------

    fn show_kit(&mut self, props: &[Prop]) {
        self.end_kit();
        let of = |name| get(props, name).unwrap_or_default().to_owned();
        let kit = Kit {
            password: of("text"),
            code: of("code"),
        };
        if kit.password.is_empty() || !self.is_open {
            return;
        }
        let picture = kit::picture(&kit.code);
        let image = picture.map(|(picture, width)| (self.out.lock().upload(&picture), width));
        let shown = image
            .as_ref()
            .map(|(i, width)| (i.prop("background-image"), *width));
        self.page(|page| {
            draw::kit(&kit.password, shown, page);
            page.focus("kit-sheet-body", "");
        });
        self.kit = Some((kit, image.map(|(image, _)| image)));
    }

    fn end_kit(&mut self) {
        self.end_paper();
        let Some((_, image)) = self.kit.take() else {
            return;
        };
        // An alert of the sheet would go with it.
        self.end_question();
        self.page(|page| page.remove("app-window", "kit-sheet"));
        if let Some(image) = image {
            self.out.lock().forget(image);
        }
    }

    fn put_on_paper(&mut self, is_printed: bool) {
        self.end_paper();
        let Some((kit, _)) = &self.kit else {
            return;
        };
        let parent = val("parent", "kit-sheet");
        if !is_printed {
            self.paper = Some(["file-dialog", "save"]);
            let props = [
                val("mode", "save"),
                val("title", tr!("Save Backup Key")),
                val("name", format!("{}.pdf", tr!("Backup Key"))),
                parent,
            ];
            return self.page(|page| page.put("file-dialog", "save", &props));
        }
        match kit::store(&self.folder, kit) {
            Ok(path) => {
                self.paper = Some(["print-dialog", "print"]);
                let props = [
                    val("path", path.to_string_lossy()),
                    val("title", tr!("Backup Key")),
                    parent,
                ];
                self.page(|page| page.put("print-dialog", "print", &props));
            }
            Err(e) => self.tell(tr!("Can’t print the backup key"), &format!("{e}.")),
        }
    }

    fn end_paper(&mut self) {
        if let Some([kind, id]) = self.paper.take() {
            kit::remove(&self.folder);
            self.page(|page| page.remove(kind, id));
        }
    }

    fn save_kit(&mut self, path: &str) {
        self.end_paper();
        let Some((kit, _)) = &self.kit else {
            return;
        };
        let title = tr!("Can’t save the backup key");
        if !path.starts_with('/') {
            return self.tell(title, tr!("Choose a folder on this computer."));
        }
        // Nobody else on this computer can read the file.
        if let Err(e) = byo_kit::files::store(path.as_ref(), kit::pdf(kit)) {
            self.tell(title, &format!("{e}."));
        }
    }

    // -- Storage for others ----------------------------------------------------------------------------

    fn start_offering(&mut self) {
        self.end_offering();
        let Some((to, _)) = self.can_get_offers().into_iter().next() else {
            return;
        };
        let offering = Offering {
            to,
            size: draw::SIZES[1],
            disk: String::new(),
        };
        self.page(|page| {
            draw::offering(self, &offering, page);
            page.focus("offer-sheet-body", "");
        });
        self.offering = Some(offering);
    }

    fn end_offering(&mut self) {
        if self.offering.take().is_some() {
            self.page(|page| page.remove("app-window", "offer-sheet"));
        }
    }

    fn make_offer(&mut self) {
        let Some(offering) = &self.offering else {
            return;
        };
        let disk = offering
            .disk
            .parse()
            .ok()
            .and_then(|at: usize| self.disks.get(at));
        let folder = disk.map_or(String::new(), |d| d.path.clone());
        let props = [
            val("to", &*offering.to),
            val("bytes", (offering.size * GB).to_string()),
            val("folder", folder),
        ];
        self.ask(SERVICE, "offer", &props, Asked::Offered);
    }

    /// A button of an offer, or of a device that uses it
    fn act_on_offer(&mut self, id: &str) -> bool {
        let model = &self.model;
        let offer = |start: &str| model.offers.get(index_of(id, start)?);
        if let Some(offer) = offer("quota-") {
            let text = tr!(
                "{size} are used. Enter the new size in GB.",
                size = bytes(offer.used)
            );
            let alert =
                Alert::new(&tr!("Change the size for “{name}”", name = offer.name)).text(&text);
            let size = (offer.quota / GB).to_string();
            let alert = alert
                .field(&size, tr!("Size in GB"))
                // Translators: The verb, on a button
                .button("change", tr!("Change"))
                .cancel();
            self.question(Question::Quota(offer.id.clone()), alert);
            return true;
        }
        if let Some(offer) = offer("withdraw-") {
            let is_own = offer.to == "own";
            let title = match is_own {
                true => tr!("Stop storing backups of your devices?").to_owned(),
                false => tr!("Stop offering storage to “{name}”?", name = offer.name),
            };
            let alert = Alert::new(&title);
            let text = tr!("All of their backups on this computer are permanently deleted.");
            let alert = alert
                .text(text)
                .danger("stop", tr!("Delete Backups"))
                .cancel();
            self.question(Question::Withdraw(offer.id.clone()), alert);
            return true;
        }
        let kept = |start: &str| {
            let (i, j) = indexes_of(id, start)?;
            let offer = model.offers.get(i)?;
            Some((offer.id.clone(), offer.kept.get(j)?))
        };
        if let Some((offer, kept)) = kept("undo-") {
            let Some((day, time, _)) = kept.deleted.iter().min_by_key(|(day, ..)| *day) else {
                return false;
            };
            let files: usize = kept.deleted.iter().map(|(.., files)| files).sum();
            let alert = Alert::new(&tr!(
                "Restore deleted backups of “{name}”?",
                name = kept.name
            ));
            let text = trn!(
                "{count} item that was deleted since {time} comes back. That uses more space, but does no harm.",
                "All {count} items that were deleted since {time} come back. That uses more space, but does no harm.",
                files,
                time = draw::time(*time)
            );
            let alert = alert.text(&text).button("undo", tr!("Restore")).cancel();
            self.question(Question::Undo(offer, kept.device.clone(), *day), alert);
            return true;
        }
        if let Some((offer, kept)) = kept("forget-") {
            let alert = Alert::new(&tr!("Delete the backups of “{name}”?", name = kept.name));
            let text =
                tr!("They’re permanently deleted. The device can start again with a new backup.");
            let alert = alert.text(text).danger("delete", tr!("Delete")).cancel();
            self.question(Question::Forget(offer, kept.device.clone()), alert);
            return true;
        }
        false
    }

    // -- What people do ---------------------------------------------------------------------------

    fn act(&mut self, name: &str, seat: &str) -> bool {
        if !draw::can(self, name) {
            return false;
        }
        let place = self.place().cloned().unwrap_or_default();
        match name {
            "add" => self.select(Shown::Add),
            "offer" => self.start_offering(),
            "make-offer" => self.make_offer(),
            "end-offer" => self.end_offering(),
            "kit" => self.ask(SERVICE, "kit", &[], Asked::Kit),
            "finish-setup" => self.finish_setup(),
            "end-setup" => drop(self.end_setup()),
            "print-kit" => self.put_on_paper(true),
            "save-kit" => self.put_on_paper(false),
            "end-kit" => self.end_kit(),
            "password" => {
                let text = tr!(
                    "Usually, a strong password is made for you. If you choose your own and forget it, nobody can open your \
                            backups. It needs at least 12 characters."
                );
                let alert = Alert::new(tr!("Choose a password for your backups")).text(text);
                let alert = alert
                    .field("", tr!("Password"))
                    .button("set", tr!("Choose"))
                    .cancel();
                self.question(Question::Password, alert);
            }
            "settings" => self.settings.show(seat, &self.out),
            "close" => self.close(),
            "start" => self.say("start", &[val("place", place.id)]),
            "start-metered" => self.say("start", &[val("place", place.id), flag("on-metered")]),
            "stop" => self.say("stop", &[]),
            "pause" if self.model.main.paused_until.is_some() => self.say("resume", &[]),
            "pause" => self.say("pause", &[val("seconds", DAY)]),
            "remove" => {
                let alert = Alert::new(&tr!("Remove “{name}”?", name = place.name));
                let text = match place.is_read_only() {
                    true => tr!("Nothing is deleted. You can add it again later."),
                    false => {
                        tr!(
                            "There are no more backups to it. Those that are there aren’t deleted, but you need their password to open them."
                        )
                    }
                };
                let alert = alert.text(text).danger("remove", tr!("Remove")).cancel();
                self.question(Question::Remove(place.id), alert);
            }
            "show" => self.start_look(),
            "done" => {
                self.end_look();
                self.draw();
            }
            "earlier" | "later" => {
                let at = self.look.as_ref().map_or(0, |l| l.at);
                self.go_to(if name == "later" {
                    at + 1
                } else {
                    at.saturating_sub(1)
                });
            }
            "restore" => {
                let places = self
                    .look
                    .as_ref()
                    .map_or(String::new(), |l| l.selected.join("\n"));
                self.restore(&[val("places", places)]);
                self.draw();
            }
            "restore-to" => {
                let places = self.look.as_ref().map(|l| l.selected.clone());
                self.choose(Choosing::RestoreTo(places.unwrap_or_default()));
            }
            "restore-all" => {
                let alert = Alert::new(&tr!("Restore all files from “{name}”?", name = place.name));
                let text = tr!(
                    "The newest backup is copied to your home folder. Files that are there stay, but settings are replaced by \
                            those from the backup."
                );
                let alert = alert.text(text).button("restore", tr!("Restore")).cancel();
                self.question(Question::RestoreAll(place.id), alert);
            }
            "choose-folder" => self.choose(Choosing::Place),
            "choose-source" => self.choose(Choosing::Source),
            "leave-out" => self.choose(Choosing::LeaveOut),
            "add-folder" => self.choose(Choosing::Include),
            "again" => {
                self.installer.look_again();
                self.draw();
            }
            "get-component" | "stop-component" | "component-info" | "show-components" => {
                self.installer.act(name, &self.out);
                self.draw();
            }
            "toolbar" => {
                self.page(|page| page.message("customize", "bar-top", &[val("seat", seat)]));
            }
            "full" => {
                let is_full = self.is_full;
                self.page(|page| page.toggle_full("w", is_full));
            }
            _ => return false,
        }
        true
    }

    /// A button in a row, which has a number in its ID
    fn act_on_row(&mut self, id: &str) -> bool {
        if let Some(disk) = index_of(id, "use-disk-").and_then(|at| self.disks.get(at)) {
            let props = vec![val("path", &*disk.path), val("name", &*disk.name)];
            self.add(props);
            return true;
        }
        // Their order changes when one goes away, so these have IDs instead of numbers.
        let device = |id: &str| self.model.device(id).filter(|d| self.has_space(d));
        if let Some(device) = id.strip_prefix("use-device-").and_then(device) {
            let device = device.id.clone();
            self.use_device(&device);
            return true;
        }
        if let Some(device) = id.strip_prefix("read-") {
            let asked = Asked::Link(tr!("Can’t ask for the backups"));
            self.ask(LINK, "read-backups", &[val("device", device)], asked);
            return true;
        }
        if let Some(whose) = id.strip_prefix("refuse-") {
            let props = (whose != "here").then(|| val("device", whose));
            let props: Vec<Prop> = props.into_iter().collect();
            let asked = Asked::Link(tr!("Can’t refuse this"));
            self.ask(LINK, "refuse-reading", &props, asked);
            return true;
        }
        if let Some((at, device)) = id
            .strip_prefix("open-stored-")
            .and_then(|r| r.split_once('-'))
        {
            let Some(Source::Found(Space { stores: all, .. })) = self.source(device) else {
                return false;
            };
            let Some(stored) = at.parse().ok().and_then(|at: usize| all.get(at)) else {
                return false;
            };
            let props = vec![
                val("device", device.to_owned()),
                val("of", &*stored.of),
                val("name", &*stored.name),
                flag("read-only"),
            ];
            self.add(props);
            return true;
        }
        let path = index_of(id, "path-")
            .and_then(|at| self.model.paths.get(at))
            .cloned();
        if let Some(path) = path {
            self.leave_out("path", &path, false);
            return true;
        }
        let folder = index_of(id, "folder-")
            .and_then(|at| self.model.folders.get(at))
            .cloned();
        if let Some(folder) = folder {
            self.leave_out("folder", &folder, false);
            return true;
        }
        self.act_on_offer(id)
    }

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window | Heard::Changed { .. } => return true,
        }
        if self.installer.event(kind, id, &self.out) {
            self.draw();
            return true;
        }
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        if let (Some(opener), "press", Some(wish)) =
            (self.opener.clone(), kind, byo_kit::help::wanted(props))
        {
            let asked = Asked::Other(tr!("Can’t open the help page"));
            self.ask(&opener, "open", &wish, asked);
            return true;
        }
        match (id, kind) {
            ("main", "activate" | "open") => self.show(),
            ("main", "action") => {
                self.show();
                return self.act(get(props, "name").unwrap_or_default(), seat);
            }
            ("main", "quit") | ("w", "close") => self.close(),
            ("w", "configure") => {
                self.is_full = get(props, "mode") == Some("fullscreen");
                self.page(|page| page.resize("w", props));
            }
            ("w", "activate") => self.page(|page| page.focus("places", seat)),
            ("body", "keydown") => return self.key(props, seat),
            ("nav", "navigate") => {
                return self.navigate(get(props, "route").unwrap_or_default());
            }
            ("nav", "back") => {
                // From files to the place that they are from, and from there to all places
                self.is_choosing = self.look.is_none();
                self.end_look();
                self.draw();
            }
            ("places", "select") => {
                let at = get(props, "selected").and_then(|s| s.parse::<usize>().ok());
                match at.and_then(|at| self.sides().get(at).cloned()) {
                    Some(shown) => self.select(shown),
                    None => self.draw(),
                }
            }
            ("ask", "press") => self.answered(Answer::of(props)),
            ("choose", "select") => {
                let path = get(props, "paths").unwrap_or_default().to_owned();
                self.chosen(&path);
            }
            ("choose", "close") => drop(self.end_choosing()),
            ("save", "select") => {
                let path = get(props, "paths").unwrap_or_default().to_owned();
                self.save_kit(&path);
            }
            ("save" | "print", "close") | ("print", "print") => self.end_paper(),
            ("kit-sheet", "close") => self.end_kit(),
            ("offer-sheet", "close") => self.end_offering(),
            ("setup-sheet", "close") => drop(self.end_setup()),
            ("setup-sheet-body", "keydown") => match get(props, "key") {
                Some("Escape") => drop(self.end_setup()),
                Some("Enter") => self.finish_setup(),
                _ => return false,
            },
            ("setup-recovery", "change") => {
                let Some(setup) = &mut self.setup else {
                    return false;
                };
                setup.recovery = Some(value.to_owned());
            }
            ("kit-sheet-body", "keydown") => match get(props, "key") {
                Some("Escape" | "Enter") => self.end_kit(),
                _ => return false,
            },
            ("offer-sheet-body", "keydown") => match get(props, "key") {
                Some("Escape") => self.end_offering(),
                Some("Enter") => self.make_offer(),
                _ => return false,
            },
            ("offer-to" | "offer-size" | "offer-disk", "change") => {
                let Some(offering) = &mut self.offering else {
                    return false;
                };
                match id {
                    "offer-to" => offering.to = value.to_owned(),
                    "offer-size" => offering.size = value.parse().unwrap_or(offering.size),
                    _ => offering.disk = value.to_owned(),
                }
            }
            ("files", "navigate") => self.moved(get(props, "path").unwrap_or_default()),
            ("files", "select") => {
                let Some(look) = &mut self.look else {
                    return false;
                };
                look.selected = lines(props, "paths")
                    .into_iter()
                    .map(str::to_owned)
                    .collect();
                self.draw();
            }
            ("files", "open") => {
                let Some(opener) = self.opener.clone() else {
                    return false;
                };
                let mut open = vec![val("paths", get(props, "path").unwrap_or_default())];
                open.extend(byo_kit::opening::asked_by(props));
                self.ask(
                    &opener,
                    "open",
                    &open,
                    Asked::Other(tr!("Can’t open the file")),
                );
            }
            ("time", "input" | "change") => {
                let last = self.look.as_ref().map_or(0, |l| l.moments.len());
                let at = number(props, "value").unwrap_or(0.0).round().max(0.0) as usize;
                let at = at.min(last.saturating_sub(1));
                if kind == "change" {
                    self.go_to(at);
                } else if let Some(look) = &mut self.look {
                    look.dragged = Some(at);
                    self.draw();
                }
            }
            (_, "change") if id.starts_with("recovery-") => {
                let whose = id.splitn(3, '-').nth(2).unwrap_or_default().to_owned();
                self.choose_recovery((whose != "here").then_some(&*whose), value);
            }
            (_, "change") => {
                let rule = index_of(id, "rule-").and_then(|at| self.model.rules.get(at));
                let Some(rule) = rule.filter(|r| r.is_choice).map(|r| r.id.clone()) else {
                    return false;
                };
                // What is backed up isn't left out.
                self.leave_out("rule", &rule, get(props, "checked") != Some("true"));
            }
            (_, "press" | "activate") => {
                return match id.split_once('-') {
                    Some(("do" | "page" | "menu", name)) => self.act(name, seat),
                    _ => self.act_on_row(id),
                };
            }
            _ => return false,
        }
        true
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) {
            return self.act(name, seat);
        }
        if get(props, "key") == Some("Escape") && self.look.is_some() {
            return self.act("done", seat);
        }
        false
    }

    /// Returns whether to go on.
    fn command(&mut self, command: Command) -> bool {
        match command {
            Command::Upsert { kind, id, .. } if kind == "opener" => {
                self.opener = Some(id.to_string());
                self.draw();
            }
            Command::Destroy { kind, .. } if kind == "opener" => {
                self.opener = None;
                self.draw();
            }
            // Someone may just have connected the disk for the backups.
            Command::Upsert { kind, .. } | Command::Destroy { kind, .. }
                if kind == "storage" && self.shown == Shown::Add =>
            {
                self.ask_for_disks();
            }
            Command::Response { seq, props, .. } => {
                if let Some(asked) = self.asked.remove(&seq) {
                    self.answer(asked, &props);
                }
            }
            Command::Request { kind, seq, .. } => {
                let answer = [val("error", "unhandled")];
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let id = id.rsplit(':').next().unwrap_or_default();
                let handled = self.event(kind.as_str(), id, &props);
                let answer = [val("handled", handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
                return self.is_needed();
            }
            _ => {}
        }
        true
    }

    /// Something that is just being installed goes on without a window.
    fn is_needed(&self) -> bool {
        self.is_open || self.installer.is_running()
    }

    /// Returns whether to go on.
    fn commands(&mut self, commands: Vec<Command>) -> bool {
        let is_theirs = |c: &Command| match c {
            Command::Upsert { kind, .. }
            | Command::Patch { kind, .. }
            | Command::Destroy { kind, .. } => TYPES.iter().any(|t| *kind == **t),
            _ => false,
        };
        if formats::is_new(&commands) {
            self.draw();
        }
        let theirs: Vec<_> = commands.iter().filter(|c| is_theirs(c)).cloned().collect();
        if !theirs.is_empty() {
            self.tree.apply(&theirs, str::to_owned, |_, _| ());
            self.learn();
        }
        commands.into_iter().all(|c| self.command(c))
    }

    /// Returns whether to go on.
    fn input(&mut self, input: Input) -> bool {
        match input {
            Input::Commands(commands) => return self.commands(commands),
            Input::Component(news) => {
                // The service finds it by itself.
                self.installer.hear(news, &self.out);
                self.draw();
            }
            Input::Gone => return false,
        }
        self.is_needed()
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let folder = kit::folder();
    kit::remove(&folder);
    let mut app = App::new(SharedOut::new(io::stdout()), folder);
    let news = sender.clone();
    app.installer
        .tell(move |said| drop(news.send(Input::Component(said))));
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::Gone);
    });
    app.show();
    if std::env::args().any(|a| a == "--settings") {
        app.act("settings", "");
    }
    for input in inputs {
        if !app.input(input) {
            break;
        }
    }
    kit::remove(&app.folder);
}

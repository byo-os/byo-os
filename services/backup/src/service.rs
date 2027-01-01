//! Which places there are for backups, when one is made, and what people see of it. All of it happens in one thread; what takes
//! long is in others, and comes back as an [`Input`].

mod show;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::folders;
use byo_kit::objects::{is, text};
use byo_kit::out::{SharedOut, clean, val};
use byo_kit::props::{get, has};
use byo_kit::{tr, tr_later, trn};

use crate::config::{Config, Files, Kind, Memory, Offer, Place, State, free_id};
use crate::engine::{Found, Progress, Stop, unstoppable};
use crate::hosting::{self, News, OWN, Order as StoreOrder, SMALLEST_OFFER, Said};
use crate::jobs::{Back, Done, Looked, Now as Going, Restore, Work, error_props};
use crate::link::{self, Error};
use crate::look::{Address, address, name_of};
use crate::password::{Password, Passwords};
use crate::plan::{self, Asked, DAY, HOUR, Network, Now, Why};
use crate::restore::If;
use crate::source::Mount;
use crate::store::shelf::Report;
use crate::what::{self, Choice, RULES, Size};
use crate::work::{Doing, Order, Problem, Step, Tools};

/// The object that others ask
pub const MAIN: &str = "backups";
const APP: &str = "org.byo.Backups";
const OPENS: &str = "apps:byo-backup-browser";

/// How often to look whether disks are there
const LOOK: u64 = 10;
/// How long to wait if something didn't work that passes by itself
const PASSING: u64 = 300;
/// What is over sooner has no `task`. One that nobody has asked for may take longer without anybody hearing about it.
const MOMENT: u64 = 3;
const QUIET: u64 = 60;
/// Nobody has to know the sizes better than that.
const MEASURED: u64 = HOUR;
/// The offer for one's own devices
pub const OWN_NAME: &str = tr_later!("My Devices");
const MOST_RESTORES: usize = 1000;

static SETTINGS: [(&str, &str); 7] = [
    ("automatic", "true"),
    ("on-battery", "true"),
    ("on-metered", "false"),
    // In KB per second. With 0, it is as fast as it can be.
    ("upload-limit", "0"),
    ("include", ""),
    ("exclude", ""),
    ("folders", ""),
];

const TYPES: [&str; 6] = [
    "linked-device",
    // Devices from before our account was recovered on this one
    "backup-source",
    "linked-person",
    "link-account",
    "network",
    "battery",
];

pub enum Input {
    Commands(Vec<Command>),
    Done(Done),
    Going(Going),
    News(News),
    End,
}

/// What tests can't do
pub trait Outside {
    /// Do something in a thread. What comes of it is an [`Input::Done`].
    fn begin(&self, work: Work);
    fn mount(&self, mounts: Vec<Mount>);
    fn set_tools(&self, tools: Option<Tools>);
    /// In bytes per second
    fn set_limit(&self, rate: u64);
    /// See [`crate::hosting::Hosting`].
    fn update(&self, offers: &[Offer]) -> Vec<String>;
    fn know(&self, names: &BTreeMap<String, String>, sealed: &BTreeMap<String, String>);
    fn order(&self, offer: &str, order: &StoreOrder) -> bool;
    fn delete(&self, offer: &Offer);
    /// How many bytes one's own devices get if nobody has decided about it
    fn usual(&self) -> u64;
    fn folder(&self, offer: &Offer) -> PathBuf;
}

/// Why something was stopped
#[derive(Debug, Clone, Copy, PartialEq)]
enum Stopped {
    /// By someone
    Asked,
    /// The place is gone.
    Removed,
    Why(Why),
}

/// The backup that is going on. There is only one at a time.
struct Running {
    id: String,
    stop: Stop,
    asked: Asked,
    since: u64,
    is_first: bool,
    doing: Doing,
    progress: Progress,
    waiting: Option<Error>,
    stopped: Option<Stopped>,
}

/// Something that is being restored
struct Restoring {
    title: String,
    since: u64,
    progress: Progress,
    stop: Stop,
}

/// What a store has said last
#[derive(Default)]
struct Shelf {
    used: u64,
    devices: Vec<Report>,
    message: String,
}

pub struct Service<O: Outside> {
    out: SharedOut,
    outside: O,
    files: Files,
    passwords: Passwords,
    config: Config,
    state: State,
    settings: BTreeMap<&'static str, String>,
    /// Objects of others
    tree: ObjectTree,
    now: u64,
    tools: Option<Tools>,
    is_looking: bool,
    looked: Option<u64>,
    /// Whether local places are there, and how much space is free of how much
    there: BTreeMap<String, (bool, Option<(u64, u64)>)>,
    folders: Vec<PathBuf>,
    asked: BTreeMap<String, Asked>,
    /// Places that something has passed for, and until when
    resting: BTreeMap<String, u64>,
    running: Option<Running>,
    restoring: BTreeMap<u64, Restoring>,
    /// By the numbers of the requests
    setting_up: BTreeMap<u64, Stop>,
    next: u64,
    /// The password for the other devices of the account, and when it was made
    sealed: Option<String>,
    sealed_at: Option<u64>,
    sizes: Option<(Size, Vec<Size>)>,
    measured: Option<u64>,
    is_measuring: bool,
    shelves: BTreeMap<String, Shelf>,
    away: Vec<String>,
    /// What people have been told about places, so that they only hear it once
    told: BTreeMap<String, String>,
    /// Read-only places whose snapshots are known, since they are there
    listed: BTreeSet<String>,
    drawn: show::Drawn,
}

fn local(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or_default()
}

fn lines(text: &str) -> impl Iterator<Item = String> {
    let all = text.lines().map(str::trim).filter(|l| !l.is_empty());
    all.map(str::to_owned)
}

fn failed(word: &str, message: &str) -> Vec<Prop> {
    vec![val("error", word), val("message", message)]
}

/// The home folder in a snapshot of another computer
fn home_of(paths: &[String]) -> String {
    const HOMES: [&str; 4] = ["/home/", "/Users/", "/var/home/", "/root"];
    let homes = paths
        .iter()
        .filter(|p| HOMES.iter().any(|h| p.starts_with(h)));
    let home = homes.min_by_key(|p| p.len()).or(paths.first());
    home.cloned().unwrap_or_else(|| "/".to_owned())
}

impl<O: Outside> Service<O> {
    pub fn new(out: SharedOut, outside: O, files: Files, passwords: Passwords, now: u64) -> Self {
        let (config, mut state) = files.load();
        if state.device.is_empty() {
            // It says nothing about who this is.
            let random = Password::new().map(|p| p.text().replace('-', ""));
            state.device = random.unwrap_or_default().chars().take(16).collect();
            if let Err(e) = files.save_state(&state) {
                tracing::error!("can't save the state: {e}");
            }
        }
        byo_kit::formats::observe(&out);
        out.batch(|em| {
            em.observe_many(&TYPES)?;
            for (key, value) in SETTINGS {
                let props = [
                    val("domain", "backup"),
                    val("key", key),
                    val("default", value),
                ];
                em.upsert("setting", &format!("set-{key}"), &props)?;
            }
            Ok(())
        });
        outside.know(&state.names, &state.sealed);
        let mut service = Self {
            out,
            outside,
            files,
            passwords,
            config,
            state,
            settings: SETTINGS.map(|(k, v)| (k, v.to_owned())).into(),
            tree: ObjectTree::new(),
            now,
            tools: None,
            is_looking: false,
            looked: None,
            there: BTreeMap::new(),
            folders: Vec::new(),
            asked: BTreeMap::new(),
            resting: BTreeMap::new(),
            running: None,
            restoring: BTreeMap::new(),
            setting_up: BTreeMap::new(),
            next: 0,
            sealed: None,
            sealed_at: None,
            sizes: None,
            measured: None,
            is_measuring: false,
            shelves: BTreeMap::new(),
            away: Vec::new(),
            told: BTreeMap::new(),
            listed: BTreeSet::new(),
            drawn: show::Drawn::default(),
        };
        service.mount();
        service.tick(now);
        service
    }

    fn save_config(&self) {
        if let Err(e) = self.files.save_config(&self.config) {
            tracing::error!("can't save the places for backups: {e}");
        }
    }

    fn save_state(&self) {
        if let Err(e) = self.files.save_state(&self.state) {
            tracing::error!("can't save the state: {e}");
        }
    }

    fn setting(&self, key: &str) -> &str {
        self.settings.get(key).map_or("", String::as_str)
    }

    fn place(&self, id: &str) -> Option<&Place> {
        self.config.places.iter().find(|p| p.id == id)
    }

    fn memory(&mut self, id: &str) -> &mut Memory {
        self.state.places.entry(id.to_owned()).or_default()
    }

    fn device(&self, id: &str) -> Option<&byo_kit::objects::Object> {
        let all = self.tree.objects_of_type("linked-device");
        all.into_iter().find(|d| local(&d.id) == id)
    }

    /// The same for a device that only lets us read what is stored there
    fn source(&self, id: &str) -> Option<&byo_kit::objects::Object> {
        let all = self.tree.objects_of_type("backup-source");
        let mut all = all.into_iter().filter(|s| text(s, "reading") == "ready");
        all.find(|s| text(s, "device") == id)
    }

    fn has_account(&self) -> bool {
        let account = self.tree.objects_of_type("link-account");
        account.first().is_some_and(|a| text(a, "state") == "ready")
    }

    /// The folder that all backups together leave out, and what people have chosen
    fn choice(&self) -> Choice {
        let of = |folder: PathBuf| folder.join("byo-os");
        let mut own = vec![
            of(folders::cache()).join("backup"),
            of(folders::data()).join("backup"),
            of(folders::data()).join("backup-stores"),
            of(folders::state()).join("backup"),
            // The keys of this device are only for this device.
            of(folders::state()).join("devices"),
        ];
        own.extend(self.folders.iter().cloned());
        own.extend(self.config.offers.iter().map(|o| self.outside.folder(o)));
        Choice {
            home: folders::home(),
            include: lines(self.setting("include")).collect(),
            exclude: lines(self.setting("exclude")).map(PathBuf::from).collect(),
            own,
        }
    }

    // -- What the time brings ------------------------------------------------------------------

    fn situation(&self) -> Now {
        let networks = self.tree.objects_of_type("network");
        let connected = networks.iter().filter(|n| text(n, "state") == "connected");
        let metered: Vec<bool> = connected.map(|n| is(n, "metered")).collect();
        let network = match metered.contains(&true) {
            true => Network::Metered,
            // On systems where nobody knows, streams tell whether there is one.
            false if networks.is_empty() || !metered.is_empty() => Network::Free,
            false => Network::None,
        };
        let battery = self.tree.objects_of_type("battery");
        let battery = battery
            .first()
            .filter(|b| text(b, "state") == "discharging");
        Now {
            time: self.now,
            battery: battery.map(|b| text(b, "level").parse().unwrap_or(100.0)),
            network,
            paused_until: self.state.paused_until,
            is_automatic: self.setting("automatic") != "false",
            on_battery: self.setting("on-battery") != "false",
            on_metered: self.setting("on-metered") == "true",
        }
    }

    fn is_there(&self, place: &Place) -> bool {
        match place.kind {
            Kind::Device => {
                let source = self.source(&place.device).filter(|_| place.read_only);
                let device = self.device(&place.device).or(source);
                device.is_some_and(|d| text(d, "state") == "online")
            }
            _ => self.there.get(&place.id).is_some_and(|t| t.0),
        }
    }

    fn how(&self, place: &Place) -> plan::Place {
        plan::Place {
            is_there: self.is_there(place),
            is_remote: place.kind == Kind::Device,
            every: place.every(),
        }
    }

    /// Whether to begin with a place now, or why not
    fn can_start(&self, place: &Place) -> Result<Asked, Why> {
        let asked = self.asked.get(&place.id).copied().unwrap_or_default();
        let past = self
            .state
            .places
            .get(&place.id)
            .map(|m| m.past.clone())
            .unwrap_or_default();
        plan::can_start(&self.situation(), &self.how(place), &past, asked)?;
        match self.resting.get(&place.id) {
            Some(until) if *until > self.now && !asked.is_now => Err(Why::Failed(*until)),
            _ => Ok(asked),
        }
    }

    pub fn tick(&mut self, now: u64) {
        // After a change of the clock, what was to wait doesn't wait forever.
        if now < self.now {
            self.looked = None;
            self.resting.clear();
            self.sealed_at = self.sealed_at.map(|s| s.min(now));
            self.measured = self.measured.map(|m| m.min(now));
        }
        self.now = now;
        if !self.is_looking && self.looked.is_none_or(|l| now >= l + LOOK) {
            self.is_looking = true;
            let places = self.config.places.iter().filter(|p| p.kind != Kind::Device);
            self.outside.begin(Work::Look(places.cloned().collect()));
            self.update_offers();
        }
        if self.state.paused_until.is_some_and(|until| until <= now) {
            self.state.paused_until = None;
            self.save_state();
        }
        self.seal();
        self.stop_if_needed();
        self.list();
        self.start();
        self.warn();
        self.show();
    }

    fn update_offers(&mut self) {
        self.away = self.outside.update(&self.config.offers);
        let mut is_new = false;
        for offer in &mut self.config.offers {
            if !offer.is_made && !self.away.contains(&offer.id) {
                offer.is_made = true;
                is_new = true;
            }
        }
        if is_new {
            self.save_config();
        }
    }

    /// The password is only sealed if there is one, and anew each day, as others may have become part of the account.
    fn seal(&mut self) {
        if !self.has_account() {
            self.sealed = None;
            return;
        }
        let every = if self.sealed.is_some() { DAY } else { HOUR };
        let is_due = self.sealed_at.is_none_or(|at| self.now >= at + every);
        if let Some(password) = self.passwords.load("").filter(|_| is_due) {
            self.sealed_at = Some(self.now);
            self.outside.begin(Work::Seal(password));
        }
    }

    fn stop_if_needed(&mut self) {
        let Some(running) = self.running.as_ref().filter(|r| r.stopped.is_none()) else {
            return;
        };
        let Some(place) = self.place(&running.id) else {
            return;
        };
        let why = plan::has_to_stop(&self.situation(), &self.how(place), running.asked);
        if let Some(why) = why {
            self.stop(Stopped::Why(why));
        }
    }

    fn stop(&mut self, stopped: Stopped) {
        if let Some(running) = &mut self.running {
            running.stopped.get_or_insert(stopped);
            running.stop.store(true, Ordering::Relaxed);
        }
    }

    /// See what is in places that are only read here.
    fn list(&mut self) {
        if self.tools.is_none() {
            return;
        }
        let places = self.config.places.iter().filter(|p| p.read_only);
        let (there, away): (Vec<&Place>, Vec<&Place>) = places.partition(|p| self.is_there(p));
        let away: Vec<String> = away.iter().map(|p| p.id.clone()).collect();
        let new = there.into_iter().filter(|p| !self.listed.contains(&p.id));
        let new: Vec<Place> = new.cloned().collect();
        for id in away {
            self.listed.remove(&id);
        }
        for place in new {
            self.listed.insert(place.id.clone());
            if let Some(password) = self.passwords.load(place.password()) {
                self.outside.begin(Work::List(Box::new(place), password));
            }
        }
    }

    fn start(&mut self) {
        if self.running.is_some() || self.tools.is_none() {
            return;
        }
        let ready = self
            .config
            .places
            .iter()
            .filter(|p| !p.read_only && !p.repository.is_empty());
        let ready = ready.filter_map(|p| Some((p, self.can_start(p).ok()?)));
        // What someone waits for is first, then what was done the longest time ago.
        let last = |id: &str| self.state.places.get(id).map_or(0, |m| m.past.last_good);
        let first = ready.min_by_key(|(p, asked)| (!asked.is_now, last(&p.id)));
        let Some((place, asked)) = first.map(|(p, asked)| (p.clone(), asked)) else {
            return;
        };
        let Some(password) = self.passwords.load(place.password()) else {
            self.asked.remove(&place.id);
            let text = tr!("The password of the backups can’t be read.");
            let now = self.now;
            let memory = self.memory(&place.id);
            memory.trouble = text.to_owned();
            memory.past.last_try = now;
            memory.past.failures += 1;
            return self.save_state();
        };
        let choice = self.choice();
        let more: Vec<PathBuf> = lines(self.setting("folders")).map(PathBuf::from).collect();
        let memory = self.memory(&place.id).clone();
        let is_first = !memory.past.is_whole;
        let stop = unstoppable();
        let order = Order {
            password,
            memory,
            host: self.state.device.clone(),
            stages: what::stages(&choice.home, &folders::special(), &more),
            exclude: choice.patterns(),
            now: self.situation(),
            sealed: self.sealed.clone(),
            place,
        };
        self.asked.remove(&order.place.id);
        self.running = Some(Running {
            id: order.place.id.clone(),
            stop: stop.clone(),
            asked,
            since: self.now,
            is_first,
            doing: Doing::Preparing,
            progress: Progress::default(),
            waiting: None,
            stopped: None,
        });
        self.outside.begin(Work::Backup {
            id: order.place.id.clone(),
            order: Box::new(order),
            stop,
        });
    }

    fn warn(&mut self) {
        let now = self.situation();
        let places = self.config.places.iter().filter(|p| !p.read_only);
        let due: Vec<_> = places
            .filter_map(|p| {
                Some((
                    p.clone(),
                    plan::warning(&now, &self.state.places.get(&p.id)?.past)?,
                ))
            })
            .collect();
        for (place, days) in due {
            let past = &mut self.memory(&place.id).past;
            past.warned = past.last_good.max(past.since);
            self.save_state();
            let title = trn!(
                "No backup to “{name}” for {count} day",
                "No backup to “{name}” for {count} days",
                days,
                name = place.name
            );
            let why = self.why(&place);
            self.notify(&place.id, &title, &why);
        }
    }

    // -- What comes back -------------------------------------------------------------------------

    pub fn hear(&mut self, input: Input, now: u64) {
        self.now = now;
        match input {
            Input::Commands(commands) => {
                let is_theirs = |c: &Command| match c {
                    Command::Upsert { kind, .. }
                    | Command::Patch { kind, .. }
                    | Command::Destroy { kind, .. } => TYPES.iter().any(|t| *kind == **t),
                    _ => false,
                };
                let theirs: Vec<_> = commands.iter().filter(|c| is_theirs(c)).cloned().collect();
                self.tree.apply(&theirs, str::to_owned, |_, _| ());
                self.rename();
                for command in commands {
                    self.command(command);
                }
            }
            Input::Done(done) => self.done(done),
            Input::Going(Going::Backup(id, step)) => self.step(&id, step),
            Input::Going(Going::Restore(number, progress)) => {
                if let Some(restoring) = self.restoring.get_mut(&number) {
                    restoring.progress = progress;
                }
            }
            Input::News(news) => self.news(news),
            Input::End => {
                self.stop(Stopped::Asked);
                let restoring = self.restoring.values().map(|r| &r.stop);
                for stop in restoring.chain(self.setting_up.values()) {
                    stop.store(true, Ordering::Relaxed);
                }
            }
        }
    }

    /// Devices can get another name.
    fn rename(&mut self) {
        let mut names = BTreeMap::new();
        for place in self
            .config
            .places
            .iter()
            .filter(|p| p.kind == Kind::Device && !p.read_only)
        {
            let name = self.device(&place.device).map_or("", |d| text(d, "name"));
            if !name.is_empty() && name != place.name {
                names.insert(place.id.clone(), clean(&name.replace('\n', " "), 64));
            }
        }
        if names.is_empty() {
            return;
        }
        for place in &mut self.config.places {
            if let Some(name) = names.remove(&place.id) {
                place.name = name;
            }
        }
        self.save_config();
        self.mount();
    }

    fn step(&mut self, id: &str, step: Step) {
        if let Step::Memory(memory) = step {
            // The place can be gone already.
            if self.place(id).is_some() {
                self.state.places.insert(id.to_owned(), *memory);
                self.save_state();
                self.mount();
            }
            return;
        }
        let Some(running) = self.running.as_mut().filter(|r| r.id == id) else {
            return;
        };
        match step {
            Step::Doing(doing) => {
                running.doing = doing;
                running.progress = Progress::default();
            }
            Step::Progress(progress) => running.progress = progress,
            Step::Waiting(why) => running.waiting = why,
            Step::Memory(_) => {}
        }
    }

    fn done(&mut self, done: Done) {
        match done {
            Done::Looked(looked) => self.take_look(looked),
            Done::Backup(id, memory, result) => self.backed_up(&id, *memory, result),
            Done::SetUp(seq, place, result) => self.set_up(seq, *place, result),
            Done::Measured(sizes) => {
                self.is_measuring = false;
                self.sizes = sizes.or(self.sizes.take());
            }
            Done::Restored(restore, result) => self.restored(&restore, result),
            Done::Sealed(sealed) => {
                // The next backup takes it along.
                self.sealed = sealed
                    .filter(|s| hosting::is_sealed(s))
                    .or(self.sealed.take());
            }
            Done::Listed(id, result) => self.listed(&id, result),
        }
    }

    fn take_look(&mut self, looked: Looked) {
        self.is_looking = false;
        self.looked = Some(self.now);
        // If one has come back, there is no reason to wait any longer.
        for (id, (is_there, _)) in &looked.places {
            if *is_there && self.there.get(id).is_some_and(|t| !t.0) {
                self.resting.remove(id);
            }
        }
        self.there = looked.places;
        self.folders = looked.folders;
        self.outside.set_tools(looked.tools.clone());
        self.tools = looked.tools;
    }

    fn backed_up(&mut self, id: &str, mut memory: Memory, result: Result<(), Problem>) {
        let running = self.running.take_if(|r| r.id == id);
        let stopped = running.and_then(|r| r.stopped);
        let Some((name, kind)) = self.place(id).map(|p| (p.name.clone(), p.kind)) else {
            return;
        };
        let before = self.state.places.get(id).cloned().unwrap_or_default();
        let past = &mut memory.past;
        match &result {
            Ok(()) => {}
            Err(_) if matches!(stopped, Some(Stopped::Why(_) | Stopped::Removed)) => {}
            Err(_) if stopped == Some(Stopped::Asked) => {
                // Not again at once
                self.resting.insert(id.to_owned(), self.now + HOUR);
            }
            Err(problem) if problem.can_pass() => {
                tracing::info!("the backup to {id} has to wait: {}", problem.text(&name));
                self.resting.insert(id.to_owned(), self.now + PASSING);
            }
            Err(problem) => {
                past.last_try = self.now;
                past.failures += 1;
                memory.trouble = problem.text(&name);
                tracing::warn!("the backup to {id} has failed: {}", memory.trouble);
            }
        }
        let told = self.told.get(id).is_some_and(|t| *t == memory.trouble);
        if !memory.trouble.is_empty() && !told {
            self.told.insert(id.to_owned(), memory.trouble.clone());
            let title = tr!("Can’t back up to “{name}”", name);
            self.notify(id, &title, &memory.trouble);
        } else if memory.lost > before.lost {
            let title = trn!(
                "{count} earlier backup on “{name}” disappeared",
                "{count} earlier backups on “{name}” disappeared",
                memory.lost - before.lost,
                name
            );
            let text = match kind {
                Kind::Device => {
                    tr!(
                        "They were deleted there. For 30 days, they can be restored on the device that stores them."
                    )
                }
                _ => tr!("They were deleted by something else than Backups."),
            };
            self.notify(id, &title, text);
        } else if result.is_ok() && self.told.remove(id).is_some() {
            self.drawn.withdraw(id, &self.out);
        }
        self.state.places.insert(id.to_owned(), memory);
        self.save_state();
        self.mount();
    }

    fn listed(&mut self, id: &str, result: Result<Vec<Found>, Problem>) {
        let Some(name) = self.place(id).map(|p| p.name.clone()) else {
            return;
        };
        match result {
            Ok(found) => {
                let newest = found.iter().max_by_key(|f| (!f.is_partial, f.time));
                let host = newest.map(|f| f.host.clone()).unwrap_or_default();
                let home = home_of(newest.map_or(&[], |f| &f.paths[..]));
                let memory = self.memory(id);
                let own = found.iter().filter(|f| f.host == host);
                memory.snapshots = own.map(|f| (f.id.clone(), f.time)).collect();
                (memory.host, memory.home) = (host, home);
                memory.trouble.clear();
            }
            Err(problem) => {
                if problem.can_pass() {
                    // Once it is there again
                    self.listed.remove(id);
                }
                self.memory(id).trouble = problem.text(&name);
            }
        }
        self.save_state();
        self.mount();
    }

    /// Say which places there are to look into.
    fn mount(&self) {
        let mounts = self.config.places.iter().filter_map(|place| {
            let memory = self.state.places.get(&place.id)?;
            if memory.snapshots.is_empty() {
                return None;
            }
            Some(Mount {
                password: self.passwords.load(place.password())?,
                host: match place.read_only {
                    true => memory.host.clone(),
                    false => self.state.device.clone(),
                },
                snapshots: memory.snapshots.clone(),
                place: place.clone(),
            })
        });
        self.outside.mount(mounts.collect());
    }

    fn news(&mut self, news: News) {
        match news {
            News::Said(offer, Said::Status { used, devices, .. }) => {
                let shelf = self.shelves.entry(offer).or_default();
                (shelf.used, shelf.devices) = (used, devices);
                shelf.message.clear();
            }
            News::Said(offer, Said::Failed { message }) => {
                tracing::warn!("the store {offer} says: {message}");
                self.shelves.entry(offer).or_default().message = clean(&message, 300);
            }
            News::Wanted if self.config.offers.iter().all(|o| o.to != OWN) => {
                let bytes = self.outside.usual();
                // Whoever wants it hears that there is no space.
                if bytes >= SMALLEST_OFFER {
                    self.add_offer(OWN, OWN_NAME.to_owned(), bytes, "");
                }
            }
            News::Wanted => self.update_offers(),
            News::Came(device, name) => {
                if self.state.names.get(&device) != Some(&name) && self.state.names.len() < 1000 {
                    self.state.names.insert(device, name);
                    self.save_state();
                    self.outside.know(&self.state.names, &self.state.sealed);
                }
            }
            News::Sealed(device, sealed) => {
                let is_known = self.state.sealed.contains_key(&device);
                let is_new = self.state.sealed.get(&device) != Some(&sealed);
                if is_new && (is_known || self.state.sealed.len() < hosting::MOST_SEALED) {
                    self.state.sealed.insert(device, sealed);
                    self.save_state();
                    self.outside.know(&self.state.names, &self.state.sealed);
                }
            }
        }
    }

    // -- What others want --------------------------------------------------------------------------

    fn answer(&self, kind: &str, seq: u64, props: &[Prop]) {
        self.out.batch(|em| em.response(kind, seq, props));
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Request {
                kind, seq, props, ..
            } => {
                if let Some(answer) = self.request(kind.as_str(), seq, &props) {
                    self.answer(kind.as_str(), seq, &answer);
                }
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if local(&target) == MAIN => self.message(kind.as_str(), &props),
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                self.event(kind.as_str(), local(&id), &props);
                let handled = [val("handled", "true")];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
            }
            _ => {}
        }
    }

    /// Returns the answer, if it is there already.
    fn request(&mut self, kind: &str, seq: u64, props: &[Prop]) -> Option<Vec<Prop>> {
        let of = |name| get(props, name).unwrap_or_default();
        match kind {
            "add" => return self.add(seq, props).err(),
            "kit" => {
                let password = match self.passwords.own() {
                    Ok(password) => password,
                    Err(e) => return Some(failed("failed", &format!("{e}."))),
                };
                return Some(vec![
                    val("text", password.text()),
                    val("code", password.code()),
                ]);
            }
            "password" => return Some(self.choose_password(of("text"))),
            "offer" => return Some(self.offer(props)),
            "moments" => self.outside.begin(Work::Moments {
                seq,
                place: of("place").to_owned(),
                path: of("path").to_owned(),
                is_folder: has(props, "folder"),
            }),
            "space" => {
                let device = of("device");
                if !link::is_device(device) {
                    return Some(failed("gone", tr!("The device no longer exists.")));
                }
                self.outside.begin(Work::Info {
                    seq,
                    device: device.to_owned(),
                    name: clean(of("name"), 64),
                });
            }
            "disks" => self.outside.begin(Work::Disks(seq)),
            "restore" => return self.restore(seq, props).err(),
            _ => return Some(vec![val("error", "unhandled")]),
        }
        None
    }

    fn message(&mut self, kind: &str, props: &[Prop]) {
        let of = |name| get(props, name).unwrap_or_default();
        match kind {
            "start" => {
                self.state.paused_until = None;
                self.save_state();
                let asked = Asked {
                    is_now: true,
                    on_metered: has(props, "on-metered"),
                };
                let only = of("place");
                let places = self.config.places.iter().filter(|p| !p.read_only);
                let ids = places
                    .filter(|p| only.is_empty() || p.id == only)
                    .map(|p| p.id.clone());
                self.asked.extend(ids.map(|id| (id, asked)));
            }
            "stop" => {
                self.asked.clear();
                self.stop(Stopped::Asked);
            }
            "pause" => self.pause(of("seconds").parse().unwrap_or(DAY)),
            "resume" => {
                self.state.paused_until = None;
                self.save_state();
            }
            "measure" => {
                let is_old = self.measured.is_none_or(|m| self.now >= m + MEASURED);
                if !self.is_measuring && (is_old || has(props, "anew")) {
                    self.is_measuring = true;
                    self.measured = Some(self.now);
                    self.outside.begin(Work::Measure(self.choice()));
                }
            }
            "leave-out" => self.leave_out(props),
            "remove" => self.remove(of("place")),
            "quota" => {
                let bytes = of("bytes").parse().unwrap_or(0);
                let offer = self.config.offers.iter_mut().find(|o| o.id == of("offer"));
                if let Some(offer) = offer.filter(|_| bytes >= SMALLEST_OFFER) {
                    offer.bytes = bytes;
                    self.save_config();
                    self.update_offers();
                }
            }
            "withdraw" => self.withdraw(of("offer")),
            "undo" => {
                let device = of("device").to_owned();
                if let Ok(day) = of("day").parse() {
                    self.outside
                        .order(of("offer"), &StoreOrder::Undo { device, day });
                }
            }
            "forget" => {
                let device = of("device").to_owned();
                self.state.sealed.remove(&device);
                self.save_state();
                self.outside.know(&self.state.names, &self.state.sealed);
                self.outside
                    .order(of("offer"), &StoreOrder::Forget { device });
            }
            _ => {}
        }
    }

    fn pause(&mut self, seconds: u64) {
        self.state.paused_until = Some(self.now + seconds.min(30 * DAY));
        self.asked.clear();
        self.save_state();
    }

    /// Change the settings about what is in backups. They count from the next one on.
    fn leave_out(&mut self, props: &[Prop]) {
        let is_on = get(props, "on") != Some("false");
        let (key, value, is_in) =
            match (get(props, "rule"), get(props, "path"), get(props, "folder")) {
                // This setting has what isn't left out.
                (Some(rule), ..) if RULES.iter().any(|r| r.id == rule && r.is_choice) => {
                    ("include", rule, !is_on)
                }
                (_, Some(path), _) if path.starts_with('/') => ("exclude", path, is_on),
                // One outside the home folder
                (.., Some(path)) if path.starts_with('/') => ("folders", path, is_on),
                _ => return,
            };
        if value.contains('\n') {
            return;
        }
        let mut all: Vec<String> = lines(self.setting(key)).filter(|v| v != value).collect();
        if is_in {
            all.push(value.to_owned());
        }
        let text = all.join("\n");
        let props = [val("value", &*text), val("type", "list")];
        self.out
            .batch(|em| em.message("set", &format!("set-{key}"), &props));
        self.settings.insert(key, text);
        // The sizes are others now.
        self.measured = None;
    }

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) {
        if let Some(key) = id.strip_prefix("set-") {
            let key = SETTINGS.iter().find(|s| s.0 == key);
            if let Some((key, _)) = key.filter(|_| kind == "change") {
                let value = get(props, "value").unwrap_or_default();
                self.settings.insert(*key, value.to_owned());
                if *key == "upload-limit" {
                    let rate = value.parse::<u64>().unwrap_or(0);
                    self.outside.set_limit(rate.saturating_mul(1000));
                }
            }
            return;
        }
        if let Some(place) = id.strip_prefix("n-") {
            self.drawn.withdraw(place, &self.out);
            if kind == "activate" {
                self.open_app(props);
            }
            return;
        }
        match (id, kind) {
            ("task", "pause") => self.pause(DAY),
            ("task", "resume") => {
                self.state.paused_until = None;
                self.save_state();
            }
            ("task", "cancel") => {
                self.state.paused_until = None;
                self.stop(Stopped::Asked);
            }
            (_, "activate") => self.open_app(props),
            (_, "cancel") => {
                let number = id.strip_prefix("restore-").and_then(|n| n.parse().ok());
                if let Some(one) = number.and_then(|n: u64| self.restoring.get(&n)) {
                    one.stop.store(true, Ordering::Relaxed);
                }
            }
            _ => {}
        }
    }

    fn open_app(&mut self, props: &[Prop]) {
        self.next += 1;
        let props = byo_kit::opening::asked_by(props);
        self.out
            .batch(|em| em.request("launch", self.next, OPENS, &props));
    }

    fn notify(&mut self, id: &str, title: &str, body: &str) {
        self.drawn.notify(id, title, body, &self.out);
    }

    // -- Places ----------------------------------------------------------------------------------

    fn choose_password(&mut self, text: &str) -> Vec<Prop> {
        if self.config.places.iter().any(|p| !p.read_only) || !self.setting_up.is_empty() {
            return failed(
                "exists",
                tr!("The password can only be chosen before the first backup is set up."),
            );
        }
        let Some(password) = Password::choose(text) else {
            return error_props(&Problem::Short, "");
        };
        match self.passwords.save("", &password) {
            Ok(()) => {
                self.sealed_at = None;
                Vec::new()
            }
            Err(e) => failed(
                "failed",
                &tr!("The password can’t be saved: {error}", error = e),
            ),
        }
    }

    /// The answer comes once the repository is there.
    fn add(&mut self, seq: u64, props: &[Prop]) -> Result<(), Vec<Prop>> {
        let of = |name| get(props, name).unwrap_or_default();
        let is_read_only = has(props, "read-only");
        let gone = || failed("gone", tr!("The device no longer exists."));
        let mut place = Place {
            name: clean(&of("name").replace('\n', " "), 64),
            read_only: is_read_only,
            ..Place::default()
        };
        if of("device").is_empty() {
            if !of("path").starts_with('/') {
                return Err(failed("gone", tr!("The folder doesn’t exist.")));
            }
            place.path = of("path").to_owned();
            if place.name.is_empty() {
                let name = place.path.trim_end_matches('/').rsplit('/').next();
                place.name = clean(name.unwrap_or(tr!("Disk")), 64);
            }
        } else {
            let source = self.source(of("device")).filter(|_| is_read_only);
            let device = self.device(of("device")).or(source).ok_or_else(gone)?;
            place.kind = Kind::Device;
            place.device = of("device").to_owned();
            // Not what the app says, as it decides how often there is a backup.
            if source.is_none() && !is(device, "own") {
                place.person = clean(text(device, "person"), 64);
            }
            if place.name.is_empty() {
                place.name = clean(&text(device, "name").replace('\n', " "), 64);
            }
            if is_read_only {
                place.of = Some(of("of"))
                    .filter(|o| link::is_device(o))
                    .ok_or_else(gone)?
                    .to_owned();
            }
            // One that doesn't work can be set up again, such as after the storage was gone for a while.
            let there = self.same_device(&place);
            if let Some(there) = there.filter(|p| !self.is_broken(&p.id)) {
                return Err(failed(
                    "exists",
                    &tr!("Backups already go to “{name}”.", name = there.name),
                ));
            }
        }
        place.id = free_id(
            &place.name,
            self.config.places.iter().map(|p| p.id.as_str()),
        );
        let password = match (is_read_only, of("password")) {
            // The sealed one, which only works with an account
            (true, "") => None,
            (true, text) => Some(Password::read(text).ok_or_else(|| {
                error_props(&crate::engine::Trouble::WrongPassword.into(), &place.name)
            })?),
            (false, _) => {
                let own = self.passwords.own();
                Some(own.map_err(|e| failed("failed", &format!("{e}.")))?)
            }
        };
        let stop = unstoppable();
        self.setting_up.insert(seq, stop.clone());
        self.outside.begin(Work::SetUp {
            seq,
            place: Box::new(place),
            password,
            stop,
        });
        Ok(())
    }

    fn same_device(&self, place: &Place) -> Option<&Place> {
        let is_same = |p: &&Place| (&p.device, &p.of) == (&place.device, &place.of);
        let mut places = self.config.places.iter();
        places.find(is_same).filter(|p| !p.device.is_empty())
    }

    /// The last backup to it has failed, and that won't pass by itself.
    fn is_broken(&self, id: &str) -> bool {
        let memory = self.state.places.get(id);
        memory.is_some_and(|m| !m.trouble.is_empty())
    }

    fn set_up(&mut self, seq: u64, mut place: Place, result: Result<(String, Password), Problem>) {
        self.setting_up.remove(&seq);
        let (repository, password) = match result {
            Ok(found) => found,
            Err(problem) => {
                let props = error_props(&problem, &place.name);
                return self.answer("add", seq, &props);
            }
        };
        let there = |p: &&Place| p.repository == repository && p.read_only == place.read_only;
        if let Some(there) = self.config.places.iter().find(there) {
            let id = there.id.clone();
            if self.is_broken(&id) {
                // The same backups as before are still there.
                self.memory(&id).trouble.clear();
                self.answer("add", seq, &[val("place", &*id)]);
                let asked = Asked {
                    is_now: true,
                    on_metered: false,
                };
                self.asked.insert(id, asked);
                return;
            }
            let text = tr!("Backups already go to “{name}”.", name = there.name);
            return self.answer("add", seq, &failed("exists", &text));
        }
        // What was there before is gone, or this one couldn't have been made.
        if let Some(id) = self.same_device(&place).map(|p| p.id.clone()) {
            self.remove(&id);
        }
        // Another one can have been added meanwhile.
        let places = &self.config.places;
        place.id = free_id(&place.name, places.iter().map(|p| p.id.as_str()));
        place.repository = repository;
        if place.read_only
            && let Err(e) = self.passwords.save(&place.id, &password)
        {
            let text = tr!("The password can’t be saved: {error}", error = e);
            return self.answer("add", seq, &failed("failed", &text));
        }
        let mut memory = Memory::default();
        memory.past.since = self.now;
        self.state.places.insert(place.id.clone(), memory);
        self.answer("add", seq, &[val("place", &*place.id)]);
        self.config.places.push(place);
        self.save_config();
        self.save_state();
        self.looked = None;
    }

    /// What is stored there stays there.
    fn remove(&mut self, id: &str) {
        let Some(at) = self.config.places.iter().position(|p| p.id == id) else {
            return;
        };
        if self.running.as_ref().is_some_and(|r| r.id == id) {
            self.stop(Stopped::Removed);
        }
        let place = self.config.places.remove(at);
        self.passwords.remove(place.password());
        self.state.places.remove(id);
        self.asked.remove(id);
        self.resting.remove(id);
        self.listed.remove(id);
        self.told.remove(id);
        self.drawn.withdraw(id, &self.out);
        self.save_config();
        self.save_state();
        self.mount();
    }

    // -- Restoring ---------------------------------------------------------------------------------

    fn restore(&mut self, seq: u64, props: &[Prop]) -> Result<(), Vec<Prop>> {
        let gone = || failed("gone", tr!("The item isn’t in the backup."));
        let to = get(props, "to")
            .filter(|t| !t.is_empty())
            .map(PathBuf::from);
        if to.as_ref().is_some_and(|t| !t.is_absolute()) {
            return Err(failed("gone", tr!("The folder doesn’t exist.")));
        }
        let mut restore = Restore {
            seq,
            number: 0,
            from: Vec::new(),
            to,
            how: If::Beside,
            is_content: false,
            stop: unstoppable(),
        };
        let mut title = tr!("Restoring files").to_owned();
        if let Some(id) = get(props, "all-of") {
            // The whole home folder, on a new computer
            let memory = self.state.places.get(id).ok_or_else(gone)?;
            let newest = memory.snapshots.iter().max_by_key(|(_, time)| **time);
            let (snapshot, _) = newest.ok_or_else(gone)?;
            let home = match memory.home.is_empty() {
                true => folders::home().to_string_lossy().into_owned(),
                false => memory.home.clone(),
            };
            restore
                .from
                .extend(Address::read(&address(id, snapshot, &home)));
            restore.to.get_or_insert_with(folders::home);
            restore.how = If::NewComputer;
            restore.is_content = true;
            title = tr!("Restoring your files").to_owned();
        } else {
            let places = get(props, "places").unwrap_or_default();
            let places = places.lines().take(MOST_RESTORES);
            restore.from = places
                .filter_map(Address::read)
                .filter(|a| a.split().is_some())
                .collect();
            if let [one] = &restore.from[..]
                && let Some((_, name)) = one.split()
            {
                title = tr!(
                    "Restoring “{name}”",
                    name = byo_kit::page::shorten(&clean(name, 200), 40)
                );
            }
        }
        // Those of another computer have no place here where they were.
        let is_other = |a: &Address| self.place(&a.place).is_none_or(|p| p.read_only);
        if restore.from.is_empty() || (restore.to.is_none() && restore.from.iter().any(is_other)) {
            return Err(gone());
        }
        self.next += 1;
        restore.number = self.next;
        self.restoring.insert(
            restore.number,
            Restoring {
                title,
                since: self.now,
                progress: Progress::default(),
                stop: restore.stop.clone(),
            },
        );
        self.outside.begin(Work::Restore(restore));
        Ok(())
    }

    fn restored(&mut self, restore: &Restore, result: Result<Back, Problem>) {
        self.restoring.remove(&restore.number);
        let id = restore.from.first().map_or("", |a| &a.place);
        let name = self.place(id).map_or(id, |p| &p.name);
        let props = match result {
            Ok(back) => vec![
                val("path", back.path.to_string_lossy().into_owned()),
                val("restored", back.counts.restored.to_string()),
                val("same", back.counts.same.to_string()),
                val("renamed", back.counts.renamed.to_string()),
                val("replaced", back.counts.replaced.to_string()),
                val("problems", back.problems.to_string()),
            ],
            Err(problem) => error_props(&problem, name),
        };
        self.answer("restore", restore.seq, &props);
    }

    // -- Storing for others ------------------------------------------------------------------------

    fn offer(&mut self, props: &[Prop]) -> Vec<Prop> {
        let of = |name| get(props, name).unwrap_or_default();
        let to = of("to");
        let people = self.tree.objects_of_type("linked-person");
        let person = people
            .iter()
            .find(|p| local(&p.id) == to && text(p, "state") == "accepted");
        let name = match person {
            _ if to == OWN => OWN_NAME.to_owned(),
            Some(person) => clean(&text(person, "name").replace('\n', " "), 64),
            None => return failed("gone", tr!("This person isn’t connected with you.")),
        };
        if self.config.offers.iter().any(|o| o.to == to) {
            return failed(
                "exists",
                &tr!("There’s already storage for “{name}”.", name),
            );
        }
        let bytes = of("bytes").parse().unwrap_or(0);
        if bytes < SMALLEST_OFFER {
            return failed("short", tr!("The storage must be at least 1 GB."));
        }
        let folder = of("folder");
        if !folder.is_empty() && !folder.starts_with('/') {
            return failed("gone", tr!("The folder doesn’t exist."));
        }
        vec![val("offer", self.add_offer(to, name, bytes, folder))]
    }

    /// Returns its ID.
    fn add_offer(&mut self, to: &str, name: String, bytes: u64, folder: &str) -> String {
        let id = free_id(&name, self.config.offers.iter().map(|o| o.id.as_str()));
        self.config.offers.push(Offer {
            id: id.clone(),
            to: to.to_owned(),
            name,
            bytes,
            folder: folder.to_owned(),
            is_made: false,
        });
        self.update_offers();
        self.save_config();
        id
    }

    /// With all that is in it
    fn withdraw(&mut self, id: &str) {
        let Some(at) = self.config.offers.iter().position(|o| o.id == id) else {
            return;
        };
        let offer = self.config.offers.remove(at);
        let shelf = self.shelves.remove(id).unwrap_or_default();
        for device in shelf.devices {
            self.state.sealed.remove(&device.device);
            self.state.names.remove(&device.device);
        }
        self.outside.delete(&offer);
        self.outside.know(&self.state.names, &self.state.sealed);
        self.save_config();
        self.save_state();
    }

    /// Where the newest snapshot of a place is, for the app
    fn newest(&self, id: &str) -> Option<String> {
        let memory = self.state.places.get(id)?;
        let time = memory.snapshots.values().max()?;
        Some(name_of(*time, &jiff::tz::TimeZone::system()))
    }
}

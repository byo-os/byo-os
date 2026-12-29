//! The same settings on all devices of a person, as far as `classes.rs` says so. See `TOGETHER.md`.
//!
//! Each device has a [`Registers`] with what all agree on, and knows what is in the files here (`seen`). What is different
//! in a file from `seen` was changed here. What is different in the registers has to be written into a file. Others are
//! only ever asked for their changes: nobody can put anything into another device.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::Prop;
use byo_kit::out::{base64, flag, val};
use byo_kit::props::{get, has, number};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::classes::{Class, class, is_picture, is_shared};
use crate::cx::{Cx, Device, Feature, Part, Partners, Work};
use crate::registers::{Register, Registers, THEMES, is_name};
use crate::stamps::{AHEAD, Clock, Stamp};
use crate::themes::{self, Bundle, is_file_name, is_theme};
use crate::values::{self, Values};

/// The version of what devices say to each other about this. Others don't understand each other.
const PROTOCOL: &str = "1";

/// What is the value of a setting with the path of a picture
const FILE: &str = "file:";

/// About how much goes into an answer
const ANSWER: usize = 300_000;
/// How many changes one can have. Each has some more than 400 bytes.
const MOST_CHANGES: usize = 2000;

const PATIENCE: u64 = 20_000;
const RETRY: u64 = 2000;
/// After something was wrong with a device or a file
const LATER: u64 = 300_000;
/// How often to look at themes and at what can be forgotten
const LOOK: u64 = 600_000;
/// The other device gets to ask first, if it is the new one.
const POLITE: u64 = 600_000;

/// If a setting goes back that often within a minute, something here and another device don't agree.
const FLIPS: usize = 5;
/// How many devices are told that a question was answered
const MOST_KEPT: usize = 100;
const MINUTE: u64 = 60_000;
const HOUR: u64 = 3_600_000;

/// What is larger waits for a network where data costs nothing.
const LARGE: u64 = 5 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
enum Mode {
    /// The settings are only for this device.
    #[default]
    Alone,
    Joining(Stage),
    Joined,
}

/// The steps of taking over the settings of another device
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Stage {
    Fetching,
    BackingUp,
    /// Finding out what is here now
    Reading,
}

/// How far we are with the changes of another device
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Progress {
    epoch: String,
    upto: u64,
}

/// What is on the disk
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stored {
    mode: Mode,
    /// Whose settings we take over
    from: Device,
    /// Someone has answered the question.
    is_answered: bool,
    /// The devices that there were when someone chose to keep the settings here. They don't have to ask any more.
    kept: BTreeSet<Device>,
    /// Our numbers of changes only make sense together with this one.
    epoch: String,
    clock: Clock,
    registers: Registers,
    seen: BTreeMap<String, Values>,
    progress: BTreeMap<Device, Progress>,
}

#[derive(Debug, Default)]
struct Domain {
    /// Which version was read last
    version: String,
    is_dirty: bool,
    phase: Phase,
    /// It couldn't be changed, so it isn't tried again before then.
    until: u64,
}

#[derive(Debug, Default)]
enum Phase {
    #[default]
    Idle,
    Reading(u64, u64),
    /// With what will be in the file then
    Editing(u64, u64, Vec<(String, Option<Value>)>),
}

/// Asking a device for its changes
#[derive(Debug)]
struct Fetch {
    seq: Option<u64>,
    /// For how long to wait for the answer, or before asking again
    until: u64,
    after: u64,
    /// Something wasn't taken, so it has to be asked for again.
    is_partial: bool,
    has_more: bool,
}

#[derive(Debug)]
struct Download {
    name: String,
    device: Device,
    seq: Option<u64>,
    at: u64,
    until: u64,
}

#[derive(Debug, Default)]
struct Flips {
    before: Option<Value>,
    at: VecDeque<u64>,
    stopped: u64,
}

#[derive(Debug, Default)]
pub struct Settings {
    stored: Stored,
    is_changed: bool,
    domains: BTreeMap<String, Domain>,
    fetching: BTreeMap<Device, Fetch>,
    /// The epoch and number of changes that each device had when it was asked last
    checked: BTreeMap<Device, (String, String)>,
    /// The names of files, and where they are here
    files: BTreeMap<String, String>,
    /// Pictures here, and the names that they have for others. `None` if one stays here.
    pictures: HashMap<String, Option<String>>,
    hashing: BTreeSet<String>,
    download: Option<Download>,
    /// When to try again to get a file, and from which devices it didn't come
    failed: HashMap<String, (u64, BTreeSet<Device>)>,
    /// Files that are too large for the network that there is
    held: BTreeSet<String>,
    installing: BTreeSet<String>,
    flips: HashMap<(String, String), Flips>,
    looked: Option<u64>,
    are_themes_known: bool,
    alone_since: Option<u64>,
    question: Option<Vec<Device>>,
    message: Option<(String, u64)>,
    clocks: BTreeMap<Device, i64>,
    shown: Vec<Prop>,
}

/// Which devices a setting of this class is for
fn scope(class: Class, cx: &Cx) -> String {
    match class {
        Class::Kind => {
            let kind = match cx.kind.as_str() {
                "phone" => "phone",
                "tablet" => "tablet",
                "tv" => "tv",
                _ => "computer",
            };
            format!("{kind}-{}", std::env::consts::OS)
        }
        _ => String::new(),
    }
}

fn class_of(domain: &str, key: &str) -> Class {
    match domain {
        THEMES if is_theme(key) => Class::Person,
        THEMES => Class::Device,
        _ if is_name(key) => class(domain, key),
        _ => Class::Device,
    }
}

fn bundle(value: &Value) -> Option<Bundle> {
    let bundle = Bundle::deserialize(value).ok()?;
    bundle.is_sound().then_some(bundle)
}

impl Settings {
    /// `files` are those from other devices that are here already, with their paths.
    pub fn new(mut stored: Stored, files: BTreeMap<String, String>, epoch: String) -> Self {
        // Each time another one, as the last changes from before a crash may not be on the disk, and their numbers come again.
        stored.epoch = epoch;
        Self {
            stored,
            files,
            is_changed: true,
            ..Self::default()
        }
    }

    /// With whom there should be a connection
    pub fn partners(&self) -> Partners {
        match self.stored.mode {
            Mode::Joining(_) => Partners::Only(self.stored.from.clone()),
            Mode::Alone | Mode::Joined => Partners::Everyone,
        }
    }

    fn is_reading(&self) -> bool {
        matches!(
            self.stored.mode,
            Mode::Joined | Mode::Joining(Stage::Reading)
        )
    }

    // -- Files here -------------------------------------------------------------

    /// A `settings-domain` has come or changed.
    pub fn here(&mut self, cx: &Cx) {
        for (_, object) in cx.objects.of("settings-domain") {
            let name = object.text("name");
            if !is_shared(name) {
                continue;
            }
            let version = object.text("version");
            let domain = self
                .domains
                .entry(name.to_owned())
                .or_insert_with(|| Domain {
                    is_dirty: true,
                    ..Domain::default()
                });
            if domain.version != version {
                version.clone_into(&mut domain.version);
                domain.is_dirty = true;
                domain.until = 0;
            }
        }
    }

    fn dirty(&mut self, name: &str) {
        if let Some(domain) = self.domains.get_mut(name) {
            domain.is_dirty = true;
        } else if is_shared(name) {
            // There may be no file of that name yet.
            let domain = Domain {
                is_dirty: true,
                ..Domain::default()
            };
            self.domains.insert(name.to_owned(), domain);
        }
    }

    fn all_dirty(&mut self) {
        for domain in self.domains.values_mut() {
            domain.is_dirty = true;
        }
        self.are_themes_known = false;
        self.looked = None;
    }

    /// Whether we know what is in all files
    fn is_read(&self) -> bool {
        let is_done = |d: &Domain| !d.is_dirty && matches!(d.phase, Phase::Idle);
        self.are_themes_known && self.hashing.is_empty() && self.domains.values().all(is_done)
    }

    fn read_files(&mut self, cx: &mut Cx) {
        if !self.is_reading() {
            return;
        }
        let now = cx.now;
        for (name, domain) in &mut self.domains {
            match &domain.phase {
                Phase::Reading(_, until) | Phase::Editing(_, until, _) if *until <= now => {
                    domain.phase = Phase::Idle;
                    domain.is_dirty = true;
                }
                _ => {}
            }
            if domain.is_dirty && matches!(domain.phase, Phase::Idle) {
                if domain.until > now {
                    cx.wake_at(domain.until);
                    continue;
                }
                let ask = [val("domain", name.as_str())];
                let seq = cx.ask("read", "settings:all", &ask);
                domain.phase = Phase::Reading(seq, now + PATIENCE);
                domain.is_dirty = false;
                cx.wake_at(now + PATIENCE);
            }
        }
    }

    /// The name of a picture for others. `Err` if that isn't known yet.
    fn picture(&mut self, value: &Value, cx: &mut Cx) -> Result<Option<Value>, ()> {
        let Some(path) = value.as_str().filter(|p| p.starts_with('/')) else {
            // Something like `none`, or nothing
            return Ok(Some(value.clone()));
        };
        let known = self.files.iter().find(|(_, p)| *p == path);
        let name = match (known, self.pictures.get(path)) {
            (Some((name, _)), _) => Some(name.clone()),
            (None, Some(name)) => name.clone(),
            (None, None) => {
                if self.hashing.insert(path.to_owned()) {
                    cx.work.push(Work::Hash(path.to_owned()));
                }
                return Err(());
            }
        };
        Ok(name.map(|name| format!("{FILE}{name}").into()))
    }

    pub fn hashed(&mut self, path: String, name: Option<String>, cx: &mut Cx) {
        self.hashing.remove(&path);
        // Such as a wallpaper that is on a disk that isn't there any more
        if name.is_none() {
            tracing::info!("a picture isn't sent to other devices");
        }
        self.pictures.insert(path, name);
        self.dirty("desktop");
        self.go_on(cx);
    }

    /// The settings in a file that are for other devices, too, with what they are for others. Those that have to wait are in
    /// the second list.
    fn shared(&mut self, name: &str, text: &str, cx: &mut Cx) -> Option<(Values, Vec<String>)> {
        let (mut all, mut waiting) = (Values::new(), Vec::new());
        for (key, value) in values::read(text)? {
            if class_of(name, &key) == Class::Device {
                continue;
            }
            let value = match is_picture(name, &key) {
                true => match self.picture(&value, cx) {
                    Ok(Some(value)) => value,
                    Ok(None) | Err(()) => {
                        waiting.push(key);
                        continue;
                    }
                },
                false => value,
            };
            all.insert(key, value);
        }
        Some((all, waiting))
    }

    /// Find out what was changed here since the last time.
    fn compare(&mut self, name: &str, now_there: &Values, waiting: &[String], cx: &mut Cx) {
        let seen = self.stored.seen.entry(name.to_owned()).or_default();
        let keys = now_there.keys().chain(seen.keys());
        let keys = keys.filter(|k| now_there.get(*k) != seen.get(*k) && !waiting.contains(k));
        let changed: BTreeSet<String> = keys.cloned().collect();
        if changed.is_empty() {
            return;
        }
        self.is_changed = true;
        if self.stored.mode != Mode::Joined {
            // They only count once we have joined.
            seen.clone_from(now_there);
            return;
        }
        // What was changed at once stays together everywhere.
        let stamp = self.stored.clock.next(cx.clock, &cx.me);
        if name == "appearance" && changed.contains("theme") {
            // Others have to get the theme together with this, and it may be a new one.
            self.are_themes_known = false;
            self.looked = None;
        }
        for key in changed {
            let value = now_there.get(&key).cloned();
            // A theme that isn't here any more may still be used on another device.
            if name == THEMES && value.is_none() {
                continue;
            }
            let seen = self.stored.seen.entry(name.to_owned()).or_default();
            match &value {
                Some(value) => drop(seen.insert(key.clone(), value.clone())),
                None => drop(seen.remove(&key)),
            }
            if self.is_flipping(name, &key, value.as_ref(), cx) {
                continue;
            }
            let register = Register {
                domain: name.to_owned(),
                scope: scope(class_of(name, &key), cx),
                key,
                value,
                stamp: stamp.clone(),
            };
            if register.is_sound() {
                self.stored.registers.put(register);
            }
        }
    }

    /// Whether something here always puts back what comes from another device
    fn is_flipping(&mut self, name: &str, key: &str, value: Option<&Value>, cx: &mut Cx) -> bool {
        let id = (name.to_owned(), key.to_owned());
        let now = cx.now;
        let Some(flips) = self.flips.get_mut(&id) else {
            return false;
        };
        if flips.stopped > now {
            return true;
        }
        if flips.before.as_ref() == value {
            flips.at.push_back(now);
        }
        while flips.at.front().is_some_and(|at| at + MINUTE < now) {
            flips.at.pop_front();
        }
        if flips.at.len() <= FLIPS {
            return false;
        }
        flips.at.clear();
        flips.stopped = now + HOUR;
        let text = format!(
            "“{key}” in “{name}” keeps changing back, so it isn’t the same on all devices for now."
        );
        self.tell("A setting isn’t synchronized", &text, cx);
        true
    }

    // -- What is different in the registers ---------------------------------------

    /// The settings of a domain that aren't in the file as they should be
    fn pending(&self, name: &str, cx: &Cx) -> Vec<&Register> {
        let empty = Values::new();
        let seen = self.stored.seen.get(name).unwrap_or(&empty);
        let is_stopped = |key: &str| {
            let id = (name.to_owned(), key.to_owned());
            self.flips.get(&id).is_some_and(|f| f.stopped > cx.now)
        };
        let is_ours = |r: &&Register| {
            let class = class_of(name, &r.key);
            class != Class::Device && r.scope == scope(class, cx)
        };
        let all = self.stored.registers.of(name).filter(is_ours);
        all.filter(|r| r.value.as_ref() != seen.get(&r.key) && !is_stopped(&r.key))
            .collect()
    }

    /// The files that a value needs and that aren't here yet. `None` if the value makes no sense.
    fn missing(&self, register: &Register) -> Option<Vec<String>> {
        let Some(value) = &register.value else {
            return Some(Vec::new());
        };
        let is_here = |name: &String| self.files.contains_key(name);
        if register.domain == THEMES {
            let files = bundle(value)?.files.into_iter().map(|f| f.name);
            return Some(files.filter(|name| !is_here(name)).collect());
        }
        if is_picture(&register.domain, &register.key)
            && let Some(name) = value.as_str()?.strip_prefix(FILE)
        {
            let name = Some(name.to_owned()).filter(|n| is_file_name(n))?;
            return Some(Some(name).filter(|n| !is_here(n)).into_iter().collect());
        }
        Some(Vec::new())
    }

    /// Whether a theme has to be there before it is chosen
    fn needs_theme(&self, register: &Register, cx: &Cx) -> bool {
        let is_theme = register.domain == "appearance" && register.key == "theme";
        let id = register.value.as_ref().and_then(Value::as_str);
        is_theme
            && id.is_some_and(|id| {
                let mut waiting = self.pending(THEMES, cx).into_iter();
                waiting.any(|r| r.key == id && self.missing(r).is_some())
            })
    }

    /// Write what others have changed.
    fn apply(&mut self, name: &str, text: &str, cx: &mut Cx) {
        if self.stored.mode != Mode::Joined {
            return;
        }
        let mut held: Vec<Stamp> = Vec::new();
        let mut changes = Vec::new();
        let pending = self.pending(name, cx);
        for register in &pending {
            let is_held = self.missing(register).is_some_and(|m| !m.is_empty());
            if is_held || self.needs_theme(register, cx) {
                held.push(register.stamp.clone());
            }
        }
        for register in pending {
            // Half of what was chosen together would look broken.
            if held.contains(&register.stamp) || self.missing(register).is_none() {
                continue;
            }
            // Someone may just have chosen another picture here.
            if is_picture(name, &register.key) && !self.hashing.is_empty() {
                continue;
            }
            let value = match &register.value {
                Some(Value::String(s)) if is_picture(name, &register.key) => {
                    let path = s.strip_prefix(FILE).and_then(|name| self.files.get(name));
                    match path {
                        Some(path) => Some(path.clone().into()),
                        // A path that is only right on the other device
                        None if s.starts_with('/') => continue,
                        None => register.value.clone(),
                    }
                }
                Some(value) if values::to_toml(value).is_none() => continue,
                value => value.clone(),
            };
            changes.push((register.key.clone(), value, register.value.clone()));
        }
        if changes.is_empty() {
            return;
        }
        let new: Vec<_> = changes
            .iter()
            .map(|(k, v, _)| (k.clone(), v.clone()))
            .collect();
        let Some(new) = values::change(text, &new) else {
            tracing::warn!("the file {name}.toml can't be changed");
            return;
        };
        let written = changes
            .into_iter()
            .map(|(key, _, shared)| (key, shared))
            .collect();
        if new == text {
            return self.written(name, written);
        }
        let props = [val("domain", name), val("text", new), val("was", text)];
        let seq = cx.ask("edit", "settings:all", &props);
        if let Some(domain) = self.domains.get_mut(name) {
            domain.phase = Phase::Editing(seq, cx.now + PATIENCE, written);
        }
        cx.wake_at(cx.now + PATIENCE);
    }

    fn written(&mut self, name: &str, changes: Vec<(String, Option<Value>)>) {
        let seen = self.stored.seen.entry(name.to_owned()).or_default();
        for (key, value) in changes {
            let before = match value {
                Some(value) => seen.insert(key.clone(), value),
                None => seen.remove(&key),
            };
            self.flips.entry((name.to_owned(), key)).or_default().before = before;
        }
        self.is_changed = true;
    }

    // -- Themes -----------------------------------------------------------------

    pub fn themes(&mut self, all: BTreeMap<String, Bundle>, cx: &mut Cx) {
        self.are_themes_known = true;
        let mut values = Values::new();
        for (id, bundle) in all {
            if let Ok(value) = serde_json::to_value(&bundle) {
                values.insert(id, value);
            }
        }
        // One that is just being written may be here only in part.
        let waiting: Vec<String> = self.installing.iter().cloned().collect();
        self.compare(THEMES, &values, &waiting, cx);
        self.go_on(cx);
    }

    fn install_themes(&mut self, cx: &mut Cx) {
        if self.stored.mode != Mode::Joined {
            return;
        }
        let mut ready = Vec::new();
        for register in self.pending(THEMES, cx) {
            let is_ready = self.missing(register).is_some_and(|m| m.is_empty());
            let bundle = register
                .value
                .as_ref()
                .filter(|_| is_ready)
                .and_then(bundle);
            if let Some(bundle) = bundle
                && !self.installing.contains(&register.key)
            {
                ready.push((register.key.clone(), bundle));
            }
        }
        for (id, bundle) in ready {
            self.installing.insert(id.clone());
            cx.work.push(Work::Install(id, bundle));
        }
    }

    pub fn installed(&mut self, id: &str, is_done: bool, cx: &mut Cx) {
        self.installing.remove(id);
        let register = self.stored.registers.get(THEMES, id, "");
        let value = register.and_then(|r| r.value.clone());
        // If it can't be written, the rest goes on without it.
        if !is_done {
            tracing::warn!("the theme {id} of another device can't be written");
        }
        self.written(THEMES, vec![(id.to_owned(), value)]);
        self.dirty("appearance");
        self.go_on(cx);
    }

    // -- Files from other devices -------------------------------------------------

    fn wanted_files(&self, cx: &Cx) -> Vec<String> {
        if self.stored.mode != Mode::Joined {
            return Vec::new();
        }
        let mut names = Vec::new();
        for domain in [THEMES, "desktop"] {
            let all = self.pending(domain, cx);
            names.extend(all.into_iter().filter_map(|r| self.missing(r)).flatten());
        }
        names
    }

    fn is_metered(cx: &Cx) -> bool {
        let networks = cx.objects.of("network");
        let mut on = networks
            .iter()
            .filter(|(_, n)| n.text("state") == "connected");
        on.any(|(_, n)| n.has("metered"))
    }

    fn download(&mut self, cx: &mut Cx) {
        let now = cx.now;
        if !Self::is_metered(cx) {
            self.held.clear();
        }
        if let Some(download) = &self.download {
            if download.until > now {
                return cx.wake_at(download.until);
            }
            self.not_there(cx);
        }
        self.failed.retain(|_, (until, _)| *until > now);
        let devices = cx.open(Feature::Settings);
        for name in self.wanted_files(cx) {
            if self.held.contains(&name) {
                continue;
            }
            let failed = self.failed.get(&name).map(|(_, from)| from);
            let is_left = |d: &&Device| failed.is_none_or(|f| !f.contains(*d));
            let Some(device) = devices.iter().find(is_left) else {
                continue;
            };
            self.download = Some(Download {
                name,
                device: device.clone(),
                seq: None,
                at: 0,
                until: 0,
            });
            return self.next_part(cx);
        }
    }

    fn next_part(&mut self, cx: &mut Cx) {
        let Some(download) = &mut self.download else {
            return;
        };
        let props = [
            val("name", download.name.as_str()),
            val("at", download.at.to_string()),
        ];
        let device = download.device.clone();
        download.until = cx.now + PATIENCE;
        cx.wake_at(download.until);
        download.seq = cx.ask_there(
            &device,
            Feature::Settings,
            "part",
            "together:settings",
            &props,
        );
        if download.seq.is_none() {
            self.not_there(cx);
        }
    }

    /// Try another device, or later.
    fn not_there(&mut self, cx: &mut Cx) {
        if let Some(download) = self.download.take() {
            let failed = self.failed.entry(download.name).or_default();
            failed.0 = cx.now + LATER;
            failed.1.insert(download.device);
            cx.wake_at(cx.now + 1);
        }
    }

    fn part(&mut self, props: &[Prop], cx: &mut Cx) {
        let Some(download) = &mut self.download else {
            return;
        };
        download.seq = None;
        let data = get(props, "data").and_then(|d| BASE64.decode(d).ok());
        let size = number(props, "size").map(|s| s as u64);
        let (Some(data), Some(size)) = (data, size) else {
            return self.not_there(cx);
        };
        if size > LARGE && Self::is_metered(cx) {
            self.held.insert(download.name.clone());
            self.download = None;
            return;
        }
        let end = download.at + data.len() as u64;
        if size > themes::LARGEST || end > size || (data.is_empty() && end < size) {
            return self.not_there(cx);
        }
        let part = Part {
            name: download.name.clone(),
            at: download.at,
            data,
            is_last: end == size,
        };
        download.at = end;
        cx.work.push(Work::KeepPart(part));
    }

    pub fn kept(&mut self, name: &str, result: Result<Option<String>, ()>, cx: &mut Cx) {
        if self.download.as_ref().is_none_or(|d| d.name != name) {
            return;
        }
        match result {
            Ok(None) => return self.next_part(cx),
            Ok(Some(path)) => {
                self.files.insert(name.to_owned(), path);
                self.download = None;
                self.dirty("desktop");
            }
            Err(()) => self.not_there(cx),
        }
        self.go_on(cx);
    }

    // -- What other devices ask ---------------------------------------------------

    pub fn request(&mut self, kind: &str, seq: u64, id: &str, props: &[Prop], cx: &mut Cx) -> bool {
        if id != "settings" || !matches!(kind, "changes" | "part") {
            return false;
        }
        let at = |name| number(props, name).map_or(0, |n| n.max(0.0) as u64);
        if !cx.choices.has(Feature::Settings) {
            cx.answer(kind, seq, &[val("error", "off")]);
        } else if kind == "part" {
            let name = get(props, "name").unwrap_or_default().to_owned();
            // Only files of settings, and not any that others could think of
            if self.is_ours(&name) {
                cx.work.push(Work::ReadFile {
                    seq,
                    name,
                    at: at("at"),
                });
            } else {
                cx.answer(kind, seq, &[val("error", "unknown")]);
            }
        } else {
            let answer = self.changes(props, at("after"), cx);
            cx.answer(kind, seq, &answer);
        }
        true
    }

    fn is_ours(&self, name: &str) -> bool {
        let has_it = |r: &Register| match &r.value {
            Some(Value::String(s)) => s.strip_prefix(FILE) == Some(name),
            Some(value) if r.domain == THEMES => {
                bundle(value).is_some_and(|b| b.files.iter().any(|f| f.name == name))
            }
            _ => false,
        };
        is_file_name(name) && self.stored.registers.iter().any(has_it)
    }

    pub fn read_file(&mut self, seq: u64, data: Option<(u64, Vec<u8>)>, cx: &mut Cx) {
        match data {
            Some((size, data)) => {
                let props = [val("size", size.to_string()), val("data", base64(&data))];
                cx.answer("part", seq, &props);
            }
            None => cx.answer("part", seq, &[val("error", "unknown")]),
        }
    }

    fn changes(&mut self, props: &[Prop], after: u64, cx: &mut Cx) -> Vec<Prop> {
        match self.stored.mode {
            // Someone has chosen on another device to use our settings there. So from now on, they are for both.
            Mode::Alone if has(props, "joining") => self.join(cx),
            // If both have chosen the other one at the same time, only one can.
            Mode::Joining(_)
                if has(props, "joining")
                    && get(props, "from") == Some(self.stored.from.as_str())
                    && cx.me < self.stored.from =>
            {
                self.join(cx);
            }
            _ => {}
        }
        let clock = val("clock", cx.clock.to_string());
        if self.stored.mode != Mode::Joined || !self.is_read() {
            return vec![val("error", "wait"), clock];
        }
        // Whoever has numbers of an older list of ours begins anew.
        let is_known = get(props, "epoch") == Some(self.stored.epoch.as_str());
        let after = if is_known { after } else { 0 };
        let (some, upto, has_more) = self.stored.registers.after(after, ANSWER);
        let mut answer = vec![
            val("epoch", self.stored.epoch.as_str()),
            val("upto", upto.to_string()),
            clock,
            val("values", serde_json::to_string(&some).unwrap_or_default()),
        ];
        answer.extend(has_more.then(|| flag("more")));
        answer
    }

    /// What is here counts from now on.
    fn join(&mut self, cx: &mut Cx) {
        self.stored.mode = Mode::Joined;
        self.stored.from.clear();
        self.stored.is_answered = true;
        self.stored.kept.clear();
        self.stored.seen.clear();
        self.is_changed = true;
        self.fetching.clear();
        self.checked.clear();
        self.all_dirty();
        // Others may have had something for a while that didn't matter until now.
        for device in cx.open(Feature::Settings) {
            self.there(&device, cx);
        }
        self.go_on(cx);
    }

    // -- Asking other devices -------------------------------------------------------

    pub fn opened(&mut self, device: &str, cx: &mut Cx) {
        for (_, from) in self.failed.values_mut() {
            from.remove(device);
        }
        self.failed.retain(|_, (_, from)| !from.is_empty());
        self.go_on(cx);
    }

    /// `shared-settings` there has come or changed.
    pub fn there(&mut self, device: &str, cx: &mut Cx) {
        if self.stored.mode == Mode::Alone {
            return self.go_on(cx);
        }
        let far = cx.far(device, Feature::Settings);
        let shared = far.and_then(|f| f.get("together:settings"));
        let Some(shared) = shared.filter(|s| s.text("protocol") == PROTOCOL) else {
            return self.go_on(cx);
        };
        let progress = self
            .stored
            .progress
            .get(device)
            .cloned()
            .unwrap_or_default();
        // One that keeps its settings for itself isn't asked, unless someone has chosen it here.
        let is_joined = shared.text("state") == "joined";
        let state = (
            shared.text("epoch").to_owned(),
            shared.text("changed").to_owned(),
        );
        let is_later = shared
            .number("changed")
            .is_some_and(|c| c > progress.upto as f64);
        // Once for each state that it says it has, or one that never tells the truth would be asked all the time.
        let is_new = is_joined
            && (state.0 != progress.epoch || is_later)
            && self.checked.get(device) != Some(&state);
        let is_first = self.stored.mode == Mode::Joining(Stage::Fetching);
        if (is_new || is_first) && !self.fetching.contains_key(device) {
            let fetch = Fetch {
                seq: None,
                until: 0,
                after: progress.upto,
                is_partial: false,
                has_more: false,
            };
            self.checked.insert(device.to_owned(), state);
            self.fetching.insert(device.to_owned(), fetch);
        }
        self.go_on(cx);
    }

    fn fetch(&mut self, cx: &mut Cx) {
        let is_joining = matches!(self.stored.mode, Mode::Joining(Stage::Fetching));
        if !is_joining && self.stored.mode != Mode::Joined {
            return;
        }
        let me = cx.me.clone();
        for (device, fetch) in &mut self.fetching {
            if fetch.until > cx.now {
                cx.wake_at(fetch.until);
                continue;
            }
            let progress = self.stored.progress.get(device);
            let epoch = progress.map(|p| p.epoch.clone()).unwrap_or_default();
            let mut props = vec![
                val("after", fetch.after.to_string()),
                val("epoch", epoch),
                val("from", me.as_str()),
            ];
            props.extend(is_joining.then(|| flag("joining")));
            fetch.seq = cx.ask_there(
                device,
                Feature::Settings,
                "changes",
                "together:settings",
                &props,
            );
            fetch.until = cx.now + PATIENCE;
            cx.wake_at(fetch.until);
        }
    }

    pub fn closed(&mut self, device: &str, cx: &mut Cx) {
        self.fetching.remove(device);
        self.checked.remove(device);
        self.clocks.remove(device);
        if self.download.as_ref().is_some_and(|d| d.device == device) {
            self.not_there(cx);
        }
    }

    pub fn answer(&mut self, seq: u64, props: &[Prop], cx: &mut Cx) -> bool {
        if self.download.as_ref().is_some_and(|d| d.seq == Some(seq)) {
            self.part(props, cx);
            self.go_on(cx);
            return true;
        }
        let mut fetching = self.fetching.iter();
        if let Some((device, _)) = fetching.find(|(_, f)| f.seq == Some(seq)) {
            let device = device.clone();
            self.changed_there(&device, props, cx);
            // There may be something new since it was asked.
            self.there(&device, cx);
            return true;
        }
        let is_it = |d: &Domain| match &d.phase {
            Phase::Reading(s, _) | Phase::Editing(s, ..) => *s == seq,
            Phase::Idle => false,
        };
        let found = self.domains.iter_mut().find(|(_, d)| is_it(d));
        let Some((name, domain)) = found else {
            return false;
        };
        let name = name.clone();
        match std::mem::take(&mut domain.phase) {
            Phase::Editing(_, _, changes) => match get(props, "error") {
                None => self.written(&name, changes),
                // Someone was faster, so it is compared again.
                Some("changed") => domain.is_dirty = true,
                Some(error) => {
                    tracing::warn!("{name}.toml can't be changed: {error}");
                    domain.is_dirty = true;
                    domain.until = cx.now + LATER;
                }
            },
            _ if has(props, "error") || has(props, "mistake") => {
                // It is read again once someone has corrected it.
                tracing::info!("{name}.toml can't be read now");
            }
            _ => {
                let text = get(props, "own").unwrap_or_default().to_owned();
                if let Some((there, waiting)) = self.shared(&name, &text, cx) {
                    self.compare(&name, &there, &waiting, cx);
                    self.apply(&name, &text, cx);
                }
            }
        }
        self.go_on(cx);
        true
    }

    fn changed_there(&mut self, device: &str, props: &[Prop], cx: &mut Cx) {
        let now = cx.now;
        if let Some(clock) = number(props, "clock") {
            let difference = (clock.clamp(-1e15, 1e15) as i64).saturating_sub(cx.clock);
            match difference.abs() > AHEAD {
                true => self.clocks.insert(device.to_owned(), difference),
                false => self.clocks.remove(device),
            };
        }
        let Some(fetch) = self.fetching.get_mut(device) else {
            return;
        };
        fetch.seq = None;
        if let Some(error) = get(props, "error") {
            // It is still reading its own.
            fetch.until = now + if error == "wait" { RETRY } else { LATER };
            return;
        }
        let epoch = get(props, "epoch").filter(|e| is_name(e));
        let upto = number(props, "upto").filter(|u| (0.0..1e15).contains(u));
        let values = get(props, "values");
        let values = values.and_then(|v| serde_json::from_str::<Vec<Register>>(v).ok());
        let (Some(epoch), Some(upto), Some(values)) = (epoch, upto, values) else {
            fetch.until = now + LATER;
            return;
        };
        let upto = upto as u64;
        let old = self.stored.progress.get(device);
        let is_other = old.is_none_or(|p| p.epoch != epoch);
        fetch.has_more = has(props, "more");
        // One that says that there is more, but not what, would be asked for ever.
        let is_stuck = fetch.has_more && !is_other && upto <= fetch.after;
        if is_stuck || values.len() > MOST_CHANGES {
            fetch.until = now + LATER;
            return;
        }
        let mut names = BTreeSet::new();
        for register in values {
            if !register.is_sound() {
                continue;
            }
            // A clock that is far ahead isn't believed. If ours is behind, it is taken once that is right.
            if !self.stored.clock.hear(&register.stamp, cx.clock) {
                fetch.is_partial = true;
                continue;
            }
            let name = register.domain.clone();
            if self.stored.registers.put(register) {
                names.insert(name);
            }
        }
        fetch.after = upto;
        fetch.until = 0;
        if is_other {
            let new = Progress {
                epoch: epoch.to_owned(),
                upto: 0,
            };
            self.stored.progress.insert(device.to_owned(), new);
        }
        if !fetch.has_more
            && let Some(progress) = self.stored.progress.get_mut(device)
        {
            if fetch.is_partial {
                // All that wasn't taken comes again.
                fetch.after = progress.upto;
                fetch.is_partial = false;
                fetch.until = now + LATER;
            } else {
                progress.upto = upto;
                self.fetching.remove(device);
                if self.stored.mode == Mode::Joining(Stage::Fetching) && self.stored.from == device
                {
                    self.stored.mode = Mode::Joining(Stage::BackingUp);
                    self.looked = Some(now);
                    cx.work.push(Work::BackUp);
                }
            }
        }
        self.is_changed = true;
        names.iter().for_each(|name| self.dirty(name));
    }

    // -- Joining --------------------------------------------------------------------

    /// Take over the settings of another device. What is different here is replaced, after it was kept elsewhere.
    pub fn use_from(&mut self, device: &str, cx: &mut Cx) -> bool {
        let is_own = cx
            .devices
            .get(device)
            .is_some_and(|d| d.is_own && !d.is_shared);
        if !is_own || !cx.choices.has(Feature::Settings) {
            return false;
        }
        self.stored.mode = Mode::Joining(Stage::Fetching);
        device.clone_into(&mut self.stored.from);
        self.stored.is_answered = true;
        self.stored.kept.clear();
        self.stored.registers = Registers::default();
        self.stored.seen.clear();
        self.stored.progress.clear();
        self.fetching.clear();
        self.checked.clear();
        self.is_changed = true;
        if cx.is_open(device, Feature::Settings) {
            self.there(device, cx);
        }
        self.go_on(cx);
        true
    }

    /// The settings here are only for this device, until another one asks for them.
    pub fn keep_own(&mut self, cx: &mut Cx) {
        self.stored.mode = Mode::Alone;
        self.stored.from.clear();
        self.stored.is_answered = true;
        // The connections stay, but nothing is fetched any more.
        self.fetching.clear();
        self.checked.clear();
        self.clocks.clear();
        self.download = None;
        self.is_changed = true;
        self.go_on(cx);
    }

    pub fn backed_up(&mut self, is_done: bool, cx: &mut Cx) {
        if self.stored.mode != Mode::Joining(Stage::BackingUp) {
            return;
        }
        if is_done {
            self.stored.mode = Mode::Joining(Stage::Reading);
            self.all_dirty();
        } else {
            self.keep_own(cx);
            let text =
                "The settings of this computer couldn’t be backed up, so nothing was changed.";
            self.tell("Can’t use the settings of another device", text, cx);
        }
        self.is_changed = true;
        self.go_on(cx);
    }

    /// We know what is here, and what the other device has, so the change can be made.
    fn finish_joining(&mut self, cx: &mut Cx) {
        let mut gone = Vec::new();
        for (domain, values) in &self.stored.seen {
            // Themes that are only here stay, and others get them, see below.
            if domain == THEMES {
                continue;
            }
            for key in values.keys() {
                let scope = scope(class_of(domain, key), cx);
                if self.stored.registers.get(domain, key, &scope).is_none() {
                    gone.push(Register {
                        domain: domain.clone(),
                        key: key.clone(),
                        scope,
                        value: None,
                        // Whatever any other device has is newer.
                        stamp: Stamp::default(),
                    });
                }
            }
        }
        for register in gone {
            self.stored.registers.put(register);
        }
        let registers = &self.stored.registers;
        if let Some(themes) = self.stored.seen.get_mut(THEMES) {
            themes.retain(|id, _| registers.get(THEMES, id, "").is_some());
        }
        self.stored.mode = Mode::Joined;
        self.stored.from.clear();
        self.is_changed = true;
        self.all_dirty();
        let text = "Changes apply to all your devices from now on. The settings from before are kept for 30 days.";
        self.tell("Settings are synchronized", text, cx);
    }

    /// Whether someone has answered on another device that the settings stay apart. Only those that were there then are
    /// meant, as a new device has a question of its own.
    fn is_answered_there(&self, cx: &Cx) -> bool {
        cx.open(Feature::Settings).iter().any(|device| {
            let far = cx.far(device, Feature::Settings);
            let shared = far.and_then(|f| f.get("together:settings"));
            shared.is_some_and(|s| {
                s.text("kept")
                    .split(' ')
                    .any(|d| !d.is_empty() && d == cx.me)
            })
        })
    }

    /// Ask someone whose settings should count, unless it is clear.
    fn ask(&mut self, cx: &mut Cx) {
        if self.stored.mode == Mode::Alone && !self.stored.is_answered && self.is_answered_there(cx)
        {
            self.stored.is_answered = true;
            self.is_changed = true;
        }
        let is_open = self.stored.mode == Mode::Alone
            && !self.stored.is_answered
            && cx.choices.has(Feature::Settings);
        let others = cx.devices.iter();
        let others = others.filter(|(_, d)| d.is_own && !d.is_shared && d.is_online);
        let others: Vec<Device> = others.map(|(id, _)| id.clone()).take(3).collect();
        if !is_open || others.is_empty() {
            self.alone_since = None;
            if self.question.take().is_some() {
                cx.here.remove("notification", "join");
            }
            return;
        }
        let since = *self.alone_since.get_or_insert(cx.now);
        // A device with settings of its own is probably not the new one, so the other one asks first.
        let mut own = cx.objects.of("settings-domain").into_iter();
        let is_used = own.any(|(_, d)| d.text("name") == "appearance" && d.has("own"));
        let from = since + if is_used { POLITE } else { 0 };
        if from > cx.now {
            return cx.wake_at(from);
        }
        if self.question.as_ref() == Some(&others) {
            return;
        }
        let props = [
            val("app", "Devices"),
            val("icon", "sf:gearshape.2 fd:preferences-system"),
            val("summary", "Use the same settings on your devices?"),
            val(
                "body",
                "Themes, colors and other settings can be the same on all of them. A copy of the settings of this computer is kept for 30 days.",
            ),
            val("timeout", "0"),
        ];
        let buttons: Vec<(String, String)> = others
            .iter()
            .enumerate()
            .map(|(i, d)| {
                (
                    format!("join-{i}"),
                    format!("Use Settings from {}", cx.name(d)),
                )
            })
            .chain([(
                "join-keep".to_owned(),
                "Keep Settings of This Computer".to_owned(),
            )])
            .collect();
        cx.here.put_with("notification", "join", &props, |page| {
            for (id, label) in &buttons {
                page.put("action", id, &[val("label", label.as_str())]);
            }
        });
        self.question = Some(others);
    }

    /// `None` if it isn't about a notification of ours.
    pub fn event(&mut self, kind: &str, id: &str, cx: &mut Cx) -> Option<bool> {
        if self.message.as_ref().is_some_and(|(m, _)| m == id) {
            self.untell(cx);
            return Some(true);
        }
        let choice = id.strip_prefix("join")?;
        let devices = self.question.clone()?;
        match (kind, choice.strip_prefix('-')) {
            // Whoever dismisses it is asked again when the devices are others, or after a restart.
            ("close", None) => cx.here.remove("notification", "join"),
            ("activate", Some("keep")) => {
                let own = cx.devices.iter().filter(|(_, d)| d.is_own && !d.is_shared);
                self.stored.kept = own.map(|(id, _)| id.clone()).take(MOST_KEPT).collect();
                self.keep_own(cx);
            }
            ("activate", Some(number)) => {
                let device = devices.get(number.parse::<usize>().ok()?)?;
                return Some(self.use_from(device, cx));
            }
            _ => return Some(false),
        }
        Some(true)
    }

    fn tell(&mut self, title: &str, text: &str, cx: &mut Cx) {
        self.untell(cx);
        let id = format!("s{}", cx.number());
        let props = [
            val("app", "Devices"),
            val("icon", "sf:gearshape.2 fd:preferences-system"),
            val("summary", title),
            val("body", text),
        ];
        cx.here.put("notification", &id, &props);
        self.message = Some((id, cx.now + HOUR));
    }

    fn untell(&mut self, cx: &mut Cx) {
        if let Some((id, _)) = self.message.take() {
            cx.here.remove("notification", &id);
        }
    }

    // -- What is going on -------------------------------------------------------------

    /// The clock that differs from most others, in words
    fn problem(&self, cx: &Cx) -> Option<String> {
        let (device, difference) = self.clocks.iter().next()?;
        let own = cx.open(Feature::Settings).len();
        // If all others differ, it is ours. With only one other, nobody can say which.
        if self.clocks.len() > 1 && self.clocks.len() == own {
            return Some("The clock of this computer isn’t right".into());
        }
        let is_ahead = if *difference > 0 {
            "ahead of"
        } else {
            "behind"
        };
        let device = cx.name(device);
        Some(format!(
            "The clock of “{device}” is {is_ahead} that of this computer"
        ))
    }

    fn show(&mut self, cx: &mut Cx) {
        let is_on = cx.choices.has(Feature::Settings);
        let has_others = cx.devices.values().any(|d| d.is_own && !d.is_shared);
        let mut props = Vec::new();
        if has_others && is_on {
            let state = match self.stored.mode {
                Mode::Alone => "alone",
                Mode::Joining(_) => "joining",
                Mode::Joined => "joined",
            };
            props.push(val("state", state));
            props.push(val("protocol", PROTOCOL));
            props.push(val("epoch", self.stored.epoch.as_str()));
            props.push(val("changed", self.stored.registers.last().to_string()));
            if !self.stored.kept.is_empty() {
                let kept: Vec<&str> = self.stored.kept.iter().map(String::as_str).collect();
                props.push(val("kept", kept.join(" ")));
            }
            if state == "joining" {
                let from = cx.name(&self.stored.from);
                let status = match cx.is_open(&self.stored.from, Feature::Settings) {
                    true => format!("Getting settings of “{from}”"),
                    false => format!("Waiting for “{from}”"),
                };
                props.push(val("status", status));
            } else if !self.held.is_empty() {
                props.push(val(
                    "status",
                    "Large pictures are waiting for a network that isn’t metered",
                ));
            } else if self.download.is_some() {
                props.push(val("status", "Getting pictures of other devices"));
            }
            props.extend(self.problem(cx).map(|p| val("problem", p)));
        }
        if props != self.shown {
            match props.is_empty() {
                true => cx.here.remove("shared-settings", "settings"),
                false => cx.here.put("shared-settings", "settings", &props),
            }
            self.shown = props;
        }
    }

    fn go_on(&mut self, cx: &mut Cx) {
        cx.partners = self.partners();
        if !cx.choices.has(Feature::Settings) {
            return self.show(cx);
        }
        if self.is_reading() && !self.are_themes_known && self.looked.is_none() {
            self.looked = Some(cx.now);
            cx.work.push(Work::Themes);
        }
        self.read_files(cx);
        if self.stored.mode == Mode::Joining(Stage::Reading) && self.is_read() {
            self.finish_joining(cx);
            self.looked = Some(cx.now);
            cx.work.push(Work::Themes);
            self.read_files(cx);
        }
        cx.partners = self.partners();
        self.fetch(cx);
        self.install_themes(cx);
        self.download(cx);
        self.show(cx);
    }

    pub fn tick(&mut self, cx: &mut Cx) {
        let now = cx.now;
        // Our clock was ahead, and is right now.
        if cx.clock > 0 && self.stored.clock.is_ahead(cx.clock) {
            let (clock, me) = (cx.clock, cx.me.clone());
            self.stored.clock.set_back(clock);
            let ours = &mut self.stored.clock;
            self.stored
                .registers
                .set_back(clock, || ours.next(clock, &me));
            self.is_changed = true;
        }
        if self
            .message
            .as_ref()
            .is_some_and(|(_, until)| *until <= now)
        {
            self.untell(cx);
        }
        // If someone has started again in the middle of it
        if self.stored.mode == Mode::Joining(Stage::BackingUp) && self.looked.is_none() {
            self.looked = Some(now);
            cx.work.push(Work::BackUp);
        }
        if self.is_reading() && self.looked.is_some_and(|at| at + LOOK <= now) {
            self.looked = Some(now);
            cx.work.push(Work::Themes);
            let seen = &self.stored.seen;
            let is_done = |r: &Register| {
                let seen = seen.get(&r.domain);
                seen.is_none_or(|s| !s.contains_key(&r.key))
            };
            let before = self.stored.registers.iter().count();
            self.stored.registers.prune(cx.clock, is_done);
            self.is_changed |= before != self.stored.registers.iter().count();
            if self.stored.mode == Mode::Joined && self.wanted_files(cx).is_empty() {
                let kept = self.files.keys().filter(|n| self.is_ours(n)).cloned();
                let kept: BTreeSet<String> = kept.collect();
                self.files.retain(|name, _| kept.contains(name));
                cx.work.push(Work::Tidy(kept));
            }
        }
        self.ask(cx);
        self.go_on(cx);
    }

    /// Write it to the disk if it has changed.
    pub fn save(&mut self, cx: &mut Cx) {
        if std::mem::take(&mut self.is_changed)
            && let Ok(text) = serde_json::to_string(&self.stored)
        {
            cx.work.push(Work::Save("settings.json", text));
        }
    }

    #[cfg(test)]
    pub fn registers(&self) -> Vec<Register> {
        self.stored.registers.iter().cloned().collect()
    }

    #[cfg(test)]
    pub fn is_joined(&self) -> bool {
        self.stored.mode == Mode::Joined
    }
}

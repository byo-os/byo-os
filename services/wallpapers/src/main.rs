//! Gets pictures for the desktop from the web, and another one every hour, day or week. It is off until someone chooses a
//! source, and is the only one that asks others about that. See `WALLPAPERS.md`.

mod browse;
mod collection;
mod commons;
mod memory;
mod museums;
mod source;
mod web;

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{BuildHasher, Hasher};
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Duration;

use byo::screens::Screens;
use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::objects;
use byo_kit::out::{SharedOut, val};
use byo_kit::phobias::Avoided;
use byo_kit::props::{get, has};
use byo_kit::{tr, tr_now};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use browse::Browse;
use memory::{List, Lists, Memory, Slot, Wait};
use source::{Picture, Source, Trouble};
use web::{Answer, Checked, Curl, Question, Web};

/// Who gets the requests
const ALL: &str = "all";
const DOMAIN: &str = "wallpapers";
const OFF: &str = "off";

/// The keys that this reads, and what they are by default. `WALLPAPERS.md` says what they mean.
static SETTINGS: [(&str, &str); 5] = [
    ("source", OFF),
    ("topic", ""),
    ("change", "day"),
    ("dark", "false"),
    ("per-screen", "false"),
];
/// Someone who chooses a picture of their own wants to see that.
const OWN: &str = "own";

/// How often to look whether there is something to do
const EVERY: Duration = Duration::from_secs(60);
/// How many requests there are at most for one picture
const MOST: u32 = 10;
/// How many files in a row can be of no use
const FAILURES: u32 = 3;
/// How many pictures that are too bright are tried for a dark one
const BRIGHT: usize = 3;
/// What is darker than this on average is dark.
const DARK: u8 = 85;
/// How many bytes of small pictures are kept
const SMALL: u64 = 30_000_000;
/// How long a list is used, in seconds
const OLD: i64 = 14 * DAY;
const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// The end of the names of slots for dark mode
const NIGHT: &str = "~dark";

enum Input {
    Commands(Vec<Command>),
    Answer(Answer),
    /// A picture was copied, or not. With the number of the request
    Kept(u64, Result<PathBuf, String>),
    End,
}

#[derive(Debug, Clone, PartialEq)]
enum Step {
    /// A part of a list, from here on
    List(String),
    Details(String),
    Image(Picture),
}

/// What is being done to get another picture. There is only one at a time.
struct Job {
    /// Of the last question. All other answers are too late.
    number: u64,
    slot: String,
    step: Step,
    asked: u32,
    failures: u32,
    /// The list was used up, and has begun again.
    is_again: bool,
    /// Pictures that would do if there is no darker one
    bright: Vec<(Picture, Checked)>,
}

/// A picture that someone has chosen
struct Pick {
    /// Of the question, and of the request that waits for it
    number: u64,
    seq: u64,
    picture: Picture,
    source: &'static dyn Source,
    topic: &'static str,
}

struct Wallpapers<W: Web> {
    out: SharedOut,
    web: W,
    /// Any number that is less than this one
    chance: fn(usize) -> usize,
    zone: TimeZone,
    /// Where the state is, and where pictures are
    path: PathBuf,
    folder: PathBuf,
    /// For pictures that someone wants to have
    pictures: PathBuf,
    sender: Option<Sender<Input>>,
    settings: BTreeMap<&'static str, String>,
    /// Settings that `byo-settings` has told us about. After that, it is someone who changes them.
    heard: BTreeSet<&'static str>,
    screens: Screens,
    /// `None` until someone has said it
    is_light: Option<bool>,
    /// What someone can't bear to see, which the titles may tell
    avoided: Avoided,
    others: ObjectTree,
    memory: Memory,
    lists: Lists,
    job: Option<Job>,
    /// What someone is looking at to choose from, and has chosen there
    browse: Option<Browse>,
    pick: Option<Pick>,
    number: u64,
    /// The slots for which someone wants another picture now, and those who wait for it
    forced: BTreeSet<String>,
    waiting: Vec<(String, u64)>,
    told: BTreeMap<(&'static str, String), Vec<Prop>>,
}

fn local(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

/// How long to wait after so many failures, in seconds
fn after(trouble: Trouble, failures: u32) -> i64 {
    let grow = |first: i64, most: i64| (first << failures.min(10)).min(most);
    match trouble {
        Trouble::Busy(Some(wait)) => wait.max(grow(5, DAY)).min(7 * DAY),
        Trouble::Busy(None) => grow(10 * MINUTE, DAY),
        Trouble::Offline => grow(2 * MINUTE, 2 * HOUR),
        Trouble::Refused => DAY,
        Trouble::Broken => grow(HOUR, DAY),
        Trouble::Nothing => DAY,
    }
}

fn explain(trouble: Trouble, source: &dyn Source) -> String {
    let who = source.label();
    match trouble {
        Trouble::Offline => tr!("{who} can’t be reached", who),
        Trouble::Busy(_) => tr!("{who} is busy. Try again later.", who),
        Trouble::Refused => tr!("{who} rejected the request. Try again tomorrow.", who),
        Trouble::Broken => tr!("{who} sent an invalid response", who),
        Trouble::Nothing => tr!("{who} has no other images that fit this screen", who),
    }
}

impl<W: Web> Wallpapers<W> {
    fn new(out: SharedOut, web: W, path: PathBuf, folder: PathBuf, pictures: PathBuf) -> Self {
        Self {
            out,
            web,
            chance,
            zone: TimeZone::system(),
            memory: memory::read(&path),
            lists: memory::read(&folder.join("lists.json")),
            path,
            folder,
            pictures,
            sender: None,
            settings: BTreeMap::from(SETTINGS.map(|(key, value)| (key, value.to_owned()))),
            heard: BTreeSet::new(),
            screens: Screens::default(),
            is_light: None,
            avoided: Avoided::default(),
            others: ObjectTree::new(),
            job: None,
            browse: None,
            pick: None,
            number: 0,
            forced: BTreeSet::new(),
            waiting: Vec::new(),
            told: BTreeMap::new(),
        }
    }

    fn start(&self) {
        byo_kit::formats::observe(&self.out);
        self.out.batch(|em| {
            em.observe_many(&["screen", "appearance", "lock", "battery", "network"])?;
            for (key, value) in SETTINGS {
                let props = [
                    val("domain", DOMAIN),
                    val("key", key),
                    val("default", value),
                ];
                em.upsert("setting", &format!("set-{key}"), &props)?;
            }
            let own = [
                val("domain", "desktop"),
                val("key", "wallpaper"),
                val("default", ""),
            ];
            em.upsert("setting", OWN, &own)
        });
    }

    // -- What is wanted ---------------------------------------------------------

    fn setting(&self, key: &str) -> &str {
        self.settings.get(key).map_or("", String::as_str)
    }

    fn is_set(&self, key: &str) -> bool {
        self.setting(key) == "true"
    }

    /// `None` if it is off
    fn source(&self) -> Option<&'static dyn Source> {
        source::find(self.setting("source"))
    }

    fn topic(&self, source: &dyn Source) -> &'static str {
        source::topic(source, self.setting("topic"))
    }

    /// The slots that there should be pictures for now, and the screens that they are on. Without a screen, a
    /// picture is on all of them.
    fn places(&self) -> Vec<(String, Option<String>)> {
        let end = match (self.is_set("dark"), self.is_light) {
            (true, None) => return Vec::new(),
            (true, Some(false)) => NIGHT,
            _ => "",
        };
        let mut screens = self.screens.iter().filter(|s| s.of.is_none()).peekable();
        if screens.peek().is_none() {
            return Vec::new();
        }
        match self.is_set("per-screen") {
            false => vec![(end.to_owned(), None)],
            true => screens
                .map(|s| (format!("{}{end}", s.key()), Some(s.id.clone())))
                .collect(),
        }
    }

    /// How many pixels a picture needs for a slot
    fn size(&self, slot: &str) -> (u32, u32) {
        let key = slot.strip_suffix(NIGHT).unwrap_or(slot);
        let mut most = (0, 0);
        for screen in self.screens.iter().filter(|s| s.of.is_none()) {
            if !key.is_empty() && screen.key() != key {
                continue;
            }
            let (width, height) = match screen.pixels {
                (w, h) if w > 0.0 && h > 0.0 => (w, h),
                _ => (
                    screen.place.width * screen.scale,
                    screen.place.height * screen.scale,
                ),
            };
            most = (most.0.max(width as u32), most.1.max(height as u32));
        }
        most
    }

    fn is_due(&self, slot: &str, source: &dyn Source, now: Timestamp) -> bool {
        let Some(shown) = self.memory.slots.get(slot) else {
            return true;
        };
        let is_other = shown.source != source.name() || shown.topic != self.topic(source);
        if is_other || !shown.file.is_file() || self.memory.hidden.contains(&shown.picture.id) {
            return true;
        }
        let ago = now.as_second() - shown.since;
        match self.setting("change") {
            "hour" => ago >= HOUR,
            "week" => ago >= 7 * DAY,
            "manual" => false,
            // Once it is another day here
            _ => {
                let day = |time: Timestamp| time.to_zoned(self.zone.clone()).date();
                Timestamp::from_second(shown.since).is_ok_and(|since| day(since) < day(now))
            }
        }
    }

    /// Whether something may be downloaded that nobody waits for
    fn may_go_online(&self) -> bool {
        let is_locked = !self.others.objects_of_type("lock").is_empty();
        let batteries = self.others.objects_of_type("battery");
        let is_on_battery = batteries
            .iter()
            .any(|b| objects::text(b, "state") == "discharging");
        let networks = self.others.objects_of_type("network");
        let costs = networks
            .iter()
            .any(|n| objects::text(n, "state") == "connected" && objects::is(n, "metered"));
        !is_locked && !is_on_battery && !costs
    }

    /// Whether it is known what people have chosen. Before that, all would be for something else.
    fn is_ready(&self) -> bool {
        SETTINGS.iter().all(|(key, _)| self.heard.contains(key))
    }

    // -- Getting another picture ------------------------------------------------

    /// Get another picture if one is needed, and nothing speaks against it.
    fn update(&mut self, now: Timestamp) {
        if self.job.is_some() || !self.is_ready() {
            return;
        }
        let Some(source) = self.source() else {
            return;
        };
        let slots: Vec<_> = self.places().into_iter().map(|(slot, _)| slot).collect();
        if slots.is_empty() {
            return;
        }
        self.forced.retain(|slot| slots.contains(slot));
        let forced = slots.iter().find(|s| self.forced.contains(*s)).cloned();
        let is_forced = forced.is_some();
        if !is_forced {
            self.reply(None);
        }
        let slot = forced.or_else(|| {
            let mut due = slots.iter().filter(|s| self.is_due(s, source, now));
            due.next().filter(|_| self.may_go_online()).cloned()
        });
        let Some(slot) = slot else { return };
        let wait = self.memory.waits.get(source.name());
        // If it hasn't said so itself, someone knows better, such as that the network is back.
        let counts = |w: &&Wait| w.until > now.as_second() && (w.is_strict || !is_forced);
        if let Some(wait) = wait.filter(counts) {
            let text = wait.text.clone();
            if is_forced {
                self.forced.clear();
                self.reply(Some(&text));
            }
            return;
        }
        let job = Job {
            number: 0,
            slot,
            step: Step::List(String::new()),
            asked: 0,
            failures: 0,
            is_again: false,
            bright: Vec::new(),
        };
        self.go_on(job, source, now);
    }

    fn list_name(&self, source: &dyn Source, slot: &str) -> String {
        let (width, height) = self.size(slot);
        format!("{}/{}/{width}x{height}", source.name(), self.topic(source))
    }

    /// Ask for whatever comes next. This is the only place where anything is asked for.
    fn go_on(&mut self, mut job: Job, source: &'static dyn Source, now: Timestamp) {
        if job.asked >= MOST {
            return self.fail(job, Trouble::Nothing, source, now);
        }
        let Some(step) = self.next_step(&mut job, source, now) else {
            return self.fail(job, Trouble::Nothing, source, now);
        };
        self.number += 1;
        job.number = self.number;
        job.asked += 1;
        let (url, file) = match &step {
            Step::List(from) => {
                let size = self.size(&job.slot);
                (source.list(self.topic(source), from, size), None)
            }
            Step::Details(id) => (source.details(id), None),
            Step::Image(picture) => (picture.url.clone(), Some(self.folder.join(&picture.id))),
        };
        job.step = step;
        self.job = Some(job);
        self.web.ask(Question {
            number: self.number,
            url,
            family: source.family(),
            header: source.header(),
            is_small: false,
            file,
        });
    }

    fn next_step(&mut self, job: &mut Job, source: &dyn Source, now: Timestamp) -> Option<Step> {
        let today = now.to_zoned(self.zone.clone()).date();
        let first = source.first(self.topic(source), today);
        let name = self.list_name(source, &job.slot);
        let age = |list: &List| now.as_second() - list.checked;
        let list = self.lists.get(&name);
        let Some(list) = list.filter(|l| l.first == first && (0..OLD).contains(&age(l))) else {
            return Some(Step::List(first));
        };
        let size = self.size(&job.slot);
        let is_left = |id: &str| !self.memory.is_used(id);
        let left = list.entries.iter().filter(|e| {
            let picture = e.picture.as_ref();
            let fits = picture.is_none_or(|p| p.fits(size) && !self.avoided.is_about(&p.title));
            fits && is_left(&e.id)
        });
        let left: Vec<_> = left.collect();
        if !left.is_empty() {
            let entry = left[(self.chance)(left.len()).min(left.len() - 1)];
            return Some(match &entry.picture {
                Some(picture) => Step::Image(picture.clone()),
                None => Step::Details(entry.id.clone()),
            });
        }
        if let Some(next) = &list.next {
            return Some(Step::List(next.clone()));
        }
        // Everything was shown once.
        if std::mem::replace(&mut job.is_again, true) {
            return None;
        }
        self.memory.forget_seen(source.name());
        Some(Step::List(first))
    }

    fn answer(&mut self, answer: Answer, now: Timestamp) {
        if let Some(browse) = &mut self.browse
            && browse.answer(&answer, now)
        {
            self.go_on_browsing();
            return self.tell();
        }
        if let Some(pick) = self.pick.take_if(|p| p.number == answer.number) {
            self.picked(pick, answer, now);
            return self.tell();
        }
        let Some(source) = self.source() else { return };
        let Some(mut job) = self.job.take_if(|j| j.number == answer.number) else {
            return;
        };
        match self.learn(&mut job, answer, source, now) {
            Ok(None) => self.go_on(job, source, now),
            Ok(Some((picture, checked))) => self.finish(&job.slot, picture, checked, source, now),
            Err(trouble) => self.fail(job, trouble, source, now),
        }
        self.update(now);
        self.tell();
    }

    /// Returns the picture, if this was it.
    fn learn(
        &mut self,
        job: &mut Job,
        answer: Answer,
        source: &dyn Source,
        now: Timestamp,
    ) -> Result<Option<(Picture, Checked)>, Trouble> {
        let reply = answer.reply.ok_or(Trouble::Offline)?;
        let busy = |trouble| match trouble {
            Trouble::Busy(_) => Trouble::Busy(reply.wait(now)),
            other => other,
        };
        let trouble = match reply.status {
            200 => None,
            429 | 503 => return Err(busy(Trouble::Busy(None))),
            401 | 403 => Some(Trouble::Refused),
            _ => Some(Trouble::Broken),
        };
        let name = self.list_name(source, &job.slot);
        match job.step.clone() {
            Step::List(from) => {
                if let Some(trouble) = trouble {
                    return Err(trouble);
                }
                let topic = self.topic(source);
                let part = source.read_list(topic, &from, &reply.body).map_err(busy)?;
                let today = now.to_zoned(self.zone.clone()).date();
                let list = List {
                    first: source.first(topic, today),
                    checked: now.as_second(),
                    entries: part.entries,
                    next: part.next,
                };
                // Those that nobody uses any more
                self.lists.retain(|_, l| now.as_second() - l.checked < OLD);
                self.lists.insert(name, list);
                self.save_lists();
            }
            Step::Details(id) => {
                let picture = match trouble {
                    Some(Trouble::Refused) => return Err(Trouble::Refused),
                    Some(_) => None,
                    None => source.read_details(&reply.body)?,
                };
                match picture {
                    Some(picture) => {
                        let list = self.lists.get_mut(&name);
                        let entry = list.and_then(|l| l.entries.iter_mut().find(|e| e.id == id));
                        if let Some(entry) = entry {
                            entry.picture = Some(picture);
                        }
                        self.save_lists();
                    }
                    None => self.memory.see(&id),
                }
            }
            Step::Image(picture) => {
                self.memory.see(&picture.id);
                let Some(checked) = answer.checked.filter(|_| trouble.is_none()) else {
                    job.failures += 1;
                    return match job.failures >= FAILURES {
                        true => Err(trouble.unwrap_or(Trouble::Broken)),
                        false => Ok(None),
                    };
                };
                // Some sources don't say how large it is.
                let real = Picture {
                    width: checked.width,
                    height: checked.height,
                    is_art: true,
                    ..Picture::default()
                };
                if !real.fits((0, 0)) {
                    let _ = std::fs::remove_file(&checked.file);
                    return Ok(None);
                }
                let is_too_bright = job.slot.ends_with(NIGHT) && checked.light >= DARK;
                if !is_too_bright {
                    return Ok(Some((picture, checked)));
                }
                job.bright.push((picture, checked));
                if job.bright.len() >= BRIGHT {
                    return Ok(darkest(job));
                }
            }
        }
        Ok(None)
    }

    fn finish(
        &mut self,
        slot: &str,
        picture: Picture,
        checked: Checked,
        source: &dyn Source,
        now: Timestamp,
    ) {
        let new = Slot {
            picture,
            file: checked.file,
            since: now.as_second(),
            source: source.name().to_owned(),
            topic: self.topic(source).to_owned(),
        };
        self.memory.slots.insert(slot.to_owned(), new);
        self.memory.waits.remove(source.name());
        self.forced.remove(slot);
        memory::write(&self.path, &self.memory);
        let used = self.memory.slots.values().map(|s| s.file.clone());
        memory::tidy_usual(&self.folder, &used.collect::<Vec<_>>());
    }

    fn fail(&mut self, mut job: Job, trouble: Trouble, source: &dyn Source, now: Timestamp) {
        if let Some((picture, checked)) = darkest(&mut job) {
            return self.finish(&job.slot, picture, checked, source, now);
        }
        let text = explain(trouble, source);
        tracing::warn!("no other wallpaper: {text}");
        let wait = self.memory.waits.entry(source.name().to_owned());
        let wait = wait.or_default();
        *wait = Wait {
            until: now.as_second() + after(trouble, wait.failures),
            failures: wait.failures.saturating_add(1),
            text: text.clone(),
            is_strict: matches!(trouble, Trouble::Busy(_) | Trouble::Refused),
        };
        memory::write(&self.path, &self.memory);
        self.forced.clear();
        self.reply(Some(&text));
    }

    fn save_lists(&self) {
        memory::write(&self.folder.join("lists.json"), &self.lists);
    }

    /// Answer those who have waited for another picture.
    fn reply(&mut self, error: Option<&str>) {
        let waiting = std::mem::take(&mut self.waiting);
        if waiting.is_empty() {
            return;
        }
        let props: Vec<_> = error.map(|e| val("error", e)).into_iter().collect();
        self.out.batch(|em| {
            let mut all = waiting.iter();
            all.try_for_each(|(kind, seq)| em.response(kind, *seq, &props))
        });
    }

    // -- What others get to know ------------------------------------------------

    /// What is on a screen while there is nothing for it yet: what is there for the other mode, or for all
    fn shown(&self, slot: &str) -> Option<&Slot> {
        let slots = &self.memory.slots;
        let key = slot.strip_suffix(NIGHT).unwrap_or(slot);
        let all = [slot.to_owned(), key.to_owned(), format!("{key}{NIGHT}")];
        let all = all.iter().map(String::as_str).chain(["", NIGHT]);
        let mut found = all.filter_map(|s| slots.get(s));
        found.find(|s| s.file.is_file())
    }

    fn tell(&mut self) {
        if !self.is_ready() {
            return;
        }
        let mut new: BTreeMap<_, Vec<Prop>> = BTreeMap::new();
        let source = self.source();
        let mut has_all = true;
        if source.is_some() {
            for (slot, screen) in self.places() {
                let Some(shown) = self.shown(&slot) else {
                    has_all = false;
                    continue;
                };
                let key = slot.strip_suffix(NIGHT).unwrap_or(&slot);
                let id = match key {
                    "" => "now".to_owned(),
                    key => format!("now-{key}"),
                };
                new.insert(("wallpaper", id), show(shown, screen));
            }
        }
        let mut browsed = Vec::new();
        if let Some(browse) = &self.browse {
            browsed = browse.props(|trouble| explain(trouble, browse.source));
            for (i, choice) in browse.choices.iter().enumerate() {
                new.insert(
                    ("wallpaper-choice", choice.picture.id.clone()),
                    offer(choice, browse, i),
                );
            }
        }
        let trouble = source.and_then(|s| self.memory.waits.get(s.name()));
        let state = match (source, &self.job, trouble) {
            (None, ..) => OFF,
            (_, Some(_), _) => "loading",
            (.., Some(_)) => "trouble",
            _ if has_all => "ok",
            _ => "waiting",
        };
        let all = source::ALL.map(|s| (s.name(), s.label()));
        let mut props = vec![val("state", state), val("sources", options(&all))];
        if let Some(source) = source {
            props.push(val("source", source.name()));
            props.push(val("label", source.label()));
            props.push(val("host", source.host()));
            props.push(val("topics", topics(source)));
            props.push(val("topic", self.topic(source)));
            props.extend(
                trouble
                    .filter(|_| state == "trouble")
                    .map(|t| val("trouble", &*t.text)),
            );
        }
        props.extend(browsed);
        new.insert(("wallpapers", ALL.to_owned()), props);
        if new == self.told {
            return;
        }
        self.out.batch(|em| {
            for (key, props) in &new {
                if self.told.get(key) != Some(props) {
                    em.upsert(key.0, &key.1, props)?;
                }
            }
            for key in self.told.keys().filter(|key| !new.contains_key(*key)) {
                em.destroy(key.0, &key.1)?;
            }
            Ok(())
        });
        self.told = new;
    }

    // -- Requests ---------------------------------------------------------------

    /// The slots that a request is about: those of one screen, or all that there are now
    fn meant(&self, props: &[Prop]) -> Vec<String> {
        let screen = get(props, "screen").filter(|s| !s.is_empty());
        let places = self.places().into_iter();
        let places = places.filter(|(_, on)| match (screen, on) {
            (Some(screen), Some(on)) => screen == on,
            _ => true,
        });
        places.map(|(slot, _)| slot).collect()
    }

    /// `None` if the answer comes later
    fn request(
        &mut self,
        kind: &str,
        seq: u64,
        props: &[Prop],
        now: Timestamp,
    ) -> Option<Result<(), String>> {
        if self.source().is_none() && matches!(kind, "next" | "hide" | "keep") {
            return Some(Err(tr!("No online source is selected").into()));
        }
        let picture = get(props, "picture").unwrap_or_default();
        let has = |slot: &&Slot| slot.picture.id == picture;
        match kind {
            "next" => {
                let slots = self.meant(props);
                self.want(slots, "next", seq, now)
            }
            "hide" => {
                if !self.memory.slots.values().any(|s| has(&s)) {
                    return Some(Err(tr!("The image isn’t the wallpaper anymore").into()));
                }
                self.memory.hide(picture);
                memory::write(&self.path, &self.memory);
                let places = self.places().into_iter().map(|(slot, _)| slot);
                let slots = places.filter(|s| self.shown(s).is_some_and(|s| has(&s)));
                let slots = slots.collect();
                self.want(slots, "hide", seq, now)
            }
            "keep" => {
                let slot = self.memory.slots.values().find(has).cloned();
                let (Some(slot), Some(sender)) = (slot, self.sender.clone()) else {
                    return Some(Err(tr!("The image isn’t the wallpaper anymore").into()));
                };
                let folder = self.pictures.clone();
                std::thread::spawn(move || {
                    let kept = memory::keep(&slot, &folder);
                    let kept =
                        kept.map_err(|e| tr!("The image couldn’t be saved: {error}", error = e));
                    drop(sender.send(Input::Kept(seq, kept)));
                });
                None
            }
            "browse" => Some(self.look_at(props, now)),
            "choose" => self.choose(picture, seq).err().map(Err),
            _ => Some(Err("unhandled".into())),
        }
    }

    // -- Choosing one -----------------------------------------------------------

    /// Someone wants to see what a source has, or more of that. Without one, they have seen enough.
    fn look_at(&mut self, props: &[Prop], now: Timestamp) -> Result<(), String> {
        let small = self.folder.join("small");
        let Some(name) = get(props, "source") else {
            if has(props, "more") {
                if let Some(browse) = &mut self.browse {
                    browse.more();
                }
                self.go_on_browsing();
            } else {
                self.browse = None;
                memory::tidy(&small, &[], if self.source().is_some() { SMALL } else { 0 });
            }
            self.tell();
            return Ok(());
        };
        let source = source::find(name).ok_or(tr!("The source isn’t known"))?;
        let topic = source::topic(source, get(props, "topic").unwrap_or_default());
        memory::tidy(&small, &[], SMALL);
        let today = now.to_zoned(self.zone.clone()).date();
        // The largest screen counts, as the picture could be on any.
        let size = match self.size("") {
            (0, _) | (_, 0) => (1920, 1080),
            size => size,
        };
        let mut browse = Browse::new(source, topic, size, small, today);
        browse.avoided = self.avoided.clone();
        self.browse = Some(browse);
        self.go_on_browsing();
        self.tell();
        Ok(())
    }

    fn go_on_browsing(&mut self) {
        let Some(browse) = &mut self.browse else {
            return;
        };
        self.number += 1;
        if let Some(question) = browse.ask(self.number) {
            self.web.ask(question);
        }
    }

    /// Get the picture that someone has chosen, and keep it until they want another.
    fn choose(&mut self, id: &str, seq: u64) -> Result<(), String> {
        let browse = self
            .browse
            .as_ref()
            .ok_or(tr!("The image isn’t there anymore"))?;
        let choice = browse.choices.iter().find(|c| c.picture.id == id);
        let choice = choice.ok_or(tr!("The image isn’t there anymore"))?;
        self.number += 1;
        let pick = Pick {
            number: self.number,
            seq,
            picture: choice.picture.clone(),
            source: browse.source,
            topic: browse.topic,
        };
        self.web.ask(Question {
            number: pick.number,
            url: pick.picture.url.clone(),
            family: pick.source.family(),
            header: pick.source.header(),
            is_small: false,
            file: Some(self.folder.join(&pick.picture.id)),
        });
        // Only the last one counts.
        if let Some(old) = self.pick.replace(pick) {
            self.picked_error(old.seq, tr!("Another image was chosen"));
        }
        Ok(())
    }

    fn picked_error(&self, seq: u64, error: &str) {
        self.out
            .batch(|em| em.response("choose", seq, &[val("error", error)]));
    }

    fn picked(&mut self, pick: Pick, answer: Answer, now: Timestamp) {
        let Some(checked) = answer.checked else {
            let trouble = match answer.reply.map(|r| r.status) {
                None => Trouble::Offline,
                Some(429 | 503) => Trouble::Busy(None),
                Some(401 | 403) => Trouble::Refused,
                Some(_) => Trouble::Broken,
            };
            return self.picked_error(pick.seq, &explain(trouble, pick.source));
        };
        // What was going on was for something else.
        self.job = None;
        self.forced.clear();
        self.reply(None);
        let new = [
            ("source", pick.source.name()),
            ("topic", pick.topic),
            ("change", "manual"),
            ("dark", "false"),
            ("per-screen", "false"),
        ];
        for (key, value) in new {
            self.heard.insert(key);
            let old = self.settings.insert(key, value.to_owned());
            if old.as_deref() == Some(value) {
                continue;
            }
            let kind = if value == "false" { "bool" } else { "string" };
            let props = [val("value", value), val("type", kind)];
            let id = format!("set-{key}");
            self.out.batch(|em| em.message("set", &id, &props));
        }
        self.memory.hidden.retain(|h| *h != pick.picture.id);
        self.memory.see(&pick.picture.id);
        self.finish("", pick.picture, checked, pick.source, now);
        self.out
            .batch(|em| em.response("choose", pick.seq, &[] as &[Prop]));
    }

    /// Someone wants other pictures now.
    fn want(
        &mut self,
        slots: Vec<String>,
        kind: &str,
        seq: u64,
        now: Timestamp,
    ) -> Option<Result<(), String>> {
        if slots.is_empty() {
            return Some(Ok(()));
        }
        self.forced.extend(slots);
        self.waiting.push((kind.to_owned(), seq));
        self.update(now);
        self.tell();
        None
    }

    fn kept(&self, seq: u64, kept: Result<PathBuf, String>) {
        let prop = match kept {
            Ok(path) => val("path", path.to_string_lossy()),
            Err(e) => val("error", e),
        };
        self.out.batch(|em| em.response("keep", seq, &[prop]));
    }

    fn command(&mut self, command: Command, now: Timestamp) {
        if self.screens.apply(&command) {
            self.update(now);
            return self.tell();
        }
        if let Some(avoided) = byo_kit::phobias::of(&command) {
            self.avoided = avoided;
        }
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
                ..
            } => {
                let is_ours = targets.iter().any(|t| local(t) == ALL);
                let answer = match is_ours {
                    true => self.request(kind.as_str(), seq, &props, now),
                    false => Some(Err("unhandled".into())),
                };
                if let Some(answer) = answer {
                    let props: Vec<_> = answer.err().map(|e| val("error", e)).into_iter().collect();
                    self.out.batch(|em| em.response(kind.as_str(), seq, &props));
                }
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let handled = [val("handled", "true")];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
                if kind.as_str() == "change" {
                    self.setting_changed(local(&id), &props, now);
                }
            }
            Command::Upsert { ref kind, .. }
            | Command::Patch { ref kind, .. }
            | Command::Destroy { ref kind, .. } => {
                if kind == "appearance"
                    && let Command::Upsert { props, .. } | Command::Patch { props, .. } = &command
                {
                    if let Some(scheme) = get(props, "color-scheme") {
                        self.is_light = Some(scheme == "light");
                        self.update(now);
                        self.tell();
                    }
                    return;
                }
                self.others.apply(&[command], str::to_owned, |_, _| ());
            }
            _ => {}
        }
    }

    fn setting_changed(&mut self, id: &str, props: &[Prop], now: Timestamp) {
        let value = get(props, "value").unwrap_or_default();
        if id == OWN {
            // Only what someone chooses while this runs
            let was_there = !self.heard.insert(OWN);
            let old = self.settings.insert(OWN, value.to_owned());
            let is_new = was_there && old.as_deref() != Some(value);
            if is_new && !value.is_empty() && self.source().is_some() {
                self.settings.insert("source", OFF.to_owned());
                let off = [val("value", OFF), val("type", "string")];
                self.out.batch(|em| em.message("set", "set-source", &off));
                self.source_changed(false, now);
            }
            return;
        }
        let key = id.strip_prefix("set-");
        let Some((key, _)) = SETTINGS.iter().find(|s| Some(s.0) == key) else {
            return;
        };
        let is_someone = !self.heard.insert(*key);
        let old = self.settings.insert(*key, value.to_owned());
        if old.as_deref() != Some(value) && matches!(*key, "source" | "topic") {
            return self.source_changed(is_someone, now);
        }
        self.update(now);
        self.tell();
    }

    /// There is another source or topic. If someone has just chosen it, they want to see something of it now.
    fn source_changed(&mut self, is_someone: bool, now: Timestamp) {
        // Its answer would be too late.
        self.job = None;
        if self.source().is_none() {
            self.forced.clear();
            self.reply(Some(tr!("No online source is selected")));
            self.memory.slots.clear();
            self.lists.clear();
            memory::write(&self.path, &self.memory);
            let _ = std::fs::remove_file(self.folder.join("lists.json"));
            memory::tidy(&self.folder, &[], 0);
        } else if is_someone {
            let slots = self.places().into_iter().map(|(slot, _)| slot);
            self.forced = slots.collect();
        }
        self.update(now);
        self.tell();
    }

    /// Time has passed.
    fn tick(&mut self, now: Timestamp) {
        self.update(now);
        self.tell();
    }
}

/// What one can choose from, in the language of whoever reads it
fn topics(source: &dyn source::Source) -> String {
    let all = source.topics().iter();
    options(
        &all.map(|(name, label)| (*name, tr_now!(label)))
            .collect::<Vec<_>>(),
    )
}

/// What there is to choose from, as a `select` wants it
fn options(all: &[(&str, &str)]) -> String {
    let all: Vec<_> = all
        .iter()
        .map(|(name, label)| format!("{name}={label}"))
        .collect();
    all.join("\n")
}

/// The darkest one of those that aren't dark, if there are any
fn darkest(job: &mut Job) -> Option<(Picture, Checked)> {
    let all = std::mem::take(&mut job.bright);
    all.into_iter().min_by_key(|(_, checked)| checked.light)
}

/// The `wallpaper-choice` object
fn offer(choice: &browse::Choice, browse: &Browse, i: usize) -> Vec<Prop> {
    let p = &choice.picture;
    let all = [
        ("source", browse.source.name()),
        ("title", &*p.title),
        ("by", &*p.by),
        ("date", &*p.date),
        ("license", &*p.license),
        ("license-url", &*p.license_url),
        ("url", &*p.page),
    ];
    let mut props = vec![
        val("n", i.to_string()),
        val("path", choice.file.to_string_lossy()),
    ];
    let all = all.into_iter().filter(|(_, value)| !value.is_empty());
    props.extend(all.map(|(name, value)| val(name, value)));
    props
}

/// The `wallpaper` object
fn show(slot: &Slot, screen: Option<String>) -> Vec<Prop> {
    let p = &slot.picture;
    let mut props = vec![
        val("path", slot.file.to_string_lossy()),
        val("fit", if p.is_art { "frame" } else { "cover" }),
        val("picture", &*p.id),
    ];
    props.extend(screen.map(|s| val("screen", s)));
    let label = source::find(&slot.source).map_or("", |s| s.label());
    let more = [
        ("title", p.shown_title()),
        ("by", p.shown_by()),
        ("date", &*p.date),
        ("license", p.shown_license()),
        ("license-url", &*p.license_url),
        ("url", &*p.page),
        ("source", label),
    ];
    let more = more.iter().filter(|(_, value)| !value.is_empty());
    props.extend(more.map(|(name, value)| val(name, *value)));
    props
}

/// Any number that is less than `count`
fn chance(count: usize) -> usize {
    let state = std::collections::hash_map::RandomState::new();
    (state.build_hasher().finish() % count.max(1) as u64) as usize
}

/// Where pictures go that someone wants to have
fn pictures() -> PathBuf {
    let mut all = byo_kit::folders::special().into_iter();
    let found = all.find(|(_, role)| *role == "pictures");
    let folder = found.map_or_else(
        || byo_kit::folders::home().join("Pictures"),
        |(path, _)| path,
    );
    folder.join("Wallpapers")
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let answers = sender.clone();
    let web = Curl::new(move |answer| drop(answers.send(Input::Answer(answer))));
    let out = SharedOut::new(io::stdout());
    let folder = memory::cache_folder();
    let mut wallpapers = Wallpapers::new(out, web, memory::path(), folder, pictures());
    wallpapers.sender = Some(sender.clone());
    wallpapers.start();
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    loop {
        wallpapers.tick(Timestamp::now());
        match inputs.recv_timeout(EVERY) {
            Ok(Input::Commands(commands)) => {
                let now = Timestamp::now();
                if byo_kit::formats::is_new(&commands) {
                    wallpapers.tell();
                }
                commands
                    .into_iter()
                    .for_each(|c| wallpapers.command(c, now));
            }
            Ok(Input::Answer(answer)) => wallpapers.answer(answer, Timestamp::now()),
            Ok(Input::Kept(seq, kept)) => wallpapers.kept(seq, kept),
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

#[cfg(test)]
mod tests;

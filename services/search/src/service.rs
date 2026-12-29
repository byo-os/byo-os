//! What others can ask, and who is asked for it: the index, apps with something live, and other devices of the same person.
//! All of it happens in one thread. What takes long is in others, and comes back as an [`Input`].

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use byo::tree::{ObjectTree, PropValue};
use byo::{Command, Prop};
use byo_kit::formats::Formats;
use byo_kit::objects::{Object, is, text};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::props::{get, has, number};
use byo_peers::{Error, LINK, Server, pass_props, serve_props};
use rusqlite::InterruptHandle;

use crate::answering::{Answering, Question, as_hit, lock};
use crate::find::{FileHit, uri_of};
use crate::indexer::{Choice, Order, Status};
use crate::pace::World;
use crate::query::{Query, suggest};
use crate::rank::{Facts, of_name};
use crate::results::{Hit, Item, lines};
use crate::rules::Excluded;
use crate::sources::{Answer, Sources};
use crate::words::{folded, is_long_enough};
use crate::{peers, usage};

/// The most that one can ask for
const MOST: usize = 500;
/// After so many milliseconds, nobody is there.
const IDLE: u64 = 120_000;
const SEAT: &str = "compositor:seat";

/// Apps with something live have so long until the first answer, and so long until nobody waits for them any more.
const SOON: Duration = Duration::from_millis(150);
const LATE: Duration = Duration::from_millis(1000);
/// How many each of them can give
const FEW: usize = 5;
/// Other devices are only asked once someone has stopped typing.
const TYPED: Duration = Duration::from_millis(300);
/// After that, a question is over, whoever hasn't answered.
const OVER: Duration = Duration::from_millis(2500);
/// Nobody asks for more of an answer after so long.
const FORGOTTEN: Duration = Duration::from_secs(30);
/// One that has refused isn't bothered again soon, as it may ask its person each time.
const REFUSED: Duration = Duration::from_secs(600);

/// The memory for names is given back so long after the last question, or a bit later.
const TIDY: Duration = Duration::from_secs(620);

const SETTINGS: [(&str, &str, &str); 5] = [
    ("content", "content", "true"),
    ("excluded", "excluded", ""),
    ("pause", "pause", "false"),
    ("sources-off", "sources-off", ""),
    ("devices", "devices", "false"),
];

pub enum Input {
    Commands(Vec<Command>),
    Status(Status),
    /// What there is on this computer for a question
    Local(u64, Vec<Hit>),
    /// What a device has said, by its ID
    Device(u64, String, Result<Vec<Hit>, Error>),
    /// What a source had was written down, or not. The last one says whether there is more.
    Stored(String, bool, bool),
    /// Nobody can reach us from other devices any more.
    Unserved,
    End,
}

/// What can't be done in tests
pub struct Outside {
    /// Ask a device, with the props of `.pass`, its ID and its name.
    pub ask:
        Arc<dyn Fn(&[Prop], &peers::Question, &str, &str) -> Result<Vec<Hit>, Error> + Send + Sync>,
    pub orders: Sender<Order>,
    pub home: PathBuf,
}

/// A question about everything
struct Round {
    asker: String,
    query: Query,
    seq: u64,
    /// Someone waits for what comes later.
    more: Option<u64>,
    since: Instant,
    limit: usize,
    is_answered: bool,
    local: Option<Vec<Hit>>,
    later: Vec<Hit>,
    /// Requests to sources, and whose they are
    live: BTreeMap<u64, String>,
    /// Requests for a pass to a device
    passes: BTreeSet<u64>,
    /// Devices that haven't answered
    devices: BTreeSet<String>,
    wants_devices: bool,
    text: String,
}

impl Round {
    fn is_open(&self) -> bool {
        self.local.is_none()
            || self.wants_devices
            || !(self.live.is_empty() && self.passes.is_empty() && self.devices.is_empty())
    }
}

/// The last question of someone about files, and what stops it
type Running = Arc<Mutex<HashMap<String, (u64, Option<InterruptHandle>)>>>;

pub struct Service {
    out: SharedOut,
    sender: Sender<Input>,
    outside: Outside,
    answering: Arc<Answering>,
    running: Running,
    tree: ObjectTree,
    sources: Sources,
    rounds: BTreeMap<u64, Round>,
    /// For everything that needs a new number
    next: u64,
    settings: BTreeMap<&'static str, String>,
    asks_devices: bool,
    is_paused: bool,
    has_begun: bool,
    world: World,
    idle: Option<u64>,
    ask_idle: Option<Instant>,
    serve: Option<u64>,
    is_served: bool,
    ask_serve: Option<Instant>,
    /// Requests for a pass, and to which device, also for questions that are over
    asked: BTreeMap<u64, String>,
    /// Devices that have been asked and haven't answered yet
    busy: BTreeSet<String>,
    refused: HashMap<String, Instant>,
    status: Option<Status>,
    said: Vec<Prop>,
    tidy: Option<Instant>,
    tidied: i64,
}

/// `files` for `search:files`
fn local(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

fn props_of(object: &Object) -> Vec<Prop> {
    let props = object.props.iter().map(|(key, value)| match value {
        PropValue::Str(value) => val(key, value.as_str()),
        PropValue::Flag => flag(key),
    });
    props.collect()
}

fn limit_of(props: &[Prop]) -> usize {
    (number(props, "limit").unwrap_or(20.0) as usize).clamp(1, MOST)
}

/// One path per line, and what is in each on the same line of the other
fn as_paths(found: &[FileHit]) -> Vec<Prop> {
    let plain = |hit: &FileHit| hit.path.to_str().is_some_and(|p| !p.contains('\n'));
    let paths = found
        .iter()
        .map(|h| h.path.to_string_lossy().replace('\n', " "));
    let snippets: Vec<String> = found.iter().map(|h| h.snippet.replace('\n', " ")).collect();
    let mut props = vec![val("paths", paths.collect::<Vec<_>>().join("\n"))];
    if snippets.iter().any(|s| !s.is_empty()) {
        props.push(val("snippets", snippets.join("\n")));
    }
    if !found.iter().all(plain) {
        let uris: Vec<String> = found.iter().map(|h| uri_of(&h.path)).collect();
        props.push(val("uris", uris.join("\n")));
    }
    props
}

/// What a source has said, as results. It fits by itself, so this is only for the order.
fn of_source(items: Vec<Item>, id: &str, label: &str, app: &str, query: &Query) -> Vec<Hit> {
    let hits = items
        .into_iter()
        .filter(|i| !i.is_gone && query.filter.has_kind(i.kind))
        .map(|item| {
            let facts = Facts {
                name: of_name(&folded(&item.title), query).0,
                age: 365.0,
                bonus: item.kind.bonus(),
                ..Facts::default()
            };
            Hit {
                kind: item.kind.name().into(),
                title: item.title,
                detail: item.people.replace('\n', ", "),
                snippet: item
                    .text
                    .chars()
                    .take(300)
                    .collect::<String>()
                    .replace('\n', " "),
                uri: item.uri,
                app: app.into(),
                source: id.into(),
                label: label.into(),
                date: item.date,
                score: facts.score(),
                ..Hit::default()
            }
        });
    hits.collect()
}

fn sort(hits: &mut [Hit]) {
    hits.sort_by(|a, b| b.score.total_cmp(&a.score));
}

impl Service {
    pub fn new(
        out: SharedOut,
        sender: Sender<Input>,
        answering: Arc<Answering>,
        outside: Outside,
    ) -> Self {
        out.batch(|em| {
            em.observe_many(&[
                "search-source",
                "linked-device",
                "battery",
                "power-profile",
                "region",
            ])?;
            em.upsert("search", "files", &[])?;
            em.upsert("search-all", "everything", &[])?;
            em.upsert("search-index", "index", &[val("state", "starting")])?;
            for (id, key, default) in SETTINGS {
                let props = [
                    val("domain", "search"),
                    val("key", key),
                    val("default", default),
                ];
                em.upsert("setting", id, &props)?;
            }
            Ok(())
        });
        Self {
            out,
            sender,
            outside,
            answering,
            running: Arc::default(),
            tree: ObjectTree::new(),
            sources: Sources::default(),
            rounds: BTreeMap::new(),
            next: 0,
            settings: BTreeMap::new(),
            asks_devices: false,
            is_paused: false,
            has_begun: false,
            world: World::default(),
            idle: None,
            ask_idle: Some(Instant::now()),
            serve: None,
            is_served: false,
            ask_serve: None,
            asked: BTreeMap::new(),
            busy: BTreeSet::new(),
            refused: HashMap::new(),
            status: None,
            said: Vec::new(),
            tidy: Some(Instant::now()),
            tidied: 0,
        }
    }

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn respond(&self, kind: &str, seq: u64, props: &[Prop]) {
        self.out.batch(|em| em.response(kind, seq, props));
    }

    fn order(&self, order: Order) {
        // It is gone only if everything ends.
        let _ = self.outside.orders.send(order);
    }

    pub fn hear(&mut self, input: Input, now: Instant) {
        match input {
            Input::Commands(commands) => {
                for command in commands {
                    self.command(command, now);
                }
            }
            Input::Status(status) => {
                if !status.is_scanning && status.counts.waiting == 0 {
                    self.answering.settle();
                }
                self.status = Some(status);
                self.show();
            }
            Input::Local(round, hits) => {
                if let Some(round) = self.rounds.get_mut(&round) {
                    round.local = Some(hits);
                }
            }
            Input::Device(round, device, result) => {
                self.device_answered(round, &device, result, now)
            }
            Input::Stored(source, _, _) if self.is_off(&source) => {
                self.forget_sources(vec![source])
            }
            Input::Stored(source, is_ok, has_more) => {
                let known = lock(&self.answering.private).known(&source);
                self.sources.stored(&source, is_ok, has_more, &known, now);
            }
            Input::Unserved => {
                self.is_served = false;
                self.ask_serve = Some(now + Duration::from_secs(5));
            }
            Input::End => {}
        }
        self.tick(now);
    }

    fn command(&mut self, command: Command, now: Instant) {
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(|t| local(t)).unwrap_or_default();
                match (kind.as_str(), target) {
                    ("search", "everything") => self.everything(seq, &props, now),
                    ("search", _) => self.files(seq, &props, now),
                    ("more", "everything") => self.more(seq, &props),
                    ("failed", "index") => self.failed(seq),
                    (kind, _) => self.respond(kind, seq, &[val("error", "unhandled")]),
                }
            }
            Command::Message { kind, props, .. } => self.message(kind.as_str(), &props),
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                self.out.batch(|em| em.ack(kind.as_str(), seq, &[]));
                if kind.as_str() == "change" {
                    let value = get(&props, "value").unwrap_or_default().to_owned();
                    self.changed(local(&id), value, now);
                }
            }
            Command::Response {
                kind, seq, props, ..
            } => self.answered(kind.as_str(), seq, &props, now),
            other @ (Command::Upsert { .. } | Command::Patch { .. } | Command::Destroy { .. }) => {
                self.object(other, now);
            }
            _ => {}
        }
    }

    // -- What is around us -------------------------------------------------------------

    fn object(&mut self, command: Command, now: Instant) {
        let (kind, id) = match &command {
            Command::Upsert { kind, id, .. }
            | Command::Patch { kind, id, .. }
            | Command::Destroy { kind, id } => (kind.to_string(), id.to_string()),
            _ => return,
        };
        self.tree.apply(&[command], str::to_owned, |_, _| ());
        match kind.as_str() {
            "search-source" => self.source(&id, now),
            "region" => {
                let formats = self.tree.get(&id).map(|r| Formats::read(&props_of(r)));
                if let Some(formats) = formats {
                    lock(&self.answering.rules).first_day = formats.first_day;
                }
            }
            "battery" | "power-profile" => self.power(),
            "linked-device"
                if !self.is_served && self.serve.is_none() && self.ask_serve.is_none() =>
            {
                self.ask_serve = Some(now);
            }
            _ => {}
        }
    }

    fn power(&mut self) {
        let first = |kind: &str| self.tree.objects_of_type(kind).into_iter().next();
        let mut world = self.world;
        if let Some(battery) = first("battery") {
            world.is_on_battery = text(battery, "state") == "discharging";
            world.level = text(battery, "level").parse().unwrap_or(100.0);
        } else {
            world.is_on_battery = false;
        }
        world.saves_power =
            first("power-profile").is_some_and(|p| text(p, "chosen") == "power-saver");
        self.set_world(world);
    }

    fn set_world(&mut self, world: World) {
        if world != self.world {
            self.world = world;
            self.order(Order::World(world));
        }
    }

    fn source(&mut self, id: &str, now: Instant) {
        let Some(object) = self.tree.get(&id.to_owned()) else {
            self.sources.gone(id);
            return;
        };
        let props = props_of(object);
        // Until it is known which ones people don't want, none is asked.
        if !self.has_begun || self.is_off(id) {
            self.sources.gone(id);
            return;
        }
        let known = {
            let private = lock(&self.answering.private);
            private.known(id)
        };
        self.sources.upsert(id, &props, &known, now);
        if let Some(source) = self.sources.get(id).filter(|s| !s.is_live) {
            let today = usage::today() as i64;
            let seen = lock(&self.answering.private).seen(id, &source.label, &source.app, today);
            if let Err(e) = seen {
                tracing::warn!("can't write down what apps have: {e}");
            }
        }
    }

    fn is_off(&self, id: &str) -> bool {
        lock(&self.answering.rules).off.iter().any(|o| o == id)
    }

    /// Delete what we have from them
    fn forget_sources(&self, sources: Vec<String>) {
        let answering = self.answering.clone();
        std::thread::spawn(move || {
            for source in sources {
                if let Err(e) = lock(&answering.private).remove(&source) {
                    tracing::warn!("can't delete what {source} had: {e}");
                }
            }
        });
    }

    fn all_sources(&mut self, now: Instant) {
        let all = self.tree.objects_of_type("search-source").into_iter();
        let all: Vec<String> = all.map(|o| o.id.clone()).collect();
        for id in all {
            self.source(&id, now);
        }
    }

    // -- Settings ----------------------------------------------------------------------

    fn changed(&mut self, id: &str, value: String, now: Instant) {
        let Some((key, ..)) = SETTINGS.iter().find(|(known, ..)| *known == id) else {
            return;
        };
        self.settings.insert(*key, value);
        // Before all are known, something could be read that nobody wants to be read.
        if self.settings.len() == SETTINGS.len() {
            self.apply(now);
        }
    }

    fn setting(&self, key: &str) -> &str {
        self.settings
            .get(key)
            .map(String::as_str)
            .unwrap_or_default()
    }

    fn apply(&mut self, now: Instant) {
        let is_first = !std::mem::replace(&mut self.has_begun, true);
        let choice = Choice {
            excluded: Excluded::parse(self.setting("excluded"), &self.outside.home),
            reads_content: self.setting("content") != "false",
        };
        let off: Vec<String> = self
            .setting("sources-off")
            .lines()
            .map(str::to_owned)
            .collect();
        self.asks_devices = self.setting("devices") == "true";
        self.is_paused = self.setting("pause") == "true";
        let old = {
            let mut rules = lock(&self.answering.rules);
            rules.excluded = choice.excluded.clone();
            rules.reads_content = choice.reads_content;
            std::mem::replace(&mut rules.off, off.clone())
        };
        let world = World {
            is_paused: self.is_paused,
            ..self.world
        };
        self.set_world(world);
        self.order(Order::Choice(choice));
        // What is no longer wanted is deleted at once, and also what was turned off while we weren't there.
        let gone: Vec<String> = off
            .iter()
            .filter(|o| is_first || !old.contains(o))
            .cloned()
            .collect();
        if !gone.is_empty() {
            self.forget_sources(gone);
        }
        if is_first || off != old {
            self.all_sources(now);
        }
    }

    fn message(&mut self, kind: &str, props: &[Prop]) {
        match kind {
            "rebuild" => self.order(Order::Rebuild),
            "pause" | "resume" => {
                let is_paused = kind == "pause";
                let value = val("value", is_paused.to_string());
                self.out.batch(|em| em.message("set", "pause", &[value]));
                self.settings.insert("pause", is_paused.to_string());
                self.is_paused = is_paused;
                self.set_world(World {
                    is_paused,
                    ..self.world
                });
            }
            "forget-used" => {
                if let Err(e) = lock(&self.answering.usage).forget() {
                    tracing::warn!("can't forget what was opened: {e}");
                }
            }
            "used" => {
                let uri = match (get(props, "path"), get(props, "uri")) {
                    (Some(path), _) => uri_of(Path::new(path)),
                    (None, Some(uri)) if uri.len() <= 2000 => uri.to_owned(),
                    _ => return,
                };
                let query = self.answering.query(get(props, "text").unwrap_or_default());
                let added = lock(&self.answering.usage).add(&uri, &query.whole, usage::today());
                if let Err(e) = added {
                    tracing::warn!("can't remember what was opened: {e}");
                }
            }
            _ => {}
        }
    }

    /// Say how it is with the index
    fn show(&mut self) {
        let Some(status) = self.status else {
            return;
        };
        let state = match (status.is_paused, status.is_scanning, status.counts.waiting) {
            (true, ..) => "paused",
            (_, true, _) => "scanning",
            (_, _, 0) => "ready",
            _ if status.reason.is_some() => "paused",
            _ => "indexing",
        };
        let mut props = vec![val("state", state)];
        props.extend(status.reason.map(|r| val("reason", r.name())));
        let counts = status.counts;
        for (key, number) in [
            ("files", counts.files),
            ("waiting", counts.waiting),
            ("failed", counts.failed),
        ] {
            props.push(val(key, number.to_string()));
        }
        props.push(val("size", status.bytes.to_string()));
        if props != self.said {
            self.out
                .batch(|em| em.upsert("search-index", "index", &props));
            self.said = props;
        }
    }

    fn failed(&self, seq: u64) {
        let (sender, answer) = channel();
        self.order(Order::Failed(sender));
        let out = self.out.clone();
        std::thread::spawn(move || {
            let paths: Vec<PathBuf> = answer
                .recv_timeout(Duration::from_secs(10))
                .unwrap_or_default();
            let paths: Vec<String> = paths
                .iter()
                .map(|p| p.to_string_lossy().replace('\n', " "))
                .collect();
            out.batch(|em| em.response("failed", seq, &[val("paths", paths.join("\n"))]));
        });
    }

    // -- Questions ---------------------------------------------------------------------

    /// Whoever types doesn't wait for what they had before. Returns what stops the new one.
    fn begin(&self, asker: &str, number: u64) -> impl FnOnce(InterruptHandle) + Send + use<> {
        let (running, asker) = (self.running.clone(), asker.to_owned());
        if !asker.is_empty() {
            let old = lock(&running).insert(asker.clone(), (number, None));
            if let Some((_, Some(old))) = old {
                old.interrupt();
            }
        }
        move |handle| {
            if let Some(entry) = lock(&running).get_mut(&asker) {
                match entry.0 == number {
                    true => entry.1 = Some(handle),
                    false => handle.interrupt(),
                }
            }
        }
    }

    /// `?search` of `search:files`, which never has anything but files in it
    fn files(&mut self, seq: u64, props: &[Prop], now: Instant) {
        self.tidy = Some(now + TIDY);
        let question = Question {
            text: get(props, "text")
                .unwrap_or_default()
                .trim_start()
                .to_owned(),
            folder: get(props, "in")
                .map(PathBuf::from)
                .filter(|f| f.is_absolute()),
            limit: limit_of(props),
            is_fresh: has(props, "fresh"),
            has_snippets: true,
        };
        let asker = get(props, "for").unwrap_or_default().to_owned();
        let number = self.number();
        let ready = self.begin(&asker, number);
        let (answering, out, running) = (
            self.answering.clone(),
            self.out.clone(),
            self.running.clone(),
        );
        std::thread::spawn(move || {
            let is_old =
                !asker.is_empty() && lock(&running).get(&asker).is_some_and(|r| r.0 != number);
            let found = match is_old {
                true => Vec::new(),
                false => answering.files(&question, ready),
            };
            out.batch(|em| em.response("search", seq, &as_paths(&found)));
        });
    }

    /// `?search` of `search:everything`
    fn everything(&mut self, seq: u64, props: &[Prop], now: Instant) {
        self.tidy = Some(now + TIDY);
        let text = get(props, "text")
            .unwrap_or_default()
            .trim_start()
            .to_owned();
        let asker = get(props, "for").unwrap_or_default().to_owned();
        let limit = limit_of(props);
        if !asker.is_empty() {
            let old: Vec<u64> = self
                .rounds
                .iter()
                .filter(|(_, r)| r.asker == asker)
                .map(|(n, _)| *n)
                .collect();
            for number in old {
                self.drop_round(number);
            }
        }
        let query = self.answering.query(&text);
        if query.is_empty() {
            self.respond("search", seq, &[val("results", "")]);
            return;
        }
        let number = self.number();
        let ready = self.begin(&asker, number);
        let question = Question {
            text: text.clone(),
            folder: None,
            limit,
            is_fresh: false,
            has_snippets: true,
        };
        let (answering, sender, words) =
            (self.answering.clone(), self.sender.clone(), query.clone());
        std::thread::spawn(move || {
            // Mail and so on are found fast, also while the names of all files are being read.
            let mut hits = answering.items(&words, limit);
            hits.extend(answering.files(&question, ready).iter().map(as_hit));
            let _ = sender.send(Input::Local(number, hits));
        });
        let mut live = BTreeMap::new();
        if !query.whole.is_empty() && query.filter.allows_items() {
            let ids: Vec<String> = self.sources.live().map(|(id, _)| id.clone()).collect();
            for id in ids {
                live.insert(self.number(), id);
            }
        }
        let props = [val("text", text.trim()), val("limit", FEW.to_string())];
        self.out.batch(|em| {
            live.iter()
                .try_for_each(|(seq, id)| em.request("find", *seq, id, &props))
        });
        let wants_devices =
            self.asks_devices && is_long_enough(&query.whole) && query.filter.allows_files();
        let round = Round {
            asker,
            query,
            seq,
            more: None,
            since: now,
            limit,
            is_answered: false,
            local: None,
            later: Vec::new(),
            live,
            passes: BTreeSet::new(),
            devices: BTreeSet::new(),
            wants_devices,
            text,
        };
        self.rounds.insert(number, round);
    }

    /// Something else is asked for now. Whoever still waits gets nothing.
    fn drop_round(&mut self, number: u64) {
        let Some(round) = self.rounds.remove(&number) else {
            return;
        };
        if !round.is_answered {
            self.respond("search", round.seq, &[val("results", "")]);
        }
        if let Some(seq) = round.more {
            self.respond("more", seq, &[val("results", "")]);
        }
    }

    /// `?more` is answered once there is something, or nothing will come any more.
    fn more(&mut self, seq: u64, props: &[Prop]) {
        let round = get(props, "token")
            .and_then(|t| t.parse().ok())
            .and_then(|t: u64| self.rounds.get_mut(&t));
        let old = match round {
            Some(round) => round.more.replace(seq),
            None => Some(seq),
        };
        if let Some(seq) = old {
            self.respond("more", seq, &[val("results", "")]);
        }
    }

    /// Ask the devices that are there
    fn ask_devices(&mut self, number: u64, now: Instant) {
        self.refused
            .retain(|_, at| now.duration_since(*at) < REFUSED);
        let all = self.tree.objects_of_type("linked-device").into_iter();
        let there = all.filter(|d| {
            let has_service = text(d, "services")
                .split([' ', '\n', ','])
                .any(|s| s == peers::SERVICE);
            is(d, "own") && !is(d, "this") && text(d, "state") == "online" && has_service
        });
        let there =
            there.filter(|d| !self.busy.contains(&d.id) && !self.refused.contains_key(&d.id));
        let there: Vec<String> = there.map(|d| d.id.clone()).take(8).collect();
        for device in there {
            let seq = self.number();
            let props = pass_props(local(&device), peers::FEATURE, peers::SERVICE);
            self.out.batch(|em| em.request("pass", seq, LINK, &props));
            self.busy.insert(device.clone());
            if let Some(round) = self.rounds.get_mut(&number) {
                round.passes.insert(seq);
            }
            self.asked.insert(seq, device);
        }
    }

    fn answered(&mut self, kind: &str, seq: u64, props: &[Prop], now: Instant) {
        match kind {
            "changes" => {
                if let Some(answer) = self.sources.answered(seq, props, now) {
                    self.store(answer);
                }
            }
            "find" => self.found(seq, props),
            "pass" => self.passed(seq, props),
            "serve" if self.serve == Some(seq) => {
                self.serve = None;
                match Server::parse(props) {
                    Ok(server) => self.serve(server),
                    Err(e) => {
                        tracing::debug!("other devices can't ask us: {e:?}");
                        self.ask_serve = Some(now + Duration::from_secs(300));
                    }
                }
            }
            "idle" | "active" if self.idle == Some(seq) => {
                self.idle = None;
                if has(props, "error") {
                    self.ask_idle = Some(now + Duration::from_secs(300));
                    return;
                }
                let is_idle = kind == "idle";
                self.set_world(World {
                    is_idle,
                    ..self.world
                });
                self.ask_seat(if is_idle { "active" } else { "idle" });
            }
            _ => {}
        }
    }

    fn ask_seat(&mut self, what: &str) {
        let seq = self.number();
        self.idle = Some(seq);
        let props = match what {
            "idle" => vec![val("after", IDLE.to_string())],
            _ => Vec::new(),
        };
        self.out.batch(|em| em.request(what, seq, SEAT, &props));
    }

    fn serve(&mut self, server: Server) {
        self.is_served = true;
        let (answering, sender) = (self.answering.clone(), self.sender.clone());
        std::thread::spawn(move || {
            peers::serve(server, move |question| {
                let question = Question {
                    text: question.text.clone(),
                    folder: None,
                    limit: question.limit,
                    is_fresh: false,
                    has_snippets: question.snippets,
                };
                answering.files(&question, |_| ())
            });
            let _ = sender.send(Input::Unserved);
        });
    }

    fn store(&self, answer: Answer) {
        let (answering, sender) = (self.answering.clone(), self.sender.clone());
        std::thread::spawn(move || {
            let (source, result, has_more) = match answer {
                Answer::Reset { source } => {
                    let result = lock(&answering.private).reset(&source);
                    (source, result, true)
                }
                Answer::Store {
                    source,
                    since,
                    mut part,
                    data,
                } => {
                    part.items = data.items();
                    let result = lock(&answering.private).store(&source, &since, &part);
                    (source, result, part.has_more)
                }
            };
            if let Err(e) = &result {
                tracing::warn!("can't write down what {source} has: {e}");
            }
            let _ = sender.send(Input::Stored(source, result.is_ok(), has_more));
        });
    }

    /// A source with something live has answered.
    fn found(&mut self, seq: u64, props: &[Prop]) {
        let Some(round) = self.rounds.values_mut().find(|r| r.live.contains_key(&seq)) else {
            return;
        };
        let id = round.live.remove(&seq).unwrap_or_default();
        let Some(source) = self.sources.get(&id) else {
            return;
        };
        let items = get(props, "items").unwrap_or_default();
        let items = &items[..items.floor_char_boundary(64 * 1024)];
        let items = Item::parse_all(items, FEW);
        round.later.extend(of_source(
            items,
            &id,
            &source.label,
            &source.app,
            &round.query,
        ));
    }

    fn passed(&mut self, seq: u64, props: &[Prop]) {
        let Some(device) = self.asked.remove(&seq) else {
            return;
        };
        let round = self
            .rounds
            .iter_mut()
            .find(|(_, r)| r.passes.contains(&seq));
        let Some((&number, round)) = round else {
            // The question is over already.
            self.busy.remove(&device);
            return;
        };
        round.passes.remove(&seq);
        let Some(object) = self.tree.get(&device) else {
            self.busy.remove(&device);
            return;
        };
        let question = peers::Question {
            text: round.text.trim().to_owned(),
            limit: round.limit.min(peers::MOST),
            // Only where it costs nothing
            snippets: text(object, "way") == "local",
        };
        round.devices.insert(device.clone());
        let name = text(object, "name").to_owned();
        let (ask, sender, props) = (
            self.outside.ask.clone(),
            self.sender.clone(),
            props.to_vec(),
        );
        std::thread::spawn(move || {
            let result = ask(&props, &question, local(&device), &name);
            let _ = sender.send(Input::Device(number, device, result));
        });
    }

    fn device_answered(
        &mut self,
        number: u64,
        device: &str,
        result: Result<Vec<Hit>, Error>,
        now: Instant,
    ) {
        self.busy.remove(device);
        let hits = match result {
            Ok(hits) => hits,
            Err(e) => {
                tracing::debug!("{device} didn't answer: {e:?}");
                if !e.can_pass() {
                    self.refused.insert(device.to_owned(), now);
                }
                Vec::new()
            }
        };
        // What comes too late is no longer in `devices`.
        if let Some(round) = self.rounds.get_mut(&number)
            && round.devices.remove(device)
        {
            round.later.extend(hits);
        }
    }

    // -- Time --------------------------------------------------------------------------

    /// When [`Self::tick`] has something to do after `now`, if nothing is heard before
    pub fn next(&self, now: Instant) -> Option<Instant> {
        let of_round = |round: &Round| {
            let steps = [
                (!round.is_answered && !round.live.is_empty(), SOON),
                (round.wants_devices, TYPED),
                (!round.live.is_empty(), LATE),
                (round.is_open(), OVER),
                (true, FORGOTTEN),
            ];
            let steps = steps
                .into_iter()
                .filter(|(is_so, _)| *is_so)
                .map(|(_, after)| round.since + after);
            // Those that have passed were looked at already.
            let steps = steps.filter(|at| *at > now);
            steps.min()
        };
        let rounds = self.rounds.values().filter_map(of_round);
        let others = [
            self.sources.next(),
            self.ask_idle,
            self.ask_serve,
            self.tidy,
        ];
        rounds
            .chain(others.into_iter().flatten())
            .filter(|at| *at > now)
            .min()
    }

    pub fn tick(&mut self, now: Instant) {
        if self.ask_idle.is_some_and(|at| at <= now) {
            self.ask_idle = None;
            self.ask_seat("idle");
        }
        if self.ask_serve.is_some_and(|at| at <= now) {
            self.ask_serve = None;
            let seq = self.number();
            self.serve = Some(seq);
            let props = serve_props(peers::SERVICE, &[peers::FEATURE]);
            self.out.batch(|em| em.request("serve", seq, LINK, &props));
        }
        self.ask_sources(now);
        let rounds: Vec<u64> = self.rounds.keys().copied().collect();
        for number in rounds {
            self.go_on(number, now);
        }
        if self.tidy.is_some_and(|at| at <= now) {
            self.tidy_up(now);
        }
    }

    fn ask_sources(&mut self, now: Instant) {
        if self.is_paused || !self.sources.next().is_some_and(|at| at <= now) {
            return;
        }
        let asks = {
            let private = lock(&self.answering.private);
            self.sources.ask(now, |id| Some(private.known(id).cursor))
        };
        self.out.batch(|em| {
            for ask in &asks {
                let limit = crate::sources::PART.to_string();
                let props = [val("since", ask.since.as_str()), val("limit", limit)];
                em.request("changes", ask.seq, &ask.source, &props)?;
            }
            Ok(())
        });
    }

    fn go_on(&mut self, number: u64, now: Instant) {
        let Some(round) = self.rounds.get_mut(&number) else {
            return;
        };
        let age = now.duration_since(round.since);
        if age >= LATE {
            round.live.clear();
        }
        if age >= OVER {
            round.passes.clear();
            round.devices.clear();
        }
        if round.wants_devices && age >= TYPED {
            round.wants_devices = false;
            self.ask_devices(number, now);
        }
        let Some(round) = self.rounds.get_mut(&number) else {
            return;
        };
        let is_ready = round.live.is_empty() || age >= SOON;
        if !round.is_answered && is_ready && round.local.is_some() {
            round.is_answered = true;
            // It stays there, as one that isn't there yet would keep the question open.
            let mut hits = round.local.replace(Vec::new()).unwrap_or_default();
            hits.append(&mut round.later);
            sort(&mut hits);
            let mut props = vec![val("results", lines(&hits))];
            props.extend(suggest(&round.text).map(|s| val("suggest", s)));
            if round.is_open() {
                props.push(val("more", number.to_string()));
            }
            let seq = round.seq;
            self.respond("search", seq, &props);
        }
        let Some(round) = self.rounds.get_mut(&number) else {
            return;
        };
        let is_open = round.is_open();
        if round.is_answered
            && (!round.later.is_empty() || !is_open)
            && let Some(seq) = round.more.take()
        {
            let mut hits = std::mem::take(&mut round.later);
            sort(&mut hits);
            let mut props = vec![val("results", lines(&hits))];
            if is_open {
                props.push(val("more", number.to_string()));
            }
            self.respond("more", seq, &props);
        }
        let is_done = self
            .rounds
            .get(&number)
            .is_some_and(|r| r.is_answered && !is_open && r.later.is_empty());
        if is_done || age >= FORGOTTEN {
            self.drop_round(number);
        }
    }

    fn tidy_up(&mut self, now: Instant) {
        // The names of all files take memory, but only for a while after a question.
        self.tidy = match self.answering.live.tidy() {
            true => Some(now + TIDY),
            false => Some(now + Duration::from_secs(3600)),
        };
        let today = usage::today() as i64;
        if self.tidied == today {
            return;
        }
        self.tidied = today;
        let answering = self.answering.clone();
        std::thread::spawn(move || {
            let result = lock(&answering.private).tidy(today);
            let result = result.and_then(|()| lock(&answering.usage).tidy(usage::today()));
            if let Err(e) = result {
                tracing::warn!("can't tidy up: {e}");
            }
        });
    }
}

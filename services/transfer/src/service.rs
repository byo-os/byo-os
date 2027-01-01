//! What others see of the transfers: objects, tasks, notifications and questions. Sending and receiving happens elsewhere;
//! here comes only how it is.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer as Chosen};
use byo_kit::copied::Copied;
use byo_kit::objects::{is, text};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::props::{get, has};
use byo_kit::{folders, formats, linked, opening};
use byo_kit::{tr, tr_later, tr_now, trn};

use crate::door::{Error, LINK, Peer};
use crate::names::line;
use crate::outside::is_metered;
use crate::send::near::{is_guest, is_near};
use crate::send::outgoing::{Around, Phase, To, Waits};
use crate::send::{Answer, Offer, incoming, is_about, outgoing};
use crate::words::{What, left_out, quoted};

/// The object that takes requests
pub(crate) const MAIN: &str = "files";
pub(crate) const DOMAIN: &str = "transfer";
/// What is over sooner than that has no `task`.
const MOMENT: Duration = Duration::from_secs(1);
/// More questions than that aren't on the screen at once.
const QUESTIONS: usize = 3;
/// How many files can be sent at once by naming them. Folders can have any number in them.
const MOST_PATHS: usize = 10_000;
/// To how many devices or people at once
const MOST_TARGETS: usize = 500;

pub enum Input {
    Commands(Vec<Command>),
    /// How it is with all transfers now
    Views(Vec<outgoing::View>, Vec<incoming::View>),
    /// Something of an [`Extra`] may have changed.
    Look,
    End,
}

/// What has to be done after an [`Extra`] has heard something
#[derive(Debug, PartialEq)]
pub enum After {
    Nothing,
    /// This text was copied, by this seat.
    Copy(String, String),
    /// Ask another program: what, whom and with what
    Ask(&'static str, &'static str, Vec<Prop>),
}

/// Another way to send and receive, with objects of its own. The tree has what `byo-devices` and `byo-hardware` know.
pub trait Extra {
    /// `None` if it isn't for it
    fn hear(&mut self, command: &Command, tree: &ObjectTree) -> Option<After>;
    /// Something may have changed, or a second is over.
    fn look(&mut self, tree: &ObjectTree, now: Instant);
    /// The language is another one, so what is there is said again.
    fn speak(&mut self);
}

/// What someone wants to happen with a transfer
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Pause,
    Resume,
    Cancel,
    Accept,
    Refuse,
}

/// What does the work. None of this waits for anything.
pub trait Work {
    fn send(
        &self,
        to: To,
        paths: Vec<PathBuf>,
        note: String,
        text: Option<String>,
        url: Option<String>,
    ) -> String;
    /// Files that another program has a use for, and whether it shows them itself
    fn send_for(&self, to: To, paths: Vec<PathBuf>, about: String, is_quiet: bool) -> String;
    fn act(&self, id: &Id, act: Act);
    fn set_around(&self, around: Around);
    fn set_folder(&self, folder: PathBuf);
}

/// What a notification has buttons for: their names, and what is on them
type Actions = &'static [(&'static str, &'static str)];
const SHOW: Actions = &[("show", tr_later!("Show in Files"))];
const COPY: Actions = &[("copy", tr_later!("Copy"))];
const COPY_LINK: Actions = &[("copy", tr_later!("Copy Link"))];
const OPEN_LINK: Actions = &[
    ("open", tr_later!("Open Link")),
    ("copy", tr_later!("Copy Link")),
];

/// Which transfer
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Id {
    Out(String),
    In(String),
}

impl Id {
    /// Also with the name of our program in front
    fn parse(name: &str) -> Option<Self> {
        let name = name.rsplit(':').next()?;
        match name.split_once('-')? {
            ("out", id) => Some(Self::Out(id.to_owned())),
            ("in", key) => Some(Self::In(key.to_owned())),
            _ => None,
        }
    }

    fn object(&self) -> String {
        match self {
            Self::Out(id) => format!("out-{id}"),
            Self::In(key) => format!("in-{key}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Preparing,
    /// Someone here has to accept it.
    Asks,
    Active,
    Waiting,
    Paused,
    Done,
    Refused,
    Cancelled,
    Failed,
}

impl State {
    fn word(self) -> &'static str {
        match self {
            Self::Preparing => "preparing",
            Self::Asks => "asks",
            Self::Active => "active",
            Self::Waiting => "waiting",
            Self::Paused => "paused",
            Self::Done => "done",
            Self::Refused => "refused",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
        }
    }

    fn is_over(self) -> bool {
        matches!(
            self,
            Self::Done | Self::Refused | Self::Cancelled | Self::Failed
        )
    }
}

/// A transfer as people see it, whatever its direction
#[derive(Debug, Clone, PartialEq)]
struct Shown {
    state: State,
    /// What is sent, such as `“Plan.pdf”` or `3 items`
    what: What,
    /// The name of the other side
    who: String,
    /// More about the state, if there is something to say
    text: String,
    device: String,
    person: String,
    items: u64,
    done: u64,
    total: u64,
    left_out: u64,
    /// What a program has it for
    about: String,
    /// That program shows how it is.
    is_quiet: bool,
    /// Where it is, once it has arrived
    path: String,
}

struct Known {
    shown: Shown,
    since: Instant,
    /// What the `task` has, if there is one
    task: Option<Vec<Prop>>,
    /// Someone has seen how it ended.
    is_seen: bool,
}

struct Digits {
    shown: String,
    is_open: bool,
}

pub struct Service<W: Work> {
    out: SharedOut,
    work: W,
    /// What `byo-devices` and `byo-hardware` know
    tree: ObjectTree,
    around: Around,
    known: BTreeMap<Id, Known>,
    /// How those that are sent were last
    sending: Vec<outgoing::View>,
    /// The language is another one, so all is said again.
    is_speaking: bool,
    incoming: HashMap<String, incoming::View>,
    /// By their keys: the questions that are on the screen, and whom they are about
    questions: BTreeMap<String, String>,
    /// Those that were answered, as what we hear can still be from before
    answered: BTreeSet<String>,
    notes: BTreeSet<String>,
    /// Digits that people can compare with those on the other device, by the transfers that they are for
    digits: BTreeMap<String, Digits>,
    copied: Copied,
    /// What was over when we have started is old, and nobody hears of it again.
    has_begun: bool,
    next: u64,
    extras: Vec<Box<dyn Extra>>,
}

/// What is sent, in a few words
fn what(offer: &Offer) -> What {
    match (&offer.top[..], &offer.url) {
        ([], Some(_)) => What::Link,
        ([], None) if offer.text.is_some() => What::Text,
        ([], None) => What::Files,
        ([one], _) => What::One(line(&one.name, 60)),
        (some, _) => {
            // The list only has the first ones, and `items` also counts what is in folders.
            let is_whole = !some.iter().any(|t| t.folder);
            let count = if is_whole {
                offer.items as usize
            } else {
                some.len()
            };
            What::Many(count.max(some.len()) as u64)
        }
    }
}

/// Whether programs of others may open such an address without anyone looking at it first
fn is_safe(url: &str) -> bool {
    let scheme = url.split_once(':').map(|(s, _)| s.to_ascii_lowercase());
    let is_plain = !url.chars().any(|c| c.is_control() || c.is_whitespace());
    is_plain && scheme.is_some_and(|s| matches!(&*s, "http" | "https" | "mailto"))
}

/// Where received files go if nobody has chosen something else
fn downloads() -> PathBuf {
    let mut all = folders::special().into_iter();
    let found = all.find_map(|(path, role)| (role == "downloads").then_some(path));
    found.unwrap_or_else(|| folders::home().join("Downloads"))
}

/// A folder from the settings
fn chosen(value: &str) -> PathBuf {
    match value.strip_prefix("~/") {
        Some(rest) => folders::home().join(rest),
        None if value.starts_with('/') => value.into(),
        None => downloads(),
    }
}

/// The ID in the name of an object of `byo-devices`
pub(crate) fn id_of(object: &str) -> &str {
    object.rsplit(':').next().unwrap_or_default()
}

impl<W: Work> Service<W> {
    pub fn new(out: SharedOut, work: W) -> Self {
        out.batch(|em| {
            em.observe_many(&[
                "linked-device",
                "linked-person",
                "link-account",
                "nearby-device",
                "network",
            ])?;
            em.upsert("transfers", MAIN, &[] as &[Prop])?;
            let props = [
                val("domain", DOMAIN),
                val("key", "folder"),
                val("default", ""),
            ];
            em.upsert("setting", "set-folder", &props)
        });
        work.set_folder(downloads());
        Self {
            out,
            work,
            tree: ObjectTree::new(),
            around: Around::default(),
            known: BTreeMap::new(),
            sending: Vec::new(),
            is_speaking: false,
            incoming: HashMap::new(),
            questions: BTreeMap::new(),
            answered: BTreeSet::new(),
            notes: BTreeSet::new(),
            digits: BTreeMap::new(),
            copied: Copied::default(),
            has_begun: false,
            next: 0,
            extras: Vec::new(),
        }
    }

    pub fn add(&mut self, extra: Box<dyn Extra>) {
        self.extras.push(extra);
    }

    pub fn hear(&mut self, input: Input, now: Instant) {
        match input {
            Input::Commands(commands) => {
                let is_new = formats::is_new(&commands);
                for command in commands {
                    let mut extras = self.extras.iter_mut();
                    match extras.find_map(|e| e.hear(&command, &self.tree)) {
                        Some(after) => self.after(after),
                        None => self.command(command),
                    }
                }
                if is_new {
                    self.speak(now);
                }
            }
            Input::Views(sending, receiving) => self.views(sending, receiving, now),
            Input::Look => self.look(now),
            Input::End => {}
        }
    }

    fn speak(&mut self, now: Instant) {
        if self.has_begun {
            let receiving = self.incoming.values().cloned().collect();
            self.is_speaking = true;
            self.views(self.sending.clone(), receiving, now);
            self.is_speaking = false;
        }
        for extra in &mut self.extras {
            extra.speak();
        }
    }

    fn look(&mut self, now: Instant) {
        for extra in &mut self.extras {
            extra.look(&self.tree, now);
        }
    }

    fn after(&mut self, after: After) {
        match after {
            After::Nothing => {}
            After::Copy(text, seat) => {
                let copied = &mut self.copied;
                self.out.page(|page| copied.put(page, text, &seat));
            }
            After::Ask(kind, to, props) => self.request(kind, to, &props),
        }
    }

    /// Something could take long enough for a `task` now.
    pub fn tick(&mut self, now: Instant) {
        let ids: Vec<Id> = self.known.keys().cloned().collect();
        for id in ids {
            self.show_task(&id, now);
        }
        self.look(now);
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let kind = kind.as_str();
                self.out
                    .batch(|em| em.ack(kind, seq, &[val("handled", "true")]));
                self.event(kind, id_of(&id), &props);
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(|t| id_of(t).to_owned());
                let target = target.unwrap_or_default();
                let answer = match kind.as_str() {
                    "send" if target == MAIN => self.send(&props, false),
                    "send-for" if target == MAIN => self.send(&props, true),
                    "accept" if target == MAIN => self.accept_for(&props).then(Vec::new),
                    kind => self.copied.answer(kind, &target, &props),
                };
                let answer = answer.unwrap_or_else(|| vec![val("error", "unknown")]);
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if id_of(&target) == MAIN => {
                let act = match kind.as_str() {
                    "send" => {
                        let answer = self.send(&props, false).unwrap_or_default();
                        if let Some(why) = get(&answer, "text") {
                            self.note("failed", tr!("Nothing was sent"), why, &[]);
                        }
                        return;
                    }
                    // Nobody hears why it wasn't possible, as whoever has asked for it shows how it is.
                    "send-for" => {
                        if let Some(why) = self
                            .send(&props, true)
                            .and_then(|a| get(&a, "text").map(str::to_owned))
                        {
                            tracing::warn!("files of a program weren't sent: {why}");
                        }
                        return;
                    }
                    "accept" => {
                        self.accept_for(&props);
                        return;
                    }
                    "pause" => Act::Pause,
                    "resume" => Act::Resume,
                    "cancel" => Act::Cancel,
                    _ => return,
                };
                if let Some(id) = get(&props, "transfer").and_then(Id::parse) {
                    self.act(&id, act);
                }
            }
            other @ (Command::Upsert { .. } | Command::Patch { .. } | Command::Destroy { .. }) => {
                self.tree.apply(&[other], str::to_owned, |_, _| ());
                self.look_around();
            }
            _ => {}
        }
    }

    /// Whoever some files are for wants them. All else is only for people, in the question.
    fn accept_for(&mut self, props: &[Prop]) -> bool {
        let Some(Id::In(key)) = get(props, "transfer").and_then(Id::parse) else {
            return false;
        };
        let view = self.incoming.get(&key);
        let waits = view.is_some_and(|v| !v.offer.about.is_empty() && v.answer == Answer::Waiting);
        if waits {
            self.act(&Id::In(key), Act::Accept);
        }
        waits
    }

    // -- Others ---------------------------------------------------------------------------------------

    fn look_around(&mut self) {
        let mut around = Around::default();
        // Whatever is for one that is lost fails, with the reason, instead of waiting for it.
        let online = linked::read(&self.tree).into_iter();
        let online = online.filter(|d| d.is_online() && !d.is_this);
        around.online = online
            .map(|d| (d.id, d.person.unwrap_or_default()))
            .collect();
        for device in self.tree.objects_of_type("nearby-device") {
            let id = id_of(&device.id);
            if is(device, "receiving") && is_near(id) {
                around.online.insert(id.to_owned(), String::new());
            }
        }
        if let Some(own) = self.tree.objects_of_type("link-account").into_iter().next() {
            around.near = Some(text(own, "near"))
                .filter(|n| is_near(n))
                .unwrap_or_default()
                .to_owned();
        }
        around.is_metered = is_metered(&self.tree);
        if around != self.around {
            self.work.set_around(around.clone());
            self.around = around;
        }
    }

    fn name_of(&self, kind: &str, id: &str) -> Option<String> {
        let mut all = self.tree.objects_of_type(kind).into_iter();
        let object = all.find(|o| id_of(&o.id) == id)?;
        Some(line(text(object, "name"), 60)).filter(|n| !n.is_empty())
    }

    /// Who is meant by `device:<id>`, `person:<id>` or the name of an object of `byo-devices`
    fn find(&self, to: &str) -> Option<To> {
        let is_there = |kind: &str| {
            let all = self.tree.objects_of_type(kind);
            all.into_iter().any(|o| id_of(&o.id) == id_of(to))
        };
        let id = id_of(to).to_owned();
        if is_near(&id) {
            return is_there("nearby-device").then_some(To::Device(id));
        }
        let only = to.split_once(':').map(|(kind, _)| kind);
        if only != Some("person") && is_there("linked-device") {
            return Some(To::Device(id));
        }
        (only != Some("device") && is_there("linked-person")).then_some(To::Person(id))
    }

    // -- Sending --------------------------------------------------------------------------------------

    /// Only what may do `is_for` has a use for the files. The firewall says who that is, as nobody else knows who asks.
    fn send(&mut self, props: &[Prop], is_for: bool) -> Option<Vec<Prop>> {
        let error = |word: &str, text: &str| Some(vec![val("error", word), val("text", text)]);
        let mut all: Vec<To> = Vec::new();
        for to in get(props, "to")
            .unwrap_or_default()
            .lines()
            .take(MOST_TARGETS)
        {
            if let Some(to) = self.find(to).filter(|t| !all.contains(t)) {
                all.push(to);
            }
        }
        if all.is_empty() {
            return error("unknown-device", tr!("This device isn’t linked any more."));
        }
        let some = |name: &str| {
            get(props, name)
                .filter(|t| !t.is_empty())
                .map(str::to_owned)
        };
        let paths = get(props, "paths").unwrap_or_default().split('\n');
        let paths: Vec<PathBuf> = paths.filter(|p| !p.is_empty()).map(PathBuf::from).collect();
        let (text, url) = (some("text"), some("url"));
        if paths.iter().any(|p| !p.is_absolute()) {
            return error("files", tr!("These files aren’t on this computer."));
        }
        if paths.len() > MOST_PATHS {
            return error(
                "files",
                tr!("These are too many files. Put them in a folder first."),
            );
        }
        if paths.is_empty() && text.is_none() && url.is_none() {
            return error("nothing", tr!("There is nothing to send."));
        }
        let offer = Offer {
            text: text.clone(),
            url: url.clone(),
            id: crate::door::new_id(),
            ..Offer::default()
        };
        if paths.is_empty() && !offer.is_possible() {
            return error(
                "too-long",
                tr!("The text is too long. Save it as a file first."),
            );
        }
        let note = line(&some("note").unwrap_or_default(), 500);
        let about = some("for").filter(|_| is_for);
        let is_wrong = about
            .as_ref()
            .is_some_and(|a| !is_about(a) || paths.is_empty());
        if is_wrong || (is_for && about.is_none()) {
            return error("for", tr!("It isn’t clear what these files are for."));
        }
        let mut names = Vec::new();
        for to in all {
            let id = match &about {
                Some(about) => {
                    let is_quiet = has(props, "quiet");
                    self.work
                        .send_for(to, paths.clone(), about.clone(), is_quiet)
                }
                None => {
                    let (note, text, url) = (note.clone(), text.clone(), url.clone());
                    self.work.send(to, paths.clone(), note, text, url)
                }
            };
            names.push(format!("{DOMAIN}:{}", Id::Out(id).object()));
        }
        Some(vec![val("transfer", names.join("\n"))])
    }

    fn act(&mut self, id: &Id, act: Act) {
        if self.known.contains_key(id) {
            self.work.act(id, act);
        }
    }

    // -- How it is ------------------------------------------------------------------------------------

    fn views(
        &mut self,
        sending: Vec<outgoing::View>,
        receiving: Vec<incoming::View>,
        now: Instant,
    ) {
        let mut all: Vec<(Id, Shown)> = Vec::new();
        let known: Vec<String> = self.digits.keys().cloned().collect();
        for id in known {
            if !sending
                .iter()
                .any(|v| v.id == id && v.waits == Some(Waits::Answer))
            {
                self.close_digits(&id);
                self.digits.remove(&id);
            }
        }
        self.sending.clone_from(&sending);
        for view in sending {
            let shown = self.outgoing(&view);
            self.show_digits(&view, &shown);
            all.push((Id::Out(view.id), shown));
        }
        self.incoming.clear();
        for view in receiving {
            all.push((Id::In(view.key.clone()), self.receiving(&view)));
            self.incoming.insert(view.key.clone(), view);
        }
        let is_there = |id: &Id| all.iter().any(|(i, _)| i == id);
        let gone: Vec<Id> = self
            .known
            .keys()
            .filter(|id| !is_there(id))
            .cloned()
            .collect();
        for id in gone {
            self.remove(&id);
        }
        for (id, shown) in all {
            self.show(id, shown, now);
        }
        self.has_begun = true;
        self.ask();
    }

    fn outgoing(&self, view: &outgoing::View) -> Shown {
        let (kind, id) = match &view.to {
            To::Device(id) if is_near(id) => ("nearby-device", id),
            To::Device(id) => ("linked-device", id),
            To::Person(id) => ("linked-person", id),
        };
        let name = self.name_of(kind, id).unwrap_or_default();
        let who = match &*name {
            "" => tr!("Unknown device").to_owned(),
            name => name.to_owned(),
        };
        let state = match view.phase {
            Phase::Done => State::Done,
            Phase::Refused => State::Refused,
            Phase::Cancelled => State::Cancelled,
            Phase::Failed => State::Failed,
            _ if view.is_paused => State::Paused,
            _ if view.waits.is_some() => State::Waiting,
            Phase::Preparing => State::Preparing,
            Phase::Sending => State::Active,
        };
        let text = match (state, view.waits) {
            (State::Refused, _) => match Error::of(&view.problem) {
                e @ (Error::Denied | Error::Unanswered) => e.text(&name),
                _ => tr!("{name} declined.", name = &*who),
            },
            (State::Failed, _) => view.problem.clone(),
            (State::Done, _) if view.left_out > 0 => left_out(view.left_out),
            (State::Waiting, Some(waits)) => match waits {
                Waits::Device => {
                    tr!("Waiting for “{device}”, which is offline", device = &*who)
                }
                Waits::Answer => tr!("Waiting for {name} to accept", name = &*who),
                Waits::There => tr!("Paused on “{device}”", device = &*who),
                Waits::Room => {
                    tr!("There isn’t enough space on “{device}”", device = &*who)
                }
                Waits::Metered => tr!("Paused on mobile data. Resume to use it anyway.").into(),
            },
            (State::Active, _) => match Error::of(&view.problem) {
                Error::Failed(_) => String::new(),
                e => e.text(&name),
            },
            _ => String::new(),
        };
        let (device, person) = match &view.to {
            To::Device(id) => (id.clone(), String::new()),
            To::Person(id) => (view.device.clone().unwrap_or_default(), id.clone()),
        };
        Shown {
            state,
            what: what(&view.offer),
            who,
            text,
            device,
            person,
            items: view.offer.items,
            done: view.done,
            total: view.total,
            left_out: view.left_out,
            about: view.offer.about.clone(),
            is_quiet: view.is_quiet,
            path: String::new(),
        }
    }

    fn receiving(&self, view: &incoming::View) -> Shown {
        let peer = &view.peer;
        let who = sender(peer);
        let (state, text) = match view.answer {
            Answer::Waiting => (State::Asks, String::new()),
            Answer::Accepted if view.is_connected => (State::Active, String::new()),
            Answer::Accepted => (
                State::Waiting,
                tr!("Waiting for “{device}”", device = line(&peer.name, 60)),
            ),
            Answer::Paused => (State::Paused, String::new()),
            Answer::Refused => (State::Refused, String::new()),
            Answer::Finished => (State::Done, String::new()),
            Answer::Full => (
                State::Waiting,
                tr!("There isn’t enough space on this computer").into(),
            ),
            Answer::Failed => (State::Failed, tr!("The files couldn’t be saved.").into()),
        };
        Shown {
            state,
            what: what(&view.offer),
            who,
            text,
            device: peer.device.clone(),
            person: peer.person.clone(),
            items: view.offer.items,
            done: view.done,
            total: view.total,
            left_out: view.left_out as u64,
            about: view.offer.about.clone(),
            is_quiet: !view.offer.about.is_empty(),
            path: match view.answer {
                Answer::Finished if !view.offer.about.is_empty() => {
                    let paths = view.got.iter().map(|p| p.to_string_lossy());
                    paths.collect::<Vec<_>>().join("\n")
                }
                _ => String::new(),
            },
        }
    }

    fn show(&mut self, id: Id, shown: Shown, now: Instant) {
        let before = self.known.get(&id).map(|k| k.shown.clone());
        if before.as_ref() == Some(&shown) && !self.is_speaking {
            return;
        }
        let mut props = vec![
            val(
                "direction",
                if matches!(id, Id::Out(_)) {
                    "out"
                } else {
                    "in"
                },
            ),
            val("name", shown.what.name()),
            val("peer", &*shown.who),
            val("device", &*shown.device),
            val("person", &*shown.person),
            val("items", shown.items.to_string()),
            val("done", shown.done.to_string()),
            val("total", shown.total.to_string()),
            val("state", shown.state.word()),
        ];
        if !shown.text.is_empty() {
            props.push(val("text", &*shown.text));
        }
        if shown.left_out > 0 {
            props.push(val("left-out", shown.left_out.to_string()));
        }
        for (name, value) in [("for", &shown.about), ("path", &shown.path)] {
            if !value.is_empty() {
                props.push(val(name, &**value));
            }
        }
        self.out
            .batch(|em| em.upsert("transfer", &id.object(), &props));
        let was_over = before.is_some_and(|b| b.state.is_over());
        let is_over = shown.state.is_over();
        let is_new_end = is_over && !was_over && self.has_begun;
        let known = self.known.entry(id.clone()).or_insert_with(|| Known {
            shown: shown.clone(),
            since: now,
            task: None,
            is_seen: is_over && !is_new_end,
        });
        known.shown = shown;
        self.show_task(&id, now);
        if let Id::In(key) = &id
            && is_new_end
        {
            self.received(key);
        }
    }

    fn remove(&mut self, id: &Id) {
        let known = self.known.remove(id);
        let object = id.object();
        let has_task = known.is_some_and(|k| k.task.is_some());
        self.out.batch(|em| {
            if has_task {
                em.destroy("task", &format!("task-{object}"))?;
            }
            em.destroy("transfer", &object)
        });
    }

    /// Whatever takes a while is a `task`, also while it waits. It stays if something went wrong, until someone has seen it.
    fn show_task(&mut self, id: &Id, now: Instant) {
        let Some(known) = self.known.get_mut(id) else {
            return;
        };
        let shown = &known.shown;
        let is_out = matches!(id, Id::Out(_));
        let has_failed = shown.state == State::Failed || (is_out && shown.state == State::Refused);
        let is_due = now.duration_since(known.since) >= MOMENT;
        let is_wanted = match shown.state {
            State::Asks | State::Cancelled => false,
            _ if known.is_seen || shown.is_quiet => false,
            // Those that were there for a moment only need to end. What has arrived has a notification.
            State::Done => is_out && (known.task.is_some() || shown.left_out > 0),
            State::Refused => is_out,
            State::Failed => true,
            _ => is_due,
        };
        let name = format!("task-{}", id.object());
        if !is_wanted {
            if known.task.take().is_some() {
                self.out.batch(|em| em.destroy("task", &name));
            }
            return;
        }
        let state = match shown.state {
            _ if has_failed => "failed",
            State::Done => "done",
            State::Paused => "paused",
            State::Waiting => "waiting",
            _ => "running",
        };
        let what = &shown.what;
        let title = match (is_out, shown.state) {
            (true, State::Done) => what.sent(),
            (true, _) if has_failed => what.not_sent(),
            (true, _) => what.sending(),
            (false, _) if has_failed => what.not_received(),
            (false, _) => what.receiving(),
        };
        let status = match (&*shown.text, is_out) {
            ("", true) => tr!("To {name}", name = &*shown.who),
            ("", false) => tr!("From {name}", name = &*shown.who),
            (text, _) => text.to_owned(),
        };
        let icon = match is_out {
            true => "sf:arrow.up.circle fd:document-send",
            false => "sf:arrow.down.circle fd:document-save",
        };
        let mut props = vec![
            val("title", title),
            val("status", status),
            val("state", state),
            val("icon", icon),
        ];
        if shown.total > 0 && shown.state != State::Preparing && !has_failed {
            props.push(val("done", shown.done.to_string()));
            props.push(val("total", shown.total.to_string()));
            props.push(val("unit", "bytes"));
        }
        if !shown.state.is_over() {
            props.push(val("can", "pause cancel"));
        }
        if known.task.as_ref() != Some(&props) {
            self.out.batch(|em| em.upsert("task", &name, &props));
            known.task = Some(props);
        }
    }

    /// The other side sees these digits, too, if nobody is in between.
    fn show_digits(&mut self, view: &outgoing::View, shown: &Shown) {
        let is_known = self
            .digits
            .get(&view.id)
            .is_some_and(|d| d.shown == view.digits);
        if view.digits.is_empty() || view.waits != Some(Waits::Answer) || is_known {
            return;
        }
        let alert = Alert::new(&tr!(
            "Compare numbers with “{device}”",
            device = &*shown.who
        ))
        .text(tr!(
            "If the other device shows another number, don’t accept it there."
        ))
        .number(&view.digits)
        .button("close", "OK")
        .button("cancel", tr!("Cancel Sending"));
        self.out
            .page(|page| alert.put(&format!("near-{}", view.id), page));
        let digits = Digits {
            shown: view.digits.clone(),
            is_open: true,
        };
        self.digits.insert(view.id.clone(), digits);
    }

    fn close_digits(&mut self, id: &str) {
        if let Some(digits) = self.digits.get_mut(id)
            && std::mem::take(&mut digits.is_open)
        {
            self.out
                .batch(|em| em.destroy("alert", &format!("near-{id}")));
        }
    }

    // -- Questions ------------------------------------------------------------------------------------

    /// Ask about what others want to send, one thing at a time for each of them.
    fn ask(&mut self) {
        self.answered.retain(|key| self.incoming.contains_key(key));
        let is_open = |key: &String| {
            let view = self.incoming.get(key);
            view.is_some_and(|v| v.answer == Answer::Waiting)
        };
        let gone: Vec<String> = self
            .questions
            .keys()
            .filter(|k| !is_open(k))
            .cloned()
            .collect();
        for key in gone {
            self.questions.remove(&key);
            self.out
                .batch(|em| em.destroy("alert", &format!("ask-{key}")));
        }
        let mut waiting: Vec<_> = self.incoming.values().collect();
        waiting.retain(|v| {
            // The program that has a use for it asks.
            if !v.offer.about.is_empty() {
                return false;
            }
            let is_known = self.questions.contains_key(&v.key) || self.answered.contains(&v.key);
            v.answer == Answer::Waiting && !is_known
        });
        waiting.sort_by(|a, b| a.key.cmp(&b.key));
        for view in waiting {
            let peer = &view.peer;
            let who = match &*peer.person {
                "" => peer.device.clone(),
                person => person.to_owned(),
            };
            if self.questions.len() >= QUESTIONS || self.questions.values().any(|w| *w == who) {
                continue;
            }
            self.questions.insert(view.key.clone(), who);
            let id = format!("ask-{}", view.key);
            self.out.page(|page| question(view).put(&id, page));
        }
    }

    fn answered(&mut self, key: &str, chosen: Chosen) {
        if self.questions.remove(key).is_none() {
            return;
        }
        self.out
            .batch(|em| em.destroy("alert", &format!("ask-{key}")));
        let is_yes = chosen.button == "accept";
        if is_yes
            && chosen.is_checked
            && let Some(view) = self.incoming.get(key)
            && !view.peer.person.is_empty()
            && !is_guest(&view.peer)
        {
            let props = [
                val("to", format!("person:{}", view.peer.person)),
                val("feature", "send"),
                val("answer", "always"),
            ];
            self.request("grant", LINK, &props);
        }
        let act = if is_yes { Act::Accept } else { Act::Refuse };
        self.answered.insert(key.to_owned());
        self.work.act(&Id::In(key.to_owned()), act);
        self.ask();
    }

    /// Something has arrived. It is only opened if someone wants that.
    fn received(&mut self, key: &str) {
        let Some(view) = self.incoming.get(key) else {
            return;
        };
        if view.answer != Answer::Finished || !view.offer.about.is_empty() {
            return;
        }
        let peer = &view.peer;
        let who = sender(peer);
        let offer = &view.offer;
        let (summary, mut body, actions) = match (&offer.text, &offer.url) {
            _ if offer.items > 0 => {
                let place = view
                    .got
                    .first()
                    .and_then(|p| p.parent())
                    .and_then(|p| p.file_name());
                let place = place.map_or_else(|| "Downloads".into(), |p| p.to_string_lossy());
                let body = what(offer).is_in(&line(&place, 60));
                (tr!("Files from {name}", name = who), body, SHOW)
            }
            (_, Some(url)) => {
                let actions = if is_safe(url) { OPEN_LINK } else { COPY_LINK };
                (tr!("Link from {name}", name = who), line(url, 200), actions)
            }
            (text, None) => {
                let text = text.as_deref().unwrap_or_default();
                (tr!("Text from {name}", name = who), line(text, 300), COPY)
            }
        };
        if !offer.note.is_empty() {
            body = format!("{}\n{body}", line(&offer.note, 300));
        }
        if view.left_out > 0 {
            let more = trn!(
                "{count} item couldn’t be sent.",
                "{count} items couldn’t be sent.",
                view.left_out
            );
            body = format!("{body} {more}");
        }
        self.note(key, &summary, &body, actions);
    }

    /// `name` is the key of a transfer, or something else that is only there once.
    fn note(&mut self, name: &str, summary: &str, body: &str, actions: Actions) {
        let id = format!("note-{name}");
        let mut props = vec![
            val("app", tr!("File Transfer")),
            val("icon", "sf:arrow.down.circle fd:document-save"),
            val("summary", summary),
            val("body", body),
            val("category", "transfer.complete"),
        ];
        if actions.iter().any(|(name, _)| *name == "show") {
            props.push(flag("default"));
        }
        self.out.batch(|em| {
            em.upsert_with("notification", &id, &props, |em| {
                for (action, label) in actions {
                    em.upsert(
                        "action",
                        &format!("{action}-{name}"),
                        &[val("label", tr_now!(*label))],
                    )?;
                }
                Ok(())
            })
        });
        self.notes.insert(name.to_owned());
    }

    fn close_note(&mut self, name: &str) {
        if self.notes.remove(name) {
            self.out
                .batch(|em| em.destroy("notification", &format!("note-{name}")));
        }
    }

    // -- Events ---------------------------------------------------------------------------------------

    fn request(&mut self, kind: &str, to: &str, props: &[Prop]) {
        // Those of threads that wait for an answer have small numbers.
        self.next += 1;
        let seq = (1 << 40) + self.next;
        self.out.batch(|em| em.request(kind, seq, to, props));
    }

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) {
        if kind == "change" && id == "set-folder" {
            let value = get(props, "value").unwrap_or_default();
            return self.work.set_folder(chosen(value));
        }
        let Some((what, name)) = id.split_once('-') else {
            return;
        };
        match (kind, what) {
            ("press", "ask") => self.answered(name, Chosen::of(props)),
            ("press" | "close", "near") => {
                // It isn't shown again for the same digits.
                self.close_digits(name);
                if kind == "press" && Chosen::of(props).button == "cancel" {
                    self.act(&Id::Out(name.to_owned()), Act::Cancel);
                }
            }
            ("close", "ask") => self.answered(name, Chosen::of(&[])),
            ("close", "note") => self.close_note(name),
            ("activate", "note") => self.use_received("show", name, props),
            ("activate", "show" | "open" | "copy") => self.use_received(what, name, props),
            (_, "task") => {
                let Some(id) = Id::parse(name) else { return };
                match kind {
                    "pause" => self.act(&id, Act::Pause),
                    "resume" => self.act(&id, Act::Resume),
                    "cancel" => self.act(&id, Act::Cancel),
                    "close" => {
                        if let Some(known) = self.known.get_mut(&id) {
                            known.is_seen = known.shown.state.is_over();
                        }
                        self.show_task(&id, Instant::now());
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// Someone has chosen what to do with something that has arrived.
    fn use_received(&mut self, what: &str, key: &str, props: &[Prop]) {
        self.close_note(key);
        let Some(view) = self.incoming.get(key) else {
            return;
        };
        let mut asked = opening::asked_by(props);
        let (text, url) = (view.offer.text.clone(), view.offer.url.clone());
        match what {
            "show" => {
                let paths: Vec<_> = view
                    .got
                    .iter()
                    .take(100)
                    .map(|p| p.to_string_lossy())
                    .collect();
                if !paths.is_empty() {
                    asked.push(val("paths", paths.join("\n")));
                    self.request("launch", "apps:byo-explorer", &asked);
                }
            }
            "open" => {
                if let Some(url) = url.filter(|u| is_safe(u)) {
                    asked.push(val("url", url));
                    self.request("open", "apps:opener", &asked);
                }
            }
            _ => {
                if let Some(text) = url.or(text) {
                    let seat = get(props, "seat").unwrap_or_default();
                    let copied = &mut self.copied;
                    self.out.page(|page| copied.put(page, text, seat));
                }
            }
        }
    }
}

/// Who something is from. What a guest is called is only what its device says.
fn sender(peer: &Peer) -> String {
    let name = line(&peer.name, 60);
    match is_guest(peer) {
        true if name.is_empty() => tr!("Guest").into(),
        true => tr!("Guest ({name})", name),
        false if peer.own || peer.person_name.is_empty() => name,
        false => line(&peer.person_name, 60),
    }
}

/// What people are asked before something of others is received
fn question(view: &incoming::View) -> Alert {
    let (peer, offer) = (&view.peer, &view.offer);
    let who = match &*peer.person_name {
        name if !name.is_empty() && !is_guest(peer) => line(name, 60),
        _ => sender(peer),
    };
    let title = what(offer).accept(&who);
    let mut lines = Vec::new();
    if !offer.note.is_empty() {
        lines.push(quoted(&line(&offer.note, 300)));
    }
    if offer.items > 0 {
        if offer.top.len() > 1 {
            let names: Vec<String> = offer.top.iter().map(|t| line(&t.name, 40)).collect();
            lines.push(formats::names(&names, 5));
        }
        let size = formats::bytes(offer.bytes);
        lines.push(match offer.items {
            1 => size,
            items => trn!("{count} item, {size}", "{count} items, {size}", items, size),
        });
    } else if let Some(text) = offer.url.as_ref().or(offer.text.as_ref()) {
        lines.push(line(text, 200));
    }
    if !view.digits.is_empty() {
        lines.push(
            tr!("It isn’t one of your contacts. Only accept this if the other device shows the same number.")
                .to_owned(),
        );
    }
    if !peer.name.is_empty() && !peer.person_name.is_empty() {
        lines.push(tr!("Sent from “{device}”.", device = line(&peer.name, 60)));
    }
    let alert = Alert::new(&title)
        .text(&lines.join("\n"))
        .number(&view.digits)
        .button("accept", tr!("Accept"))
        .button("cancel", tr!("Decline"))
        .with("only-people", "true");
    match peer.person.is_empty() || is_guest(peer) {
        true => alert,
        false => alert.check(&tr!("Always accept from {name}", name = who)),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use byo::parser::parse;

    use super::*;
    use crate::send::Top;

    #[derive(Default)]
    struct Log {
        sent: Vec<(To, Vec<PathBuf>, Option<String>)>,
        acts: Vec<(Id, Act)>,
        around: Around,
    }

    #[derive(Clone, Default)]
    struct Fake(Rc<RefCell<Log>>);

    impl Work for Fake {
        fn send(
            &self,
            to: To,
            paths: Vec<PathBuf>,
            _: String,
            text: Option<String>,
            _: Option<String>,
        ) -> String {
            self.0.borrow_mut().sent.push((to, paths, text));
            "k1".into()
        }

        fn send_for(&self, to: To, paths: Vec<PathBuf>, about: String, is_quiet: bool) -> String {
            self.0
                .borrow_mut()
                .sent
                .push((to, paths, Some(format!("for {about} {is_quiet}"))));
            "k2".into()
        }

        fn act(&self, id: &Id, act: Act) {
            self.0.borrow_mut().acts.push((id.clone(), act));
        }

        fn set_around(&self, around: Around) {
            self.0.borrow_mut().around = around;
        }

        fn set_folder(&self, _: PathBuf) {}
    }

    struct Test {
        service: Service<Fake>,
        log: Fake,
        take: Box<dyn Fn() -> String>,
        now: Instant,
    }

    impl Test {
        fn new() -> Self {
            let (out, take) = byo_kit::out::test_out();
            let log = Fake::default();
            let mut test = Self {
                service: Service::new(out, log.clone()),
                log,
                take: Box::new(take),
                now: Instant::now(),
            };
            test.say(
                "+linked-device devices:phone name=Phone own state=online \
                 +linked-device devices:here name=Here own this state=online \
                 +linked-device devices:anas name=\"Ana’s laptop\" person=devices:ana state=offline \
                 +linked-person devices:ana name=Ana",
            );
            test
        }

        fn say(&mut self, commands: &str) -> String {
            let commands = parse(commands).unwrap();
            self.service.hear(Input::Commands(commands), self.now);
            (self.take)()
        }

        fn views(&mut self, sending: &[outgoing::View], receiving: &[incoming::View]) -> String {
            let input = Input::Views(sending.to_vec(), receiving.to_vec());
            self.service.hear(input, self.now);
            (self.take)()
        }
    }

    fn files(names: &[&str]) -> Offer {
        let top = names.iter().map(|n| Top {
            name: (*n).to_owned(),
            folder: false,
        });
        Offer {
            id: crate::door::new_id(),
            items: names.len() as u64,
            bytes: 2_000_000,
            top: top.collect(),
            ..Offer::default()
        }
    }

    fn from_ana(key: &str, offer: Offer) -> incoming::View {
        incoming::View {
            key: key.into(),
            peer: Peer {
                device: "anas".into(),
                name: "Ana’s laptop".into(),
                person: "ana".into(),
                person_name: "Ana".into(),
                ..Peer::default()
            },
            offer,
            answer: Answer::Waiting,
            digits: String::new(),
            is_connected: true,
            done: 0,
            total: 2_000_000,
            left_out: 0,
            got: Vec::new(),
        }
    }

    fn to_ana(phase: Phase, waits: Option<Waits>) -> outgoing::View {
        outgoing::View {
            id: "k1".into(),
            offer: files(&["Plan.pdf"]),
            to: To::Person("ana".into()),
            device: None,
            phase,
            is_paused: false,
            waits,
            is_quiet: false,
            digits: String::new(),
            problem: String::new(),
            left_out: 0,
            done: 0,
            total: 2_000_000,
        }
    }

    #[test]
    fn sending() {
        let mut test = Test::new();
        assert_eq!(test.log.0.borrow().around.online.len(), 1);
        let out = test.say("?send 1 transfer:files to=person:ana paths=\"/a b\\n/c\"");
        assert!(out.contains(".send 1 transfer=transfer:out-k1"), "{out}");
        let out = test.say("?send 2 transfer:files to=devices:phone text=Hi");
        assert!(out.contains("transfer="), "{out}");
        for wrong in [
            "to=person:eve text=a",
            "to=device:ana text=a",
            "to=person:ana",
            "to=person:ana paths=a",
        ] {
            let out = test.say(&format!("?send 3 transfer:files {wrong}"));
            assert!(out.contains("error="), "{wrong}: {out}");
        }
        let log = test.log.0.borrow();
        assert_eq!(log.sent.len(), 2);
        assert_eq!(log.sent[0].0, To::Person("ana".into()));
        assert_eq!(log.sent[0].1, [PathBuf::from("/a b"), "/c".into()]);
        assert_eq!(log.sent[1].0, To::Device("phone".into()));
    }

    #[test]
    fn tasks() {
        let mut test = Test::new();
        let out = test.views(&[to_ana(Phase::Sending, Some(Waits::Device))], &[]);
        assert!(
            out.contains("+transfer out-k1") && out.contains("state=waiting"),
            "{out}"
        );
        assert!(!out.contains("+task"), "{out}");
        test.now += Duration::from_secs(2);
        test.service.tick(test.now);
        let out = (test.take)();
        assert!(out.contains("Waiting for “Ana”, which is offline"), "{out}");
        test.say("!pause 1 transfer:task-out-k1");
        test.say(".cancel transfer:files transfer=transfer:out-k1");
        let id = Id::Out("k1".into());
        assert_eq!(
            test.log.0.borrow().acts,
            [(id.clone(), Act::Pause), (id, Act::Cancel)]
        );
        // Its settings don't allow it, which is something else than someone who has declined.
        let mut refused = to_ana(Phase::Refused, None);
        refused.problem = "denied".into();
        let out = test.views(&[refused.clone()], &[]);
        assert!(
            out.contains("“Ana” doesn’t allow this.") && out.contains("state=failed"),
            "{out}"
        );
        let out = test.say("!close 1 transfer:task-out-k1");
        assert!(out.contains("-task task-out-k1"), "{out}");
        let out = test.views(&[], &[]);
        assert!(out.contains("-transfer out-k1"), "{out}");
        // After a restart, nobody hears of what is over.
        let mut test = Test::new();
        let out = test.views(&[refused], &[]);
        assert!(!out.contains("+task"), "{out}");
    }

    #[test]
    fn questions() {
        let mut test = Test::new();
        let first = from_ana("a1", files(&["a\n.txt", "b"]));
        let second = from_ana("a2", files(&["c"]));
        let out = test.views(&[], &[first.clone(), second.clone()]);
        assert!(
            out.contains("+alert ask-a1") && out.contains("only-people"),
            "{out}"
        );
        // One after the other
        assert!(!out.contains("+alert ask-a2"), "{out}");
        let out = test.say("!press 1 transfer:ask-a1 button=accept checked");
        assert!(
            out.contains("-alert ask-a1") && out.contains("+alert ask-a2"),
            "{out}"
        );
        assert!(
            out.contains("to=person:ana") && out.contains("answer=always"),
            "{out}"
        );
        // Whatever isn't a yes is a no, and only once.
        test.say("!press 2 transfer:ask-a2 button=cancel checked");
        test.say("!press 3 transfer:ask-a2 button=accept");
        let acts = test.log.0.borrow().acts.clone();
        let expected = [
            (Id::In("a1".into()), Act::Accept),
            (Id::In("a2".into()), Act::Refuse),
        ];
        assert_eq!(acts, expected);
        // Programs can't accept anything.
        test.say(".accept transfer:files transfer=in-a1");
        assert_eq!(test.log.0.borrow().acts.len(), 2);
    }

    #[test]
    fn received() {
        let mut test = Test::new();
        test.views(&[], &[]);
        let done = |key: &str, offer: Offer| incoming::View {
            answer: Answer::Finished,
            got: vec!["/home/x/Downloads/a.txt".into()],
            ..from_ana(key, offer)
        };
        let link = |url: &str| Offer {
            url: Some(url.into()),
            ..Offer::default()
        };
        let out = test.views(
            &[],
            &[
                done("f", files(&["a.txt"])),
                done("l", link("https://x.org")),
                done("s", link("smb://x.org/a")),
            ],
        );
        assert!(out.contains("“a.txt” is in “Downloads”."), "{out}");
        assert!(out.contains("open-l") && !out.contains("open-s"), "{out}");
        assert!(!out.contains("?open"), "{out}");
        let out = test.say("!activate 1 transfer:open-l !activate 2 transfer:open-s");
        assert!(
            out.contains("url=\"https://x.org\"") || out.contains("url=https://x.org"),
            "{out}"
        );
        assert!(!out.contains("smb:"), "{out}");
        let out = test.say("!activate 3 transfer:note-f");
        assert!(
            out.contains("?launch") && out.contains("Downloads/a.txt"),
            "{out}"
        );
    }

    #[test]
    fn costs() {
        let mut test = Test::new();
        test.say("+network hardware:a kind=wifi state=connected metered");
        assert!(test.log.0.borrow().around.is_metered);
        test.say("+network hardware:b kind=wired state=connected");
        assert!(!test.log.0.borrow().around.is_metered);
    }

    #[test]
    fn someone_nearby() {
        let mut test = Test::new();
        test.say(
            "+link-account devices:account state=ready near=near-me \
             +nearby-device devices:near-phone name=\"Ben’s phone\" receiving \
             +nearby-device devices:near-other name=Other",
        );
        let around = test.log.0.borrow().around.clone();
        assert_eq!(around.near, "near-me");
        assert!(
            around.online.contains_key("near-phone") && !around.online.contains_key("near-other")
        );
        let out = test.say("?send 1 transfer:files to=devices:near-phone text=Hi");
        assert!(out.contains("transfer="), "{out}");
        let mut view = to_ana(Phase::Sending, Some(Waits::Answer));
        (view.to, view.digits) = (To::Device("near-phone".into()), "123 456".into());
        let out = test.views(&[view.clone()], &[]);
        assert!(
            out.contains("+alert near-k1") && out.contains("content=\"123 456\""),
            "{out}"
        );
        view.waits = None;
        let out = test.views(&[view], &[]);
        assert!(out.contains("-alert near-k1"), "{out}");
        let mut incoming = from_ana("a1", files(&["a"]));
        incoming.peer = Peer {
            device: "near-phone".into(),
            name: "Ben’s phone".into(),
            ..Peer::default()
        };
        incoming.digits = "654 321".into();
        let out = test.views(&[], &[incoming]);
        assert!(
            out.contains("content=\"654 321\"") && !out.contains("Always accept"),
            "{out}"
        );
    }

    #[test]
    fn guests() {
        let mut test = Test::new();
        let mut incoming = from_ana("a1", files(&["a"]));
        // Even if there was a person, this doesn't count for them.
        incoming.peer.group = "guest".into();
        incoming.peer.device = "near-phone".into();
        let out = test.views(&[], &[incoming.clone()]);
        assert!(
            out.contains("from Guest (Ana’s laptop)?") && !out.contains("Always accept"),
            "{out}"
        );
        assert!(!out.contains("Only accept it if"), "{out}");
        let out = test.say("!press 1 transfer:ask-a1 button=accept checked");
        assert!(!out.contains("answer=always"), "{out}");
        assert_eq!(
            test.log.0.borrow().acts,
            [(Id::In("a1".into()), Act::Accept)]
        );
        (incoming.key, incoming.peer.name) = ("a2".into(), String::new());
        let out = test.views(&[], &[incoming]);
        assert!(out.contains("from Guest?"), "{out}");
    }

    /// Files of messages. Only what may ask for `send-for` and `accept` can have some.
    #[test]
    fn for_a_program() {
        let mut test = Test::new();
        let out = test.say("?send-for 1 transfer:files to=\"device:phone\nperson:ana\ndevice:phone\" paths=/a for=\"dana-7/0\" quiet");
        assert!(out.contains("transfer:out-k2"), "{out}");
        assert_eq!(test.log.0.borrow().sent.len(), 2);
        assert_eq!(
            test.log.0.borrow().sent[1].2.as_deref(),
            Some("for dana-7/0 true")
        );
        // From anyone else, it is like all others.
        test.say("?send 2 transfer:files to=person:ana paths=/a for=\"dana-7/0\" quiet");
        assert_eq!(test.log.0.borrow().sent[2].2, None);
        for wrong in ["paths=/a", "paths=/a for=\"a b\"", "text=a for=a"] {
            let out = test.say(&format!("?send-for 3 transfer:files to=person:ana {wrong}"));
            assert!(out.contains("error=for"), "{wrong}: {out}");
        }
        let mut quiet = to_ana(Phase::Failed, None);
        quiet.is_quiet = true;
        quiet.offer.about = "dana-7/0".into();
        let out = test.views(&[quiet], &[]);
        assert!(
            out.contains("+transfer out-k1") && out.contains("dana-7/0") && !out.contains("+task"),
            "{out}"
        );

        let mut one = from_ana("a1", files(&["a.png"]));
        one.offer.about = "dana-7/0".into();
        let other = from_ana("a2", files(&["b.png"]));
        let out = test.views(&[], &[one.clone(), other]);
        assert!(
            !out.contains("ask-a1") && out.contains("+alert ask-a2"),
            "{out}"
        );
        let out = test.say("?accept 4 transfer:files transfer=transfer:in-a1");
        assert!(out.contains(".accept 4") && !out.contains("error"), "{out}");
        // This one is only for people.
        test.say(".accept transfer:files transfer=transfer:in-a2");
        assert!(
            test.say("?accept 5 transfer:files transfer=transfer:in-a2")
                .contains("error=unknown")
        );
        assert_eq!(
            test.log.0.borrow().acts,
            [(Id::In("a1".into()), Act::Accept)]
        );
        one.answer = Answer::Finished;
        one.got = vec!["/home/x/Downloads/a.png".into()];
        let out = test.views(&[], &[one]);
        assert!(
            out.contains("Downloads/a.png") && !out.contains("+notification"),
            "{out}"
        );
    }
}

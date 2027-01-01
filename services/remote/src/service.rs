//! Which computers there are, how it is with them, and the apps of theirs that are open here. All of it happens in one
//! thread; what takes long is in others, and comes back as an [`Input`].

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer};
use byo_kit::objects::{is, text};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_kit::{here, tr, tr_later};
use byo_peers::Backoff;
use byo_remote_helper::{encode, is_token};

use crate::connection::{Change, Connection, Helper, Line, backoff};
use crate::entries::{self, App, Entries};
use crate::hosts::{self, Added, Computer, Device, Store};
use crate::install::{Agreed, Outcome};
use crate::keys::{Files, SHELL, host_of};
use crate::peers::device_of;
use crate::source::Source;
use crate::ssh::{self, Prompt, Why};
use crate::tasks::{Done, Task};
use crate::terminals::{self, Terminals};
use crate::work::{Ask, Step, Stop};
use crate::{door, place};

const APP: &str = "org.byo.RemoteApps";

/// What asks people in all other cases
const OPENER: &str = "apps:opener";

/// How often to see whether there are other computers in `~/.ssh/config`
const LOOK: Duration = Duration::from_secs(10);

/// How long `byo-apps` may take to see a new file
const PATIENCE: Duration = Duration::from_secs(15);

/// What is over sooner than that has no `task`.
const MOMENT: Duration = Duration::from_secs(1);

/// How much of what programs have written is in an answer, and how many lines an alert has
const LONGEST_LOG: usize = 16 * 1024;
const LINES: usize = 12;

/// So many apps may wait to be ended when there is a connection again.
const MOST_STOPS: usize = 64;

/// Where one of our own programs hears us
pub type Door = Box<dyn Write + Send>;

pub enum Input {
    Commands(Vec<Command>),
    /// About an attempt to connect to a computer
    Change(String, u64, Change),
    Done(String, Done),
    /// How far it is with the helper for a computer
    Step(String, Step),
    /// One of our own programs, see `door.rs`
    Came(usize, Door),
    Said(usize, Vec<String>),
    Left(usize),
    /// A linked device has told us its key and who we are there, or why not. The number is that of the request.
    Reached(String, u64, Result<String, Why>),
    /// Someone has to confirm this device before that.
    Asking(String),
    End,
}

pub type Connect = Box<dyn Fn(&Computer, u64, bool) -> Option<Connection>>;
pub type Run = Box<dyn Fn(String, Line, Task)>;
pub type Reach = Box<dyn Fn(&Computer, u64)>;

/// What is only for linked devices
pub struct Links {
    /// Only ask for the key, without connecting. The answer is an [`Input::Reached`].
    pub reach: Reach,
    /// The program that leads to a device
    pub pipe: PathBuf,
    pub files: Files,
    pub terminals: Terminals,
}

/// What can't be done in tests
pub struct Outside {
    /// The number is that of the attempt. The other one says whether someone asked for it.
    pub connect: Connect,
    pub run: Run,
    pub home: PathBuf,
    pub links: Links,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Off,
    Connecting,
    Connected,
    /// There was a connection, and people haven't ended it.
    Lost,
    /// It couldn't be made.
    Failed,
}

struct Host {
    computer: Computer,
    state: State,
    connection: Option<Connection>,
    attempt: u64,
    by_hand: bool,
    line: Option<Line>,
    latency: Option<u32>,
    helper: Helper,
    note: String,
    backoff: Backoff,
    /// Since when it is connected
    since: Option<Instant>,
    next_try: Option<Instant>,
    /// It is a linked device that isn't there. Once it is, there is another attempt.
    is_waiting: bool,
    /// Nothing has come from it for a while.
    is_silent: bool,
    /// Apps that are still to be ended there
    stops: Vec<String>,
    /// What others were told last
    said: Vec<Prop>,
}

/// A request for an app of a computer that hasn't said yet which ones it has
struct Wish {
    computer: String,
    seq: u64,
    props: Vec<Prop>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Shown {
    Waiting,
    On,
    Lost,
    Gone,
}

/// An app of another computer that is open here
struct Session {
    door: Door,
    client: String,
    computer: String,
    app: String,
    /// It goes on there while the connection is lost.
    can_wait: bool,
    state: Shown,
    /// Open it again once it has ended here.
    again: bool,
    said: Vec<Prop>,
}

enum Question {
    /// `ssh` waits for the answer at this door.
    Ssh(usize, Door, Prompt),
    /// `ssh` only says something, until it ends this itself. The computer that it is about
    /// The message stays for as long as the program that ssh started for it, so its door is kept open.
    Say(usize, #[expect(dead_code)] Door, String),
    Link(usize, String),
    /// There is no connection. Whether to try again
    Failed(String),
    /// Something is needed for the helper of this computer.
    Install(String),
    /// Whether to install the helper there, as an app couldn't be opened without the right one
    Helper(String),
    /// The helper couldn't be installed. What programs have written about it
    Log(String),
    /// It only says something.
    Note,
}

/// The helper is on its way to a computer.
struct Installing {
    /// The request to answer. There is none if we have offered it ourselves.
    seq: Option<u64>,
    agreed: Agreed,
    stop: Stop,
    step: Step,
    since: Instant,
    /// Someone has to answer something first.
    is_asking: bool,
    /// What the `task` has, if there is one
    task: Option<Vec<Prop>>,
}

/// An app that opens as soon as `byo-apps` knows it
struct Opening {
    app_id: String,
    paths: Vec<String>,
    since: Instant,
}

pub struct Service {
    out: SharedOut,
    source: Arc<Source>,
    store: Store,
    /// There was nothing in the configuration of SSH when we have last looked.
    has_no_config: bool,
    entries: Entries,
    outside: Outside,
    hosts: BTreeMap<String, Host>,
    sessions: BTreeMap<usize, Session>,
    /// Doors where nobody has said yet who it is
    doors: BTreeMap<usize, Door>,
    questions: BTreeMap<u64, Question>,
    /// By the computers. The second ones have a `task` that says why it didn't work, until someone has seen that.
    installs: BTreeMap<String, Installing>,
    failures: BTreeMap<String, (String, String)>,
    opening: Vec<Opening>,
    /// Apps that nobody knows before there is a connection
    wishes: Vec<Wish>,
    /// What `byo-apps` and `byo-devices` know
    tree: ObjectTree,
    /// Those of `byo-devices` that could be here
    devices: Vec<Device>,
    said: Vec<Prop>,
    next: u64,
    attempts: u64,
    looked: Instant,
}

/// The object of a computer
fn object_of(id: &str) -> String {
    format!("c-{id}")
}

/// The `task` for its helper
fn task_of(id: &str) -> String {
    format!("helper-{id}")
}

/// Whether an icon has a name that we have a picture of, so nobody has to get it from there
fn is_known_icon(name: &str) -> bool {
    name.starts_with("org.byo.")
}

impl Service {
    pub fn new(
        out: SharedOut,
        source: Arc<Source>,
        store: Store,
        entries: Entries,
        outside: Outside,
    ) -> Self {
        byo_kit::formats::observe(&out);
        out.batch(|em| {
            em.observe_many(&["application", "linked-device"])?;
            em.upsert("remote", "all", &[] as &[Prop])
        });
        let mut new = Self {
            out,
            source,
            store,
            has_no_config: false,
            entries,
            outside,
            hosts: BTreeMap::new(),
            sessions: BTreeMap::new(),
            doors: BTreeMap::new(),
            questions: BTreeMap::new(),
            installs: BTreeMap::new(),
            failures: BTreeMap::new(),
            opening: Vec::new(),
            wishes: Vec::new(),
            tree: ObjectTree::new(),
            devices: Vec::new(),
            said: Vec::new(),
            next: 0,
            attempts: 0,
            looked: Instant::now(),
        };
        new.look();
        new
    }

    pub fn hear(&mut self, input: Input, now: Instant) {
        match input {
            Input::Commands(commands) => {
                if byo_kit::formats::is_new(&commands) {
                    let all: Vec<String> = self.hosts.keys().cloned().collect();
                    all.iter().for_each(|id| self.show(id));
                }
                for command in commands {
                    self.command(command, now);
                }
            }
            Input::Change(id, attempt, change) => self.change(&id, attempt, change, now),
            Input::Done(id, done) => self.done(&id, done, now),
            Input::Step(id, step) => self.step(&id, step, now),
            Input::Came(number, door) => drop(self.doors.insert(number, door)),
            Input::Said(number, words) => self.said(number, &words),
            Input::Left(number) => self.left(number, now),
            Input::Reached(id, seq, result) => self.reached(&id, seq, result),
            Input::Asking(id) => self.asking(&id, true),
            Input::End => {}
        }
    }

    pub fn tick(&mut self, now: Instant) {
        if now.duration_since(self.looked) > LOOK {
            self.looked = now;
            self.look();
        }
        let is_due = |h: &&Host| h.next_try.is_some_and(|t| t <= now);
        let due = self.hosts.values().filter(is_due);
        let due: Vec<String> = due.map(|h| h.computer.id.clone()).collect();
        for id in due {
            self.connect(&id, false);
        }
        // Of those that aren't in the list any more
        let gone = self.wishes.iter().map(|w| w.computer.clone());
        let gone: Vec<String> = gone.filter(|id| !self.hosts.contains_key(id)).collect();
        for id in gone {
            self.grant(&id, now);
        }
        let installs: Vec<String> = self.installs.keys().cloned().collect();
        for id in installs {
            self.show_task(&id, now);
        }
        let is_late = |o: &Opening| now.duration_since(o.since) > PATIENCE;
        let late: Vec<_> = self.opening.extract_if(.., |o| is_late(o)).collect();
        for opening in late {
            let name = self.app_name(&opening.app_id);
            let alert = Alert::new(&tr!("Can’t open “{name}”", name));
            self.ask(
                alert.text(tr!("The app wasn’t added to this computer in time.")),
                Question::Note,
            );
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    // -- Computers ----------------------------------------------------------------------

    /// Take over which computers there are.
    fn look(&mut self) {
        let config = hosts::of_config(&self.outside.home);
        // Someone may be writing it right now. If they are really gone, that is also so the next time.
        if config.is_empty() && !std::mem::replace(&mut self.has_no_config, true) {
            return;
        }
        self.has_no_config = config.is_empty();
        let all = self.store.all(&config, &self.devices);
        let is_same =
            |a: &Computer, b: &Computer| (&a.id, &a.address, a.port) == (&b.id, &b.address, b.port);
        let is_gone = |h: &Host| !all.iter().any(|c| is_same(c, &h.computer));
        let gone = self.hosts.values().filter(|h| is_gone(h));
        let gone: Vec<String> = gone.map(|h| h.computer.id.clone()).collect();
        for id in gone {
            self.stop_install(&id);
            self.source.disconnect(&id);
            self.hosts.remove(&id);
            self.page(|page| page.remove("remote-computer", &object_of(&id)));
        }
        self.write_terminals(&all, &config);
        for computer in all {
            let id = computer.id.clone();
            match self.hosts.get_mut(&id) {
                Some(host) => host.computer = computer,
                None => {
                    let host = Host {
                        computer,
                        state: State::Off,
                        connection: None,
                        attempt: 0,
                        by_hand: false,
                        line: None,
                        latency: None,
                        helper: Helper::Unknown,
                        note: String::new(),
                        backoff: backoff(),
                        since: None,
                        next_try: None,
                        is_waiting: false,
                        is_silent: false,
                        stops: Vec::new(),
                        said: Vec::new(),
                    };
                    self.hosts.insert(id.clone(), host);
                }
            }
            self.show(&id);
        }
    }

    /// Have what `ssh` in a terminal needs to know about linked devices.
    fn write_terminals(&mut self, all: &[Computer], config: &[String]) {
        let links = &self.outside.links;
        let has_linked = all.iter().any(|c| c.device.is_some());
        if has_linked || links.terminals.file().exists() {
            let text = terminals::hosts(all, &self.store, config, &links.pipe, &links.files);
            if let Err(e) = links.terminals.write(&text) {
                tracing::error!("can't write {}: {e}", links.terminals.file().display());
            }
        }
        let mut props = Vec::new();
        props.extend(has_linked.then(|| flag("linked")));
        props.extend(links.terminals.is_on().then(|| flag("ssh-config")));
        if props != self.said {
            self.out.batch(|em| em.upsert("remote", "all", &props));
            self.said = props;
        }
    }

    /// Take over what `byo-devices` knows.
    fn look_at_devices(&mut self) {
        let mut devices = Vec::new();
        let mut online = Vec::new();
        for object in self.tree.objects_of_type("linked-device") {
            let Some(id) = device_of(&object.id) else {
                continue;
            };
            let is_known = self.store.known.iter().any(|k| k.device == id);
            let mut services = text(object, "services").split([',', ' ', '\n']);
            // One that we know may not say so while it is away.
            if is(object, "this") || !(is_known || services.any(|s| s == SHELL)) {
                continue;
            }
            let name = byo_kit::out::clean(text(object, "name"), 60).replace('\n', " ");
            devices.push(Device {
                id: id.to_owned(),
                name,
                is_own: is(object, "own"),
            });
            if text(object, "state") == "online" {
                online.push(id.to_owned());
            }
        }
        devices.sort_by(|a, b| a.id.cmp(&b.id));
        if devices != self.devices {
            self.devices = devices;
            self.look();
        }
        let is_back = |h: &&Host| {
            let device = h.computer.device.as_ref();
            h.is_waiting && device.is_some_and(|d| online.contains(d))
        };
        let back = self.hosts.values().filter(is_back);
        let back: Vec<String> = back.map(|h| h.computer.id.clone()).collect();
        for id in back {
            self.connect(&id, false);
        }
    }

    /// Whether we know that a linked device can't be reached now
    fn is_away(&self, id: &str) -> bool {
        let device = self
            .hosts
            .get(id)
            .and_then(|h| h.computer.device.as_deref());
        let Some(device) = device else {
            return false;
        };
        let all = self.tree.objects_of_type("linked-device").into_iter();
        let mut its = all.filter(|o| device_of(&o.id) == Some(device));
        its.all(|o| text(o, "state") != "online")
    }

    /// Tell others how it is with a computer, if that is new.
    fn show(&mut self, id: &str) {
        let installing = self.installs.get(id).map(|i| match i.is_asking {
            true => tr!("Waiting for your answer…").to_owned(),
            false => i.step.text(),
        });
        let Some(host) = self.hosts.get_mut(id) else {
            return;
        };
        let state = match host.state {
            State::Off => "off",
            State::Connecting => "connecting",
            State::Connected => "connected",
            State::Lost => "lost",
            State::Failed => "failed",
        };
        let mut props = vec![
            val("computer", id),
            val("name", &*host.computer.name),
            val("state", state),
        ];
        match &host.computer.device {
            Some(device) => props.push(val("device", &**device)),
            None => props.push(val("address", &*host.computer.address)),
        }
        props.extend(host.computer.port.map(|p| val("port", p.to_string())));
        props.extend(host.computer.is_added.then(|| flag("added")));
        let is_trying = host.state != State::Connected
            && (host.connection.is_some() || host.next_try.is_some() || host.is_waiting);
        props.extend(is_trying.then(|| flag("trying")));
        if !host.note.is_empty() {
            props.push(val("note", here!().of(&host.note)));
            props.extend((host.note == CONFIRMING).then(|| flag("asking")));
        }
        if host.state == State::Connected {
            props.extend(host.latency.map(|l| val("latency", l.to_string())));
            props.extend(host.is_silent.then(|| flag("silent")));
            props.push(val(
                "home",
                place::of(id, host.line.as_ref().map_or("/", |l| &l.home)),
            ));
            props.extend(
                host.line
                    .as_ref()
                    .and_then(|l| l.sftp.as_ref())
                    .map(|_| flag("files")),
            );
        }
        let helper = match &host.helper {
            Helper::Unknown => "unknown",
            Helper::Missing => "missing",
            Helper::Old => "old",
            Helper::There(listed) => {
                props.push(val("others", listed.others.to_string()));
                "installed"
            }
        };
        props.push(val("helper", helper));
        props.extend(installing.map(|i| val("installing", i)));
        if host.said != props {
            self.out
                .batch(|em| em.upsert("remote-computer", &object_of(id), &props));
            host.said = props;
        }
        let sessions = self.sessions.iter().filter(|(_, s)| s.computer == id);
        let sessions: Vec<usize> = sessions.map(|(number, _)| *number).collect();
        for number in sessions {
            self.show_session(number);
        }
    }

    fn connect(&mut self, id: &str, by_hand: bool) {
        self.attempts += 1;
        let Some(host) = self.hosts.get_mut(id) else {
            return;
        };
        let is_enough = host.connection.is_some() && (host.by_hand || !by_hand);
        let is_there = host.state == State::Connected || is_enough;
        // Whoever sees that nothing comes any more doesn't have to wait until `ssh` gives up.
        if is_there && !(by_hand && host.is_silent) {
            return;
        }
        if host.state == State::Connected {
            host.state = State::Lost;
            host.line = None;
            host.latency = None;
            self.source.lose(id);
        }
        host.is_silent = false;
        host.is_waiting = false;
        host.attempt = self.attempts;
        host.by_hand = by_hand;
        host.since = None;
        host.next_try = None;
        host.note.clear();
        if host.state != State::Lost {
            host.state = State::Connecting;
        }
        // The one before ends with this.
        host.connection = (self.outside.connect)(&host.computer, self.attempts, by_hand);
        self.show(id);
    }

    fn disconnect(&mut self, id: &str) {
        self.stop_install(id);
        let Some(host) = self.hosts.get_mut(id) else {
            return;
        };
        host.connection = None;
        // What it still says doesn't count.
        host.attempt = 0;
        host.state = State::Off;
        host.next_try = None;
        host.is_waiting = false;
        host.is_silent = false;
        host.line = None;
        host.latency = None;
        host.note.clear();
        self.source.disconnect(id);
        self.show(id);
    }

    fn change(&mut self, id: &str, attempt: u64, change: Change, now: Instant) {
        let is_away = self.is_away(id);
        let Some(host) = self.hosts.get_mut(id).filter(|h| h.attempt == attempt) else {
            return;
        };
        match change {
            Change::Up(line) => {
                host.state = State::Connected;
                host.since = Some(now);
                host.latency = None;
                host.is_silent = false;
                host.note.clear();
                host.line = Some(line.clone());
                if let Some(sftp) = &line.sftp {
                    self.source
                        .connect(id, &host.computer.name, &line.home, sftp.clone(), None);
                }
                for token in std::mem::take(&mut host.stops) {
                    (self.outside.run)(id.to_owned(), line.clone(), Task::Stop(token));
                }
                for session in self.sessions.values_mut() {
                    if session.computer == id
                        && matches!(session.state, Shown::Waiting | Shown::Lost)
                    {
                        session.go(&line);
                    }
                }
            }
            Change::Asking => host.note = CONFIRMING.into(),
            Change::Known(user) => {
                host.note.clear();
                let device = host.computer.device.clone();
                return self.set_user(device.as_deref(), &user);
            }
            Change::Silent => {
                if host.state != State::Connected {
                    return;
                }
                host.is_silent = true;
                host.note = Why::Silent.text(&host.computer.name, &host.computer.address);
            }
            Change::Latency(new) => {
                self.source.set_latency(id, new);
                let was_silent = std::mem::take(&mut host.is_silent);
                if was_silent {
                    host.note.clear();
                }
                // Small changes tell nobody anything.
                let is_new = was_silent
                    || host
                        .latency
                        .is_none_or(|old| old.abs_diff(new) > 5 + old / 4);
                if !is_new {
                    return;
                }
                host.latency = Some(new);
            }
            Change::Apps(helper) => host.helper = helper,
            Change::Down(why) => {
                let was_there = matches!(host.state, State::Connected | State::Lost);
                let lasted = host.since.take();
                let lasted = lasted.map_or(Duration::ZERO, |s| now.saturating_duration_since(s));
                host.connection = None;
                host.attempt = 0;
                host.line = None;
                host.latency = None;
                host.is_silent = false;
                let name = &host.computer.name;
                host.note = match (was_there, why) {
                    // Nobody is asked for a password without having done anything.
                    (true, Why::Rejected | Why::NotTrusted) if !host.by_hand => {
                        tr!("Reconnect to sign in again.").into()
                    }
                    _ if was_there && why.can_pass() && is_away => {
                        tr!("Waiting for “{name}” to be online", name)
                    }
                    _ if was_there && why.can_pass() => String::new(),
                    _ => why.text(name, &host.computer.address),
                };
                host.state = if was_there {
                    State::Lost
                } else {
                    State::Failed
                };
                if was_there && why.can_pass() && is_away {
                    host.is_waiting = true;
                    host.backoff.reset();
                } else if was_there && why.can_pass() {
                    host.next_try = Some(now + host.backoff.ended(lasted));
                }
                self.source.lose(id);
                let is_waited_for = |s: &Session| s.computer == id && s.state == Shown::Waiting;
                let is_asked = !was_there || host.by_hand;
                if is_asked && self.sessions.values().any(is_waited_for) {
                    let (title, text) = (tr!("Can’t connect to “{name}”", name), host.note.clone());
                    let text = if text == title {
                        String::new()
                    } else {
                        with_period(&text)
                    };
                    let alert = Alert::new(&title)
                        .text(&text)
                        .button("again", tr!("Try Again"))
                        .cancel();
                    self.ask(alert, Question::Failed(id.to_owned()));
                }
            }
        }
        self.show(id);
        self.grant(id, now);
    }

    /// Who we are on a linked device
    fn set_user(&mut self, device: Option<&str>, user: &str) {
        let Some(device) = device else {
            return;
        };
        if let Err(e) = self.store.set_user(device, user) {
            tracing::error!("can't save the list of computers: {e}");
        }
        self.look();
    }

    /// Whether someone is asked, without a connection that would say so itself
    fn asking(&mut self, id: &str, is_asking: bool) {
        let Some(host) = self.hosts.get_mut(id).filter(|h| h.connection.is_none()) else {
            return;
        };
        if is_asking {
            host.note = CONFIRMING.into();
        } else if host.note == CONFIRMING {
            host.note.clear();
        }
        self.show(id);
    }

    fn reached(&mut self, id: &str, seq: u64, result: Result<String, Why>) {
        self.asking(id, false);
        let Some(computer) = self.hosts.get(id).map(|h| h.computer.clone()) else {
            return self
                .out
                .batch(|em| em.response("reach", seq, &[val("error", "gone")]));
        };
        let answer = match (result, &computer.device) {
            (Ok(user), Some(device)) => {
                self.set_user(Some(device), &user);
                let file = self.outside.links.terminals.file();
                vec![
                    val("config", file.to_string_lossy()),
                    val("host", host_of(device)),
                ]
            }
            (Ok(_), None) => vec![val("error", "unsupported")],
            (Err(why), _) => {
                let mut props = failed(&why.text(&computer.name, &computer.address));
                props.extend(why.can_pass().then(|| flag("again")));
                props
            }
        };
        self.out.batch(|em| em.response("reach", seq, &answer));
    }

    fn done(&mut self, id: &str, done: Done, now: Instant) {
        match done {
            Done::Nothing => {}
            Done::Apps(helper) => {
                self.set_helper(id, helper);
                self.grant(id, now);
            }
            Done::Installed(outcome) => self.installed(id, outcome),
            Done::Icon(app) => {
                let all = self.entries.of(id);
                if let Some(entry) = all.iter().find(|e| e.app.id == app.id) {
                    self.put(id, &app, entry.is_kept);
                }
            }
            Done::Opener(path, Some(app)) => self.open(id, &app, vec![place::of(id, &path)], now),
            Done::Opener(path, None) => {
                let name = place::above(&path).map_or(&*path, |(_, name)| name);
                let computer = self.name_of(id);
                let alert = Alert::new(&tr!("Can’t open “{name}”", name));
                let text = tr!(
                    "No app on “{computer}” that works with BYO/OS can open this file.",
                    computer
                );
                self.ask(alert.text(&text), Question::Note);
            }
        }
    }

    fn set_helper(&mut self, id: &str, helper: Helper) {
        if let Some(host) = self.hosts.get_mut(id) {
            host.helper = helper;
            self.show(id);
        }
    }

    // -- The helper ------------------------------------------------------------------------

    /// Put it on a computer. Returns whether there is a connection for that.
    fn install(&mut self, id: &str, seq: Option<u64>, now: Instant) -> bool {
        let (agreed, stop) = (Agreed::default(), Stop::default());
        let task = Task::Install {
            agreed,
            stop: stop.clone(),
        };
        if !self.run(id, task) {
            return false;
        }
        self.forget_failure(id);
        let new = Installing {
            seq,
            agreed,
            stop,
            step: Step::Looking,
            since: now,
            is_asking: false,
            task: None,
        };
        self.installs.insert(id.to_owned(), new);
        self.show(id);
        true
    }

    fn step(&mut self, id: &str, step: Step, now: Instant) {
        if let Some(install) = self.installs.get_mut(id) {
            install.step = step;
            self.show_task(id, now);
            self.show(id);
        }
    }

    /// Have a `task` for it, if it takes long enough.
    fn show_task(&mut self, id: &str, now: Instant) {
        let title = tr!("Installing the helper on “{name}”", name = self.name_of(id));
        let Some(install) = self.installs.get_mut(id) else {
            return;
        };
        let is_long = install.step.is_long() || now.duration_since(install.since) >= MOMENT;
        if install.is_asking || (install.task.is_none() && !is_long) {
            return;
        }
        let mut props = vec![
            val("title", title),
            val("status", install.step.text()),
            val("app-id", APP),
            val("can", "cancel"),
        ];
        if let Step::Copying(done, total) = install.step {
            props.push(val("done", done.to_string()));
            props.push(val("total", total.to_string()));
            props.push(val("unit", "bytes"));
        }
        if install.task.as_ref() != Some(&props) {
            self.out.batch(|em| em.upsert("task", &task_of(id), &props));
            install.task = Some(props);
        }
    }

    fn stop_install(&mut self, id: &str) {
        let Some(install) = self.installs.get(id) else {
            return;
        };
        // Otherwise it ends in its thread, and we hear of that.
        install.stop.set();
        if install.is_asking {
            let is_its = |q: &Question| matches!(q, Question::Install(i) if i == id);
            let its = self.questions.extract_if(.., |_, q| is_its(q));
            let its: Vec<u64> = its.map(|(number, _)| number).collect();
            for number in its {
                self.page(|page| page.remove("alert", &format!("q{number}")));
            }
            self.installed(id, Outcome::Stopped);
        }
    }

    fn installed(&mut self, id: &str, outcome: Outcome) {
        let Some(mut install) = self.installs.remove(id) else {
            return;
        };
        let had_task = install.task.take().is_some();
        let failure = match outcome {
            Outcome::Ask(ask) if !install.stop.is_set() => {
                if had_task {
                    self.out.batch(|em| em.destroy("task", &task_of(id)));
                }
                match ask {
                    Ask::AddTarget(_) => install.agreed.to_add = true,
                    Ask::BuildThere(_) => install.agreed.to_build_there = true,
                }
                install.is_asking = true;
                self.installs.insert(id.to_owned(), install);
                self.show(id);
                return self.ask_for_install(id, &ask);
            }
            Outcome::Ask(_) | Outcome::Stopped => None,
            Outcome::Done(helper) => {
                if let Some(host) = self.hosts.get_mut(id) {
                    host.helper = helper;
                }
                if had_task {
                    self.out.batch(|em| em.destroy("task", &task_of(id)));
                }
                self.show(id);
                return self.answer_install(install.seq, &[]);
            }
            Outcome::Failed(why, log) => Some((why, log)),
        };
        self.show(id);
        let Some((why, log)) = failure else {
            if had_task {
                self.out.batch(|em| em.destroy("task", &task_of(id)));
            }
            // Whoever has stopped it knows that.
            return self.answer_install(install.seq, &[val("error", "cancelled")]);
        };
        let log = last(&log, LONGEST_LOG);
        let mut props = failed(&why);
        if !log.is_empty() {
            props.push(val("details", log));
        }
        self.answer_install(install.seq, &props);
        if install.seq.is_none() {
            if had_task {
                self.out.batch(|em| em.destroy("task", &task_of(id)));
            }
            self.tell_not_installed(id, &why, log);
        } else if had_task {
            // The app that has asked may be closed by now.
            let state = [
                val("state", "failed"),
                val("status", &*why),
                val("can", ""),
                flag("default"),
            ];
            self.out.batch(|em| em.patch("task", &task_of(id), &state));
            self.failures.insert(id.to_owned(), (why, log.to_owned()));
        }
    }

    fn answer_install(&self, seq: Option<u64>, props: &[Prop]) {
        if let Some(seq) = seq {
            self.out.batch(|em| em.response("install", seq, props));
        }
    }

    fn ask_for_install(&mut self, id: &str, ask: &Ask) {
        let name = self.name_of(id);
        let alert = match ask {
            Ask::AddTarget(target) => {
                let text = tr!(
                    "The helper for “{name}” can be built on this computer. For that, rustup downloads the Rust target \
                     {target} from the Rust project.",
                    name,
                    target = target.triple
                );
                let title = tr!(
                    "Download what Rust needs to build for {system}?",
                    system = target.shown()
                );
                Alert::new(&title)
                    .text(&text)
                    .button("yes", tr!("Download"))
            }
            Ask::BuildThere(why) => {
                let text = tr!(
                    "{why} Rust is installed on “{name}”, so it can be built there. Its source code is copied to that \
                     computer, and removed afterwards.",
                    why,
                    name
                );
                Alert::new(&tr!("Build the helper on “{name}”?", name))
                    .text(&text)
                    // Translators: The verb, on a button: build a program from its source code
                    .button("yes", tr!("Build"))
            }
        };
        self.ask(alert.cancel(), Question::Install(id.to_owned()));
    }

    /// Someone has answered that.
    fn go_on_installing(&mut self, id: &str, may: bool, now: Instant) {
        let Some(install) = self.installs.get_mut(id) else {
            return;
        };
        install.is_asking = false;
        if !may {
            return self.installed(id, Outcome::Stopped);
        }
        (install.step, install.since) = (Step::Looking, now);
        let task = Task::Install {
            agreed: install.agreed,
            stop: install.stop.clone(),
        };
        match self.run(id, task) {
            true => self.show(id),
            false => {
                let why = tr!("The connection was lost.").to_owned();
                self.installed(id, Outcome::Failed(why, String::new()));
            }
        }
    }

    fn tell_not_installed(&mut self, id: &str, why: &str, log: &str) {
        let title = tr!(
            "Can’t install the helper on “{name}”",
            name = self.name_of(id)
        );
        let mut alert = Alert::new(&title).text(why);
        if !log.is_empty() {
            alert = alert
                .button("ok", tr!("OK"))
                .button("more", tr!("More Info"))
                .with("cancel", "ok");
        }
        self.ask(alert, Question::Log(log.to_owned()));
    }

    /// The `task` says that it didn't work, and someone has seen it.
    fn forget_failure(&mut self, id: &str) -> Option<(String, String)> {
        let failure = self.failures.remove(id)?;
        self.out.batch(|em| em.destroy("task", &task_of(id)));
        Some(failure)
    }

    /// Someone did something with the `task`.
    fn task_event(&mut self, kind: &str, id: &str) {
        match kind {
            "cancel" => self.stop_install(id),
            "close" => drop(self.forget_failure(id)),
            "activate" => {
                if let Some((why, log)) = self.forget_failure(id) {
                    self.tell_not_installed(id, &why, &log);
                }
            }
            _ => {}
        }
    }

    // -- Other things ------------------------------------------------------------------------

    fn name_of(&self, id: &str) -> String {
        let host = self.hosts.get(id);
        host.map_or_else(|| id.to_owned(), |h| h.computer.name.clone())
    }

    fn run(&self, id: &str, task: Task) -> bool {
        let line = self.hosts.get(id).and_then(|h| h.line.clone());
        let is_there = line.is_some();
        if let Some(line) = line {
            (self.outside.run)(id.to_owned(), line, task);
        }
        is_there
    }

    // -- Apps ------------------------------------------------------------------------------

    fn app_name(&self, app_id: &str) -> String {
        let Some((id, app)) = entries::parts(app_id) else {
            return app_id.to_owned();
        };
        let all = self.entries.of(id);
        let entry = all.into_iter().find(|e| e.app.id == app);
        entry.map_or_else(|| app.to_owned(), |e| e.app.name)
    }

    fn put(&self, id: &str, app: &App, is_kept: bool) {
        let name = self.name_of(id);
        if let Err(e) = self.entries.put((id, &name), app, is_kept) {
            tracing::error!("can't add {}: {e}", app.id);
        }
    }

    /// Make an app known here, with its icon.
    fn know(&self, id: &str, app: &App, is_kept: bool) {
        self.put(id, app, is_kept);
        let end = ["png", "svg"]
            .into_iter()
            .find(|end| app.icon_file.ends_with(&format!(".{end}")));
        if let Some(end) = end.filter(|_| !is_known_icon(&app.icon)) {
            let to = self.entries.icon(id, &app.id, end);
            let app = app.clone();
            self.run(id, Task::Icon { app, to });
        }
    }

    /// Open an app as any other: `byo-apps` starts it, or brings it to the front.
    fn open(&mut self, id: &str, app: &App, paths: Vec<String>, now: Instant) {
        let all = self.entries.of(id);
        let is_kept = all.iter().any(|e| e.app.id == app.id && e.is_kept);
        self.know(id, app, is_kept);
        self.opening.push(Opening {
            app_id: entries::app_id(id, &app.id),
            paths,
            since: now,
        });
        self.open_known();
    }

    /// Returns whether there is such an app.
    fn launch(&mut self, id: &str, props: &[Prop], now: Instant) -> bool {
        let Some(app) = self.wanted(id, props) else {
            return false;
        };
        // Only files of that computer mean something to it.
        let is_there = |p: &&str| place::split(p).is_some_and(|(of, _)| of == id);
        let paths = get(props, "paths").unwrap_or_default().lines();
        let paths = paths.filter(is_there).map(str::to_owned).collect();
        self.open(id, &app, paths, now);
        true
    }

    /// Whether it hasn't said yet which apps it has
    fn is_unknown(&self, id: &str) -> bool {
        let helper = self.hosts.get(id).map(|h| &h.helper);
        helper.is_some_and(|h| matches!(h, Helper::Unknown))
    }

    /// Answer what waited for the apps of a computer, once they are known or there is no connection.
    fn grant(&mut self, id: &str, now: Instant) {
        let is_known = !self.is_unknown(id);
        let is_over = self.hosts.get(id).is_none_or(|h| {
            matches!(h.state, State::Off | State::Failed) && h.connection.is_none()
        });
        if !is_known && !is_over {
            return;
        }
        let wishes: Vec<Wish> = self.wishes.extract_if(.., |w| w.computer == id).collect();
        for wish in wishes {
            let error = match self.launch(id, &wish.props, now) {
                true => None,
                false if is_known => Some("gone"),
                false => Some("offline"),
            };
            let answer: Vec<Prop> = error.map(|e| val("error", e)).into_iter().collect();
            self.out
                .batch(|em| em.response("launch", wish.seq, &answer));
        }
    }

    fn open_known(&mut self) {
        let known = self.tree.objects_of_type("application").into_iter();
        let known: Vec<(String, String)> = known
            .map(|o| (text(o, "app-id").to_owned(), o.id.clone()))
            .collect();
        let object = |app_id: &str| {
            known
                .iter()
                .find(|(id, _)| id == app_id)
                .map(|(_, o)| o.clone())
        };
        for opening in self.opening.extract_if(.., |o| object(&o.app_id).is_some()) {
            let Some(target) = object(&opening.app_id) else {
                continue;
            };
            self.next += 1;
            let mut props = Vec::new();
            if !opening.paths.is_empty() {
                props.push(val("paths", opening.paths.join("\n")));
            }
            let seq = self.next;
            self.out
                .batch(|em| em.request("launch", seq, &target, &props));
        }
    }

    /// The app that a request is about: one that is there, or a command
    fn wanted(&self, id: &str, props: &[Prop]) -> Option<App> {
        if let Some(line) = get(props, "command") {
            return entries::of_command(line);
        }
        let app = get(props, "app")?;
        if let Some(Helper::There(listed)) = self.hosts.get(id).map(|h| &h.helper)
            && let Some(found) = listed.apps.iter().find(|a| a.id == app)
        {
            return Some(found.clone());
        }
        let all = self.entries.of(id);
        all.into_iter().find(|e| e.app.id == app).map(|e| e.app)
    }

    /// One line for each app: whether it is in the launcher, and then its ID, name, comment and icon, all encoded.
    fn apps(&self, id: &str) -> Vec<Prop> {
        let known = self.entries.of(id);
        let is_kept = |app: &App| known.iter().any(|e| e.app.id == app.id && e.is_kept);
        let mut all: Vec<App> = match self.hosts.get(id).map(|h| &h.helper) {
            Some(Helper::There(listed)) => listed.apps.clone(),
            _ => Vec::new(),
        };
        // Those in the launcher can be opened, also without a connection.
        for entry in known.iter().filter(|e| e.is_kept) {
            if !all.iter().any(|a| a.id == entry.app.id) {
                all.push(entry.app.clone());
            }
        }
        let line = |app: &App| {
            let kept = if is_kept(app) { "kept" } else { "-" };
            let fields = [&app.id, &app.name, &app.comment, &app.icon].map(|f| encode(f));
            format!("{kept}\t{}", fields.join("\t"))
        };
        let lines: Vec<String> = all.iter().map(line).collect();
        vec![val("apps", lines.join("\n"))]
    }

    // -- Requests ----------------------------------------------------------------------------

    fn command(&mut self, command: Command, now: Instant) {
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets
                    .first()
                    .map(|t| t.rsplit(':').next().unwrap_or_default());
                let answer =
                    self.request(kind.as_str(), seq, target.unwrap_or_default(), &props, now);
                if let Some(answer) = answer {
                    self.out
                        .batch(|em| em.response(kind.as_str(), seq, &answer));
                }
            }
            Command::Response { kind, props, .. } => {
                if let Some(error) = get(&props, "error") {
                    tracing::warn!("{} didn't work: {error}", kind.as_str());
                }
            }
            Command::Message { kind, target, .. } => {
                let number = target.rsplit(':').next().and_then(|t| t.strip_prefix('s'));
                if let Some(number) = number.and_then(|n| n.parse().ok()) {
                    self.message(kind.as_str(), number);
                }
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let number = id.rsplit(':').next().and_then(|t| t.strip_prefix('q'));
                if kind.as_str() == "press"
                    && let Some(number) = number.and_then(|n| n.parse().ok())
                {
                    self.answered(number, Answer::of(&props), now);
                }
                let task = id
                    .rsplit(':')
                    .next()
                    .and_then(|t| t.strip_prefix("helper-"));
                if let Some(computer) = task {
                    self.task_event(kind.as_str(), computer);
                }
                self.out
                    .batch(|em| em.ack(kind.as_str(), seq, &[val("handled", "true")]));
            }
            other @ (Command::Upsert { .. } | Command::Patch { .. } | Command::Destroy { .. }) => {
                self.tree.apply(&[other], str::to_owned, |_, _| ());
                self.look_at_devices();
                self.open_known();
            }
            _ => {}
        }
    }

    /// `None` if the answer comes later
    fn request(
        &mut self,
        kind: &str,
        seq: u64,
        target: &str,
        props: &[Prop],
        now: Instant,
    ) -> Option<Vec<Prop>> {
        let error = |word: &str| Some(vec![val("error", word)]);
        if target == "all" {
            return match kind {
                "add" if get(props, "device").is_some() => Some(self.add_device(props)),
                "add" => Some(self.add(props)),
                "ssh-config" => Some(self.set_terminals(get(props, "to") != Some("off"))),
                _ => error("unhandled"),
            };
        }
        let id = target.strip_prefix("c-").unwrap_or_default().to_owned();
        if !self.hosts.contains_key(&id) {
            return error("gone");
        }
        match kind {
            "connect" => self.connect(&id, true),
            "disconnect" => {
                self.disconnect(&id);
                self.grant(&id, now);
            }
            "remove" => {
                let host = &self.hosts[&id];
                if !host.computer.is_added {
                    return error("unsupported");
                }
                let computer = host.computer.clone();
                let device = computer.device.as_ref();
                let device = device.and_then(|id| self.devices.iter().find(|d| d.id == *id));
                let removed = match device {
                    Some(device) => {
                        self.outside.links.files.forget(&device.id);
                        self.store.set_added(device, &[], false)
                    }
                    None => self.store.remove(&computer),
                };
                if let Err(e) = removed {
                    return Some(failed(&tr!(
                        "The list of computers couldn’t be saved: {error}",
                        error = e
                    )));
                }
                self.disconnect(&id);
                self.look();
                if !self.hosts.contains_key(&id) {
                    self.entries.remove_all(&id);
                }
            }
            "apps" => return Some(self.apps(&id)),
            "refresh" => {
                self.run(&id, Task::Apps);
            }
            "reach" if self.hosts[&id].computer.device.is_some() => {
                (self.outside.links.reach)(&self.hosts[&id].computer, seq);
                return None;
            }
            "launch" if self.launch(&id, props, now) => {}
            "launch" if self.is_unknown(&id) => {
                self.wishes.push(Wish {
                    computer: id.clone(),
                    seq,
                    props: props.to_vec(),
                });
                self.connect(&id, true);
                return None;
            }
            "launch" => return error("gone"),
            "keep" => {
                let Some(app) = self.wanted(&id, props) else {
                    return error("gone");
                };
                match get(props, "to") {
                    Some("off") => self.entries.remove(&id, &app.id),
                    _ => self.know(&id, &app, true),
                }
            }
            "install" if self.installs.contains_key(&id) => {
                return Some(failed(tr!("The helper is already being installed.")));
            }
            "install" => {
                return match self.install(&id, Some(seq), now) {
                    true => None,
                    false => error("offline"),
                };
            }
            "stop-install" => self.stop_install(&id),
            _ => return error("unhandled"),
        }
        Some(Vec::new())
    }

    /// Have the device of someone else here, who has allowed that. One's own are here anyway.
    fn add_device(&mut self, props: &[Prop]) -> Vec<Prop> {
        let device = get(props, "device").and_then(device_of);
        let device = device.and_then(|id| self.devices.iter().find(|d| d.id == id));
        let Some(device) = device.cloned() else {
            return vec![val("error", "gone")];
        };
        let config = hosts::of_config(&self.outside.home);
        if !device.is_own
            && let Err(e) = self.store.set_added(&device, &config, true)
        {
            return failed(&tr!(
                "The list of computers couldn’t be saved: {error}",
                error = e
            ));
        }
        self.look();
        let mut hosts = self.hosts.values().map(|h| &h.computer);
        let id = hosts.find(|c| c.device.as_ref() == Some(&device.id));
        id.map_or_else(Vec::new, |c| vec![val("computer", &*c.id)])
    }

    /// Have `~/.ssh/config` include the file with linked devices, or no longer.
    fn set_terminals(&mut self, is_on: bool) -> Vec<Prop> {
        if let Err(e) = self.outside.links.terminals.set(is_on) {
            return failed(&tr!(
                "~/.ssh/config couldn’t be changed: {error}",
                error = e
            ));
        }
        self.look();
        Vec::new()
    }

    fn add(&mut self, props: &[Prop]) -> Vec<Prop> {
        let text = |name| get(props, name).unwrap_or_default().trim().to_owned();
        let (address, port) = (text("address"), text("port"));
        if !hosts::is_address(&address) {
            return failed(tr!(
                "Enter an address such as office.example.com or ana@office.example.com."
            ));
        }
        let port = match port.parse::<u16>() {
            Ok(port) if port > 0 => Some(port),
            _ if port.is_empty() => None,
            _ => return failed(tr!("The port has to be a number from 1 to 65535.")),
        };
        let new = Added {
            id: String::new(),
            name: byo_kit::out::clean(&text("name"), 60).replace('\n', " "),
            address: address.clone(),
            port,
        };
        let config = hosts::of_config(&self.outside.home);
        if let Err(e) = self.store.add(new, &config) {
            return failed(&tr!(
                "The list of computers couldn’t be saved: {error}",
                error = e
            ));
        }
        self.look();
        let mut hosts = self.hosts.values().map(|h| &h.computer);
        let id = hosts
            .find(|c| c.address == address && c.port == port)
            .map(|c| c.id.clone());
        id.map_or_else(Vec::new, |id| vec![val("computer", id)])
    }

    // -- Apps that are open --------------------------------------------------------------------

    /// What the window daemon wants, as someone has pressed a button in a window
    fn message(&mut self, kind: &str, number: usize) {
        let Some(session) = self.sessions.get_mut(&number) else {
            return;
        };
        let id = session.computer.clone();
        match kind {
            "reconnect" => self.connect(&id, true),
            "end" => session.quit(),
            "reopen" => {
                session.again = true;
                session.quit();
            }
            _ => {}
        }
    }

    fn show_session(&mut self, number: usize) {
        let Some(session) = self.sessions.get_mut(&number) else {
            return;
        };
        let host = self.hosts.get(&session.computer);
        let name = host.map_or(&*session.computer, |h| &h.computer.name);
        let state = match session.state {
            Shown::Waiting => "waiting",
            Shown::On => "on",
            Shown::Lost => "lost",
            Shown::Gone => "gone",
        };
        let mut props = vec![
            val("process", &*session.client),
            val("app-id", entries::app_id(&session.computer, &session.app)),
            val("computer", &*session.computer),
            val("name", name),
            val("state", state),
        ];
        let is_trying =
            host.is_some_and(|h| h.connection.is_some() || h.next_try.is_some() || h.is_waiting);
        props.extend((is_trying && session.state == Shown::Lost).then(|| flag("trying")));
        props.extend(session.can_wait.then(|| flag("can-wait")));
        if session.said != props {
            self.out
                .batch(|em| em.upsert("remote-app", &format!("s{number}"), &props));
            session.said = props;
        }
    }

    fn said(&mut self, number: usize, words: &[String]) {
        let words: Vec<&str> = words.iter().map(|w| &**w).collect();
        match words[..] {
            ["ask", computer, how, hint, prompt] => {
                if let Some(door) = self.doors.remove(&number) {
                    self.ask_for_ssh(
                        number,
                        door,
                        computer,
                        how == "hand",
                        ssh::prompt(prompt, hint),
                    );
                }
            }
            ["app", client, computer, app, can_wait] => {
                let Some(door) = self.doors.remove(&number) else {
                    return;
                };
                let mut session = Session {
                    door,
                    client: client.to_owned(),
                    computer: computer.to_owned(),
                    app: app.to_owned(),
                    can_wait: can_wait == "yes",
                    state: Shown::Waiting,
                    again: false,
                    said: Vec::new(),
                };
                let line = self.hosts.get(computer).and_then(|h| h.line.clone());
                if let Some(line) = &line {
                    session.go(line);
                }
                self.sessions.insert(number, session);
                self.show_session(number);
                if !self.hosts.contains_key(computer) {
                    let name = self.app_name(&entries::app_id(computer, app));
                    let alert = Alert::new(&tr!("Can’t open “{name}”", name));
                    let text = tr!("Its computer was removed from Remote Apps.");
                    self.ask(alert.text(text), Question::Note);
                    self.quit(number);
                } else if line.is_none() {
                    self.connect(computer, true);
                }
            }
            ["up"] => self.set_state(number, Shown::On),
            ["lost"] => {
                self.set_state(number, Shown::Lost);
                let Some(session) = self.sessions.get_mut(&number) else {
                    return;
                };
                let line = self
                    .hosts
                    .get(&session.computer)
                    .and_then(|h| h.line.as_ref());
                if let Some(line) = line {
                    session.go(line);
                }
            }
            ["gone"] => self.set_state(number, Shown::Gone),
            ["failed", why] => self.tell_failed(number, why, ""),
            ["failed", why, helper] => self.tell_failed(number, why, helper),
            ["open", ref paths @ ..] => {
                let Some(session) = self.sessions.get(&number) else {
                    return;
                };
                let id = session.computer.clone();
                for path in paths.iter().take(8) {
                    self.run(&id, Task::Opener((*path).to_owned()));
                }
            }
            ["link", url] => self.ask_link(number, url),
            ["stop", token] if is_token(token) => {
                let Some(id) = self.sessions.get(&number).map(|s| s.computer.clone()) else {
                    return;
                };
                if !self.run(&id, Task::Stop(token.to_owned()))
                    && let Some(host) = self.hosts.get_mut(&id)
                    && host.stops.len() < MOST_STOPS
                {
                    host.stops.push(token.to_owned());
                }
            }
            _ => tracing::warn!("a program of ours says something odd"),
        }
    }

    fn quit(&mut self, number: usize) {
        if let Some(session) = self.sessions.get_mut(&number) {
            session.quit();
        }
    }

    fn set_state(&mut self, number: usize, state: Shown) {
        if let Some(session) = self.sessions.get_mut(&number) {
            session.state = state;
            self.show_session(number);
        }
    }

    /// `helper` says what is wrong with that, if it is because of it.
    fn tell_failed(&mut self, number: usize, why: &str, helper: &str) {
        let Some(session) = self.sessions.get(&number) else {
            return;
        };
        let id = session.computer.clone();
        let app = self.app_name(&entries::app_id(&id, &session.app));
        let computer = self.name_of(&id);
        let alert = Alert::new(&tr!("Can’t open “{app}” on “{computer}”", app, computer));
        let alert = alert.text(&with_period(why));
        let label = match helper {
            "missing" => tr!("Install Helper"),
            "old" => tr!("Update Helper"),
            _ => return self.ask(alert, Question::Note),
        };
        self.set_helper(
            &id,
            match helper {
                "old" => Helper::Old,
                _ => Helper::Missing,
            },
        );
        // One question about it is enough.
        let is_asked = |q: &Question| matches!(q, Question::Helper(i) if *i == id);
        if !self.installs.contains_key(&id) && !self.questions.values().any(is_asked) {
            let alert = alert.button("yes", label).cancel();
            self.ask(alert, Question::Helper(id));
        }
    }

    fn left(&mut self, number: usize, now: Instant) {
        self.doors.remove(&number);
        let is_its = |q: &Question| match q {
            Question::Ssh(n, ..) | Question::Say(n, ..) | Question::Link(n, _) => *n == number,
            _ => false,
        };
        let its = self.questions.iter().filter(|(_, q)| is_its(q));
        let its: Vec<u64> = its.map(|(id, _)| *id).collect();
        for id in its {
            let Some(Question::Say(_, _, computer)) = self.questions.remove(&id) else {
                self.page(|page| page.remove("alert", &format!("q{id}")));
                continue;
            };
            if let Some(host) = self.hosts.get_mut(&computer) {
                host.note.clear();
            }
            self.show(&computer);
        }
        let Some(session) = self.sessions.remove(&number) else {
            return;
        };
        self.page(|page| page.remove("remote-app", &format!("s{number}")));
        if session.again {
            let of = [val("app", &*session.app)];
            if let Some(app) = self.wanted(&session.computer, &of) {
                self.open(&session.computer, &app, Vec::new(), now);
            }
        }
    }

    // -- Questions -----------------------------------------------------------------------------

    fn ask(&mut self, alert: Alert, question: Question) {
        self.next += 1;
        let id = self.next;
        self.questions.insert(id, question);
        self.page(|page| {
            alert
                .with("app-id", APP)
                .with("icon", "sf:network fd:network-server")
                .put(&format!("q{id}"), page);
            // Other programs can't give the answer.
            page.write(|em| em.patch("alert", &format!("q{id}"), &[flag("only-people")]));
        });
    }

    fn ask_for_ssh(
        &mut self,
        number: usize,
        mut door: Door,
        id: &str,
        by_hand: bool,
        prompt: Prompt,
    ) {
        let Some(host) = self.hosts.get_mut(id) else {
            let _ = door::write(&mut door, &["no"]);
            return;
        };
        if let Prompt::Say(text) = &prompt {
            host.note = text.clone();
            self.next += 1;
            self.questions
                .insert(self.next, Question::Say(number, door, id.to_owned()));
            return self.show(id);
        }
        // Only people who have just done something know what it is about.
        if !by_hand {
            let _ = door::write(&mut door, &["no"]);
            return;
        }
        let name = host.computer.name.clone();
        let address = &host.computer.address;
        let secret = |title: String, text: &str| {
            let alert = Alert::new(&title).text(text).field("", "");
            alert
                .with("purpose", "password")
                .button("yes", tr!("Connect"))
                .cancel()
        };
        let alert = match &prompt {
            Prompt::NewKey { kind, fingerprint } => {
                let text = tr!(
                    "This is the first connection to this computer. Make sure that the fingerprint of its {kind} key is the \
                     same as on “{name}”, or someone could be intercepting the connection.\n\n{fingerprint}",
                    kind,
                    name,
                    fingerprint
                );
                let alert = Alert::new(&tr!("Trust “{name}”?", name)).text(&text);
                alert
                    // Translators: A button that says that the other computer is the right one
                    .button("yes", tr!("Trust"))
                    .cancel()
                    .with("default", "cancel")
            }
            Prompt::Password => secret(tr!("Enter the password for “{name}”", name), address),
            Prompt::Passphrase(path) => {
                let file = place::above(path).map_or(&**path, |(_, name)| name);
                let text = tr!(
                    "This key on your computer is used to sign in to “{name}”.",
                    name
                );
                secret(tr!("Enter the passphrase for “{file}”", file), &text)
            }
            Prompt::Other(text) => secret(tr!("“{name}” requires more information", name), text),
            Prompt::Confirm(text) => {
                let alert = Alert::new(&tr!("Allow this for “{name}”?", name)).text(text);
                alert.button("yes", tr!("Allow")).cancel()
            }
            // Above
            Prompt::Say(_) => return,
        };
        self.ask(alert, Question::Ssh(number, door, prompt));
    }

    /// The app wants to open a website, which would be on this computer.
    fn ask_link(&mut self, number: usize, url: &str) {
        let is_asked = |q: &Question| matches!(q, Question::Link(n, _) if *n == number);
        // It can't fill the screen with these.
        if self.questions.values().any(is_asked) {
            return;
        }
        let Some(session) = self.sessions.get(&number) else {
            return;
        };
        let app = self.app_name(&entries::app_id(&session.computer, &session.app));
        let title = tr!(
            "Open a link from “{app}” on “{computer}”?",
            app,
            computer = self.name_of(&session.computer)
        );
        let shown = byo_kit::out::clean(url, 300).replace('\n', "");
        let text = tr!("It opens in an app on your computer:\n{link}", link = shown);
        let alert = Alert::new(&title)
            .text(&text)
            .button("open", tr!("Open"))
            .cancel();
        self.ask(alert, Question::Link(number, url.to_owned()));
    }

    fn answered(&mut self, id: u64, answer: Answer, now: Instant) {
        self.page(|page| page.remove("alert", &format!("q{id}")));
        match self.questions.remove(&id) {
            Some(Question::Ssh(_, mut door, prompt)) => {
                let text = match prompt {
                    Prompt::NewKey { .. } | Prompt::Confirm(_) => "yes",
                    _ => answer.text,
                };
                let _ = match answer.button {
                    "yes" => door::write(&mut door, &["yes", text]),
                    _ => door::write(&mut door, &["no"]),
                };
            }
            Some(Question::Link(_, url)) if answer.button == "open" => {
                self.next += 1;
                let seq = self.next;
                self.out
                    .batch(|em| em.request("open", seq, OPENER, &[val("url", url)]));
            }
            Some(Question::Install(computer)) => {
                self.go_on_installing(&computer, answer.button == "yes", now);
            }
            Some(Question::Helper(computer)) if answer.button == "yes" => {
                if !self.installs.contains_key(&computer) && !self.install(&computer, None, now) {
                    self.tell_not_installed(&computer, tr!("The connection was lost."), "");
                }
            }
            Some(Question::Log(log)) if answer.button == "more" => {
                let lines: Vec<&str> = log.lines().collect();
                let end = lines.len().saturating_sub(LINES);
                let text = byo_kit::page::cut(&lines[end..].join("\n"), 1500);
                let alert = Alert::new(tr!("What was reported")).text(&text);
                self.ask(alert, Question::Note);
            }
            Some(Question::Failed(computer)) if answer.button == "again" => {
                self.connect(&computer, true)
            }
            Some(Question::Failed(computer)) => {
                let is_waiting =
                    |s: &&mut Session| s.computer == computer && s.state == Shown::Waiting;
                self.sessions
                    .values_mut()
                    .filter(is_waiting)
                    .for_each(Session::quit);
            }
            _ => {}
        }
    }
}

impl Session {
    fn go(&mut self, line: &Line) {
        let control = line.control.to_string_lossy();
        let _ = door::write(&mut self.door, &["go", &line.address, &control, &line.home]);
    }

    fn quit(&mut self) {
        let _ = door::write(&mut self.door, &["quit"]);
    }
}

/// The note while someone has to confirm this device
const CONFIRMING: &str = tr_later!("Waiting for confirmation…");

fn failed(why: &str) -> Vec<Prop> {
    vec![val("error", "failed"), val("message", why)]
}

/// The end of a text, from the beginning of a line
fn last(text: &str, most: usize) -> &str {
    let text = text.trim_end();
    let start = text.len().saturating_sub(most);
    if start == 0 {
        return text;
    }
    let mut breaks = text
        .char_indices()
        .filter(|(at, c)| *at >= start && *c == '\n');
    breaks.next().map_or("", |(at, _)| &text[at + 1..])
}

fn with_period(text: &str) -> String {
    let text = text.trim();
    match text.is_empty() || text.ends_with(['.', '!', '?']) {
        true => text.to_owned(),
        false => format!("{text}."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_kit::out::test_out;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Mutex;

    #[derive(Clone, Default)]
    struct Heard(Arc<Mutex<Vec<u8>>>);

    impl Write for Heard {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend(data);
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Heard {
        fn take(&self) -> String {
            String::from_utf8(std::mem::take(&mut *self.0.lock().unwrap())).unwrap()
        }
    }

    struct Test {
        service: Service,
        take: Box<dyn Fn() -> String>,
        /// The attempts to connect, and whether by hand
        attempts: Rc<RefCell<Vec<(u64, bool)>>>,
        tasks: Rc<RefCell<Vec<Task>>>,
        now: Instant,
        home: PathBuf,
    }

    impl Drop for Test {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.home);
        }
    }

    impl Test {
        /// With one computer, `office`
        fn new(name: &str) -> Self {
            let home = std::env::temp_dir()
                .join(format!("byo-remote-service-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            let (out, take) = test_out();
            let attempts = Rc::new(RefCell::new(Vec::new()));
            let tasks = Rc::new(RefCell::new(Vec::new()));
            let (tried, ran) = (attempts.clone(), tasks.clone());
            let outside = Outside {
                connect: Box::new(move |_, number, by_hand| {
                    tried.borrow_mut().push((number, by_hand));
                    None
                }),
                run: Box::new(move |_, _, task| ran.borrow_mut().push(task)),
                home: home.clone(),
                links: Links {
                    reach: Box::new(|_, _| ()),
                    pipe: "/usr/bin/byo-devices-pipe".into(),
                    files: Files::new(home.join("state")),
                    terminals: Terminals::new(&home, &home.join(".config")),
                },
            };
            let source = Arc::new(Source::new(out.clone()));
            let store = Store::open(home.join("remote.toml"));
            let entries = Entries::new(home.join("data"));
            let mut test = Self {
                service: Service::new(out, source, store, entries, outside),
                take: Box::new(take),
                attempts,
                tasks,
                now: Instant::now(),
                home,
            };
            test.send("?add 1 remote:all name=Office address=\"ana@office\"");
            test.has(&[
                ".add 1 computer=office",
                "+remote-computer c-office",
                "state=off",
            ]);
            test
        }

        fn send(&mut self, payload: &str) {
            let commands = byo::parser::parse(payload).unwrap();
            self.service.hear(Input::Commands(commands), self.now);
        }

        fn change(&mut self, change: Change) {
            let attempt = self.attempts.borrow().last().unwrap().0;
            self.service
                .hear(Input::Change("office".into(), attempt, change), self.now);
        }

        fn up(&mut self) {
            self.change(Change::Up(Line {
                address: "ana@office".into(),
                control: "/run/c1".into(),
                home: "/home/ana".into(),
                sftp: None,
            }));
        }

        fn notes(&mut self) {
            let app = App {
                id: "notes".into(),
                name: "Notes".into(),
                icon: "org.byo.Notes".into(),
                ..App::default()
            };
            let listed = entries::Listed {
                version: 1,
                apps: vec![app],
                others: 3,
            };
            self.change(Change::Apps(Helper::There(listed)));
        }

        fn door(&mut self, number: usize, words: &[&str]) -> Heard {
            let door = Heard::default();
            self.service
                .hear(Input::Came(number, Box::new(door.clone())), self.now);
            self.say(number, words);
            door
        }

        fn say(&mut self, number: usize, words: &[&str]) {
            let words = words.iter().map(|w| (*w).to_owned()).collect();
            self.service.hear(Input::Said(number, words), self.now);
        }

        fn later(&mut self, seconds: u64) {
            self.now += Duration::from_secs(seconds);
            self.service.tick(self.now);
        }

        #[track_caller]
        fn has(&self, all: &[&str]) -> String {
            let out = (self.take)();
            for one in all {
                assert!(out.contains(one), "no {one} in {out}");
            }
            out
        }
    }

    const APP: [&str; 5] = ["app", "app-remote_office_notes", "office", "notes", "yes"];

    #[test]
    fn adding_and_removing() {
        let mut test = Test::new("adding");
        test.send("?add 2 remote:all address=\"-oProxyCommand=x\"");
        test.has(&[".add 2 error=failed"]);
        test.send("?add 3 remote:all address=nas port=99999");
        test.has(&["1 to 65535"]);
        test.send("?remove 4 remote:c-office");
        test.has(&["-remote-computer c-office", ".remove 4"]);
        test.send("?connect 5 remote:c-office");
        test.has(&["error=gone"]);
    }

    #[test]
    fn it_connects_again_by_itself() {
        let mut test = Test::new("again");
        test.send("?connect 2 remote:c-office");
        test.has(&["state=connecting", ".connect 2"]);
        assert_eq!(*test.attempts.borrow(), [(1, true)]);
        test.up();
        test.has(&["state=connected", "home=remote://office/home/ana"]);
        test.change(Change::Latency(12));
        test.has(&["latency=12"]);
        test.change(Change::Latency(14));
        assert_eq!((test.take)(), "");
        test.change(Change::Down(Why::Other));
        test.has(&["state=lost", " trying"]);
        test.later(2);
        assert_eq!(test.attempts.borrow().len(), 2);
        assert!(!test.attempts.borrow()[1].1);
        test.change(Change::Down(Why::Silent));
        test.later(1);
        assert_eq!(test.attempts.borrow().len(), 2);
        test.later(1);
        assert_eq!(test.attempts.borrow().len(), 3);
        // It would have to ask for a password now.
        test.change(Change::Down(Why::Rejected));
        test.has(&["Reconnect to sign in again."]);
        test.later(100);
        assert_eq!(test.attempts.borrow().len(), 3);
        test.send("?disconnect 3 remote:c-office");
        test.has(&["state=off"]);
    }

    /// Tell the service how it is with a connection that isn't to `office`.
    fn tell(test: &mut Test, id: &str, change: Change) {
        let attempt = test.attempts.borrow().last().unwrap().0;
        test.service
            .hear(Input::Change(id.into(), attempt, change), test.now);
    }

    fn line() -> Line {
        Line {
            address: "byo-d1".into(),
            control: "/run/c1".into(),
            home: "/home/ana".into(),
            sftp: None,
        }
    }

    const LAPTOP: &str =
        "+linked-device devices:d1 name=Laptop own state=online services=\"send,shell\"";

    #[test]
    fn linked_devices_are_there_by_themselves() {
        let mut test = Test::new("linked");
        test.send("+linked-device devices:d0 name=This own this state=online services=shell");
        test.send("+linked-device devices:d2 name=Ben state=online services=shell");
        test.send("+linked-device devices:d3 name=TV own state=online services=play");
        assert_eq!((test.take)(), "");
        test.send(LAPTOP);
        let out = test.has(&[
            "+remote-computer c-laptop",
            "device=d1",
            "+remote all linked",
        ]);
        assert!(!out.contains("address"), "{out}");
        test.send("?connect 2 remote:c-laptop");
        tell(&mut test, "laptop", Change::Asking);
        test.has(&["Waiting for confirmation…"]);
        tell(&mut test, "laptop", Change::Known("ana".into()));
        tell(&mut test, "laptop", Change::Up(line()));
        test.has(&["state=connected"]);
        // It goes to sleep. There is no attempt until it is back.
        test.send("@linked-device devices:d1 state=asleep");
        tell(&mut test, "laptop", Change::Down(Why::Other));
        test.has(&["state=lost", " trying", "Waiting for “Laptop” to be online"]);
        test.later(1000);
        assert_eq!(test.attempts.borrow().len(), 1);
        test.send("@linked-device devices:d1 state=online");
        assert_eq!(*test.attempts.borrow(), [(1, true), (2, false)]);
        test.send("-linked-device devices:d1");
        test.has(&["-remote-computer c-laptop"]);
        // Those of others only if someone wants that
        test.send("?add 3 remote:all device=devices:d2");
        test.has(&["+remote-computer c-ben", ".add 3 computer=ben"]);
        test.send("?remove 4 remote:c-ben");
        test.has(&["-remote-computer c-ben"]);
        test.send("?add 5 remote:all device=nobody");
        test.has(&[".add 5 error=gone"]);
    }

    #[test]
    fn a_device_that_has_not_confirmed_this_one() {
        let mut test = Test::new("unconfirmed");
        test.send(LAPTOP);
        test.send("?connect 2 remote:c-laptop");
        tell(&mut test, "laptop", Change::Down(Why::Unconfirmed));
        test.has(&["state=failed", "“Laptop” hasn’t confirmed this device."]);
        // People aren't asked again unless someone here wants that.
        test.later(1000);
        assert_eq!(test.attempts.borrow().len(), 1);
    }

    #[test]
    fn the_key_of_a_device_for_a_terminal() {
        let mut test = Test::new("reach");
        test.send(LAPTOP);
        test.send("?reach 2 remote:c-laptop");
        test.send("?reach 3 remote:c-office");
        let out = test.has(&[".reach 3 error=unhandled"]);
        assert!(!out.contains(".reach 2"), "{out}");
        let files = Files::new(test.home.join("state"));
        files.trust("d1", &crate::keys::tests::key(1)).unwrap();
        let reached = Input::Reached("laptop".into(), 2, Ok("ana".into()));
        test.service.hear(reached, test.now);
        test.has(&[".reach 2 config=", "ssh_config\" host=byo-d1"]);
        let file = test.home.join(".config/byo-os/ssh_config");
        let text = std::fs::read_to_string(file).unwrap();
        assert!(
            text.contains("Host laptop byo-d1") && text.contains("User ana"),
            "{text}"
        );
        assert!(!test.home.join(".ssh/config").exists());
        test.send("?ssh-config 4 remote:all to=on");
        test.has(&["ssh-config", ".ssh-config 4"]);
        assert!(test.home.join(".ssh/config").exists());
        test.service.hear(Input::Asking("laptop".into()), test.now);
        test.has(&["note=\"Waiting for confirmation…\""]);
        let denied = Input::Reached("laptop".into(), 5, Err(Why::Denied));
        test.service.hear(denied, test.now);
        test.has(&[".reach 5 error=failed", "doesn’t allow this"]);
    }

    #[test]
    fn a_connection_that_is_silent() {
        let mut test = Test::new("silent");
        test.send("?connect 2 remote:c-office");
        test.up();
        (test.take)();
        test.change(Change::Silent);
        test.has(&["state=connected", " silent", "“Office” isn’t responding"]);
        test.change(Change::Latency(9));
        let out = test.has(&["latency=9"]);
        assert!(
            !out.contains("silent") && !out.contains("responding"),
            "{out}"
        );
        test.change(Change::Silent);
        test.send("?connect 3 remote:c-office");
        test.has(&["state=lost"]);
        assert_eq!(*test.attempts.borrow(), [(1, true), (2, true)]);
    }

    #[test]
    fn a_first_attempt_is_not_repeated() {
        let mut test = Test::new("first");
        test.send("?connect 2 remote:c-office");
        (test.take)();
        test.change(Change::Down(Why::Unknown));
        test.has(&["state=failed", "Can’t find a computer named “ana@office”"]);
        test.later(100);
        assert_eq!(test.attempts.borrow().len(), 1);
    }

    #[test]
    fn questions_of_ssh() {
        let mut test = Test::new("questions");
        test.send("?connect 2 remote:c-office");
        (test.take)();
        let ask = |how: &'static str| ["ask", "office", how, "", "ana@office's password: "];
        let door = test.door(1, &ask("auto"));
        assert_eq!((door.take(), (test.take)()), ("no\n".into(), String::new()));
        let door = test.door(2, &ask("hand"));
        let out = test.has(&[
            "Enter the password for “Office”",
            "purpose=password",
            "only-people",
        ]);
        let id = out
            .split("+alert ")
            .nth(1)
            .unwrap()
            .split(' ')
            .next()
            .unwrap()
            .to_owned();
        assert_eq!(door.take(), "");
        test.send(&format!("!press 0 {id} button=yes text=\"a b\""));
        test.has(&[&format!("-alert {id}")]);
        assert_eq!(door.take(), "yes a%20b\n");
        // A new key is never accepted without a question.
        let new = "The authenticity of host 'office (10.0.0.1)' can't be established.\n\
                   ED25519 key fingerprint is SHA256:abc.\nAre you sure (yes/no/[fingerprint])? ";
        let door = test.door(3, &["ask", "office", "hand", "", new]);
        let out = test.has(&["Trust “Office”?", "SHA256:abc", "default=cancel"]);
        assert_eq!(door.take(), "");
        let id = out
            .split("+alert ")
            .nth(1)
            .unwrap()
            .split(' ')
            .next()
            .unwrap()
            .to_owned();
        test.send(&format!("!press 0 {id} button=cancel"));
        assert_eq!(door.take(), "no\n");
        test.door(4, &ask("hand"));
        (test.take)();
        test.service.hear(Input::Left(4), test.now);
        test.has(&["-alert q"]);
    }

    /// The number of the alert that was made last
    fn question(out: &str) -> String {
        let rest = out.rsplit("+alert ").next().unwrap();
        rest.split(' ').next().unwrap().to_owned()
    }

    impl Test {
        fn step(&mut self, step: Step) {
            self.service
                .hear(Input::Step("office".into(), step), self.now);
        }

        fn installed(&mut self, outcome: Outcome) {
            let done = Done::Installed(outcome);
            self.service
                .hear(Input::Done("office".into(), done), self.now);
        }

        /// What was allowed for the last attempt, and what stops it
        #[track_caller]
        fn last_install(&self) -> (Agreed, Stop) {
            match self.tasks.borrow().last() {
                Some(Task::Install { agreed, stop }) => (*agreed, stop.clone()),
                _ => panic!("the helper isn't being installed"),
            }
        }
    }

    #[test]
    fn installing_the_helper() {
        let mut test = Test::new("install");
        test.send("?install 2 remote:c-office");
        test.has(&[".install 2 error=offline"]);
        test.send("?connect 3 remote:c-office");
        test.up();
        test.send("?install 4 remote:c-office");
        let out = test.has(&["installing=Preparing…"]);
        assert!(!out.contains("+task") && !out.contains(".install"), "{out}");
        test.send("?install 5 remote:c-office");
        test.has(&[".install 5 error=failed", "already being installed"]);
        let target = &crate::target::ALL[1];
        test.installed(Outcome::Ask(Ask::AddTarget(target)));
        let out = test.has(&[
            "build for Linux on 64-bit ARM?",
            target.triple,
            "only-people",
        ]);
        assert!(!out.contains("+task"), "{out}");
        test.send(&format!("!press 0 {} button=yes", question(&out)));
        assert!(test.last_install().0.to_add);
        test.step(Step::Building(target));
        test.has(&["+task helper-office", "can=cancel"]);
        test.step(Step::Copying(10, 100));
        test.has(&["done=10 total=100 unit=bytes"]);
        let listed = entries::Listed {
            version: 1,
            ..Default::default()
        };
        test.installed(Outcome::Done(Helper::There(listed)));
        let out = test.has(&["-task helper-office", ".install 4", "helper=installed"]);
        assert!(!out.contains("error"), "{out}");
    }

    #[test]
    fn an_installation_that_ends_early() {
        let mut test = Test::new("early");
        test.send("?connect 2 remote:c-office");
        test.up();
        test.send("?install 3 remote:c-office");
        test.later(2);
        test.has(&["+task helper-office"]);
        test.send("!cancel 0 helper-office");
        assert!(test.last_install().1.is_set());
        test.installed(Outcome::Stopped);
        test.has(&["-task helper-office", ".install 3 error=cancelled"]);
        // Nothing is built there without an answer.
        test.send("?install 4 remote:c-office");
        let why = "Rust isn’t installed on this computer.".to_owned();
        test.installed(Outcome::Ask(Ask::BuildThere(why)));
        let out = test.has(&["Build the helper on “Office”?", "Rust isn’t installed on"]);
        let count = test.tasks.borrow().len();
        test.send(&format!("!press 1 {} button=cancel", question(&out)));
        test.has(&[".install 4 error=cancelled"]);
        assert_eq!(test.tasks.borrow().len(), count);
        test.send("?install 5 remote:c-office");
        test.later(2);
        (test.take)();
        test.installed(Outcome::Failed("No Rust.".into(), "error: x\n".into()));
        test.has(&[
            ".install 5 error=failed message=\"No Rust.\" details=\"error: x\"",
            "@task helper-office state=failed",
        ]);
        test.send("!activate 1 helper-office");
        let out = test.has(&["-task helper-office", "more=More Info"]);
        test.send(&format!("!press 2 {} button=more", question(&out)));
        test.has(&["error: x"]);
    }

    #[test]
    fn an_app_without_the_right_helper() {
        let mut test = Test::new("helper");
        test.door(1, &APP);
        test.up();
        (test.take)();
        test.say(1, &["failed", "It is a different version.", "old"]);
        let out = test.has(&["Can’t open “notes”", "Update Helper", "helper=old"]);
        test.send(&format!("!press 0 {} button=yes", question(&out)));
        assert_eq!(test.last_install().0, Agreed::default());
        // Nobody has asked for that with a request.
        test.installed(Outcome::Failed("No Rust.".into(), String::new()));
        let out = test.has(&["Can’t install the helper on “Office”", "No Rust."]);
        assert!(!out.contains(".install"), "{out}");
    }

    #[test]
    fn the_end_of_a_log() {
        assert_eq!(last("ab\ncd\nef\n", 100), "ab\ncd\nef");
        assert_eq!(last("ab\ncd\nef\n", 4), "ef");
        assert_eq!(last("üüü", 1), "");
    }

    #[test]
    fn opening_an_app() {
        let mut test = Test::new("opening");
        test.send("?connect 2 remote:c-office");
        test.up();
        test.notes();
        test.has(&["helper=installed", "others=3"]);
        test.send("?apps 3 remote:c-office");
        test.has(&[r"-\tnotes\tNotes\t\torg.byo.Notes"]);
        test.send("?launch 4 remote:c-office app=notes");
        let out = test.has(&[".launch 4"]);
        assert!(!out.contains("?launch"), "{out}");
        test.send("+application apps:remote_office_notes app-id=remote.office.notes");
        test.has(&["?launch ", " apps:remote_office_notes"]);
        test.send("?keep 5 remote:c-office app=notes");
        test.send("?apps 6 remote:c-office");
        test.has(&[r"kept\tnotes"]);
        test.send("?launch 7 remote:c-office app=nothing");
        test.has(&["error=gone"]);
    }

    #[test]
    fn an_app_that_nobody_knows_before_there_is_a_connection() {
        let mut test = Test::new("wishes");
        test.send("?launch 1 remote:c-office app=notes paths=remote://office/home/ana/a.md");
        assert_eq!(*test.attempts.borrow(), [(1, true)]);
        let out = test.has(&["state=connecting"]);
        assert!(!out.contains(".launch"), "{out}");
        test.up();
        test.send("?launch 2 remote:c-office app=nothing");
        test.notes();
        test.has(&[".launch 1\n", ".launch 2 error=gone"]);
        test.send("+application apps:n app-id=remote.office.notes");
        test.has(&["?launch ", " apps:n paths=remote://office/home/ana/a.md"]);

        let mut test = Test::new("wishes-failed");
        test.send("?launch 1 remote:c-office app=notes");
        test.change(Change::Down(Why::Other));
        test.has(&[".launch 1 error=offline"]);
        // Nothing is left of it.
        test.send("?connect 2 remote:c-office");
        test.up();
        test.notes();
        let out = test.has(&["helper=installed"]);
        assert!(!out.contains("launch"), "{out}");
    }

    #[test]
    fn an_app_while_the_connection_is_lost() {
        let mut test = Test::new("lost");
        // It was started from the dock, so there is no connection yet.
        let door = test.door(1, &APP);
        test.has(&[
            "+remote-app s1",
            "process=app-remote_office_notes",
            "state=waiting",
        ]);
        assert_eq!(*test.attempts.borrow(), [(1, true)]);
        assert_eq!(door.take(), "");
        test.up();
        assert_eq!(door.take(), "go ana%40office /run/c1 /home/ana\n");
        test.say(1, &["up"]);
        test.has(&["state=on"]);
        test.change(Change::Down(Why::Other));
        test.say(1, &["lost"]);
        test.has(&["state=lost", " trying", " can-wait"]);
        assert_eq!(door.take(), "");
        test.later(2);
        test.up();
        assert!(door.take().starts_with("go "));
        test.say(1, &["gone"]);
        test.has(&["state=gone"]);
        test.send(".reopen remote:s1");
        assert_eq!(door.take(), "quit\n");
        test.notes();
        test.send("+application apps:a app-id=remote.office.notes");
        test.service.hear(Input::Left(1), test.now);
        test.has(&["-remote-app s1", "?launch "]);
    }

    #[test]
    fn an_app_without_a_connection() {
        let mut test = Test::new("without");
        let door = test.door(1, &APP);
        (test.take)();
        test.change(Change::Down(Why::Refused));
        let out = test.has(&["Can’t connect to “Office”", "Try Again"]);
        let id = out
            .split("+alert ")
            .nth(1)
            .unwrap()
            .split(' ')
            .next()
            .unwrap()
            .to_owned();
        test.send(&format!("!press 0 {id} button=cancel"));
        assert_eq!(door.take(), "quit\n");
        // The app may still run there once there is a connection.
        let token = "0123456789abcdef0123456789abcdef";
        test.say(1, &["stop", token]);
        test.send("?connect 2 remote:c-office");
        test.up();
        assert!(matches!(&test.tasks.borrow()[..], [Task::Stop(t)] if t == token));
    }

    #[test]
    fn what_an_app_opens() {
        let mut test = Test::new("opens");
        test.door(1, &APP);
        test.up();
        test.say(1, &["open", "/a.txt"]);
        assert!(matches!(&test.tasks.borrow()[..], [Task::Opener(p)] if p == "/a.txt"));
        (test.take)();
        test.say(1, &["link", "https://x.org"]);
        let out = test.has(&["Open a link from “notes” on “Office”?", "https://x.org"]);
        assert!(!out.contains("?open"));
        test.say(1, &["link", "https://y.org"]);
        assert_eq!((test.take)(), "");
        let id = out
            .split("+alert ")
            .nth(1)
            .unwrap()
            .split(' ')
            .next()
            .unwrap()
            .to_owned();
        test.send(&format!("!press 0 {id} button=open"));
        test.has(&["?open ", " apps:opener url=https://x.org"]);
    }
}

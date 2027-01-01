//! Knows what others may connect to on this computer, and what its programs connect to, and changes that for the app `byo-rules`.
//! It is also the window of OpenSnitch, and asks about new connections. See `NETWORK-FIREWALL.md`.

mod ask;
mod firewalld;
mod hpack;
mod http2;
mod incoming;
mod listen;
mod mac;
mod proto;
mod snitch;
mod ufw;

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::{Command, Prop};
use byo_kit::component::{Heard, Installer, News as Progress};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has};
use byo_kit::tr;
use byo_network_firewall::{
    AppRule, Apps, Connection, FIREWALLD, ID, KIND, OPENSNITCH, State, Status, is_port,
};

use ask::{Around, Question};
use incoming::{Change, Found, Job, System};
use listen::{Place, Said, Service, Shared};
use proto::{Rule, Wish};
use snitch::{News, in_words, rule_for};

/// Whoever is about to click on something shouldn't answer a question that they haven't seen.
const TIME_TO_READ: Duration = Duration::from_millis(800);

/// How many connections are remembered
const MOST: usize = 300;

/// How many can wait for news at once
const WAITING: usize = 16;

/// The app that shows all of this, for the tasks of installations
const APP: &str = "org.byo.Rules";

enum Input {
    Commands(Vec<Command>),
    Found(Found),
    /// The rules of the system are others now.
    Stale,
    Said(Said),
    /// About installing the first or second component
    Progress(usize, Progress),
    End,
}

/// The question that is there now
struct Shown {
    call: u32,
    number: u32,
    since: Instant,
    /// What was drawn of it, to know whether that has changed
    commands: Vec<u8>,
}

/// What OpenSnitch should do, and who waits for it
struct Wanted {
    seq: u64,
    wish: Wish,
    rule: Rule,
}

struct Daemon {
    out: SharedOut,
    jobs: Box<dyn Fn(Job)>,
    service: Box<dyn Service>,
    installers: [Installer; 2],
    state: State,
    /// Which state this is. Others ask for the next one.
    revision: u64,
    waiting: Vec<u64>,
    /// Someone looks at it already.
    is_looking: bool,
    /// The rules as OpenSnitch has them
    rules: Vec<Rule>,
    /// The connections of the state, by their numbers
    connections: HashMap<u64, proto::Connection>,
    last_connection: u64,
    wanted: HashMap<u64, Wanted>,
    last_wish: u64,
    questions: BTreeMap<u32, Question>,
    shown: Option<Shown>,
    last_shown: u32,
}

fn is_mine(id: &str) -> bool {
    id.rsplit(':').next() == Some(ID)
}

fn show_rule(rule: &Rule) -> AppRule {
    let (program, more) = in_words(&rule.operator);
    AppRule {
        name: rule.name.clone(),
        allows: rule.action == "allow",
        is_on: rule.is_on,
        is_temporary: rule.duration != "always",
        program,
        more,
    }
}

impl Daemon {
    fn new(out: SharedOut, jobs: Box<dyn Fn(Job)>, service: Box<dyn Service>) -> Self {
        out.batch(|em| em.upsert(KIND, ID, &[]));
        Self {
            out,
            jobs,
            service,
            installers: [&FIREWALLD, &OPENSNITCH].map(|c| Installer::new(c, APP)),
            state: State {
                apps: cfg!(target_os = "linux").then(Apps::default),
                ..State::default()
            },
            revision: 1,
            waiting: Vec::new(),
            is_looking: false,
            rules: Vec::new(),
            connections: HashMap::new(),
            last_connection: 0,
            wanted: HashMap::new(),
            last_wish: 0,
            questions: BTreeMap::new(),
            shown: None,
            last_shown: 0,
        }
    }

    fn respond(&self, kind: &str, seq: u64, props: &[Prop]) {
        self.out.batch(|em| em.response(kind, seq, props));
    }

    /// Something is different. Whoever waits for that hears of it.
    fn touch(&mut self) {
        self.revision += 1;
        for seq in std::mem::take(&mut self.waiting) {
            self.tell(seq);
        }
    }

    fn tell(&self, seq: u64) {
        let content = serde_json::to_string(&self.state).expect("all of it is plain data");
        let revision = self.revision.to_string();
        let props = [val("revision", revision), val("content", content)];
        self.respond("status", seq, &props);
    }

    fn look(&mut self) {
        if !std::mem::replace(&mut self.is_looking, true) {
            (self.jobs)(Job::Look);
        }
    }

    // -- Requests ----------------------------------------------------------------

    fn status(&mut self, seq: u64, props: &[Prop]) {
        // Reading it can need a password on some systems, so that only happens if someone wants to see it.
        if has(props, "again") || (has(props, "incoming") && self.state.incoming.is_none()) {
            self.look();
        }
        let after = get(props, "after").and_then(|a| a.parse().ok());
        if after != Some(self.revision) {
            return self.tell(seq);
        }
        if self.waiting.len() >= WAITING {
            let oldest = self.waiting.remove(0);
            self.tell(oldest);
        }
        self.waiting.push(seq);
    }

    /// Do something, or say why not. Nothing means that the answer comes later.
    fn change(&mut self, seq: u64, props: &[Prop]) -> Option<Result<(), String>> {
        let of = |name| get(props, name).unwrap_or_default();
        let (value, zone) = (of("value"), of("zone").to_owned());
        let change = match of("what") {
            "power" => Change::Power(value == "on"),
            "unlock" => Change::Unlock,
            "settings" => Change::Settings,
            "start-apps" => Change::StartApps,
            "zone" => {
                let incoming = self.state.incoming.as_ref();
                if !incoming.is_some_and(|i| i.zone_names.iter().any(|z| z == value)) {
                    return Some(Err(tr!("This zone doesn’t exist.").into()));
                }
                Change::Zone(value.to_owned())
            }
            "allow" => match self.allowable(value) {
                Ok(what) => Change::Allow { zone, what },
                Err(why) => return Some(Err(why)),
            },
            "remove" => {
                let zones = self.state.incoming.iter().flat_map(|i| &i.zones);
                let mut rules = zones.filter(|z| z.name == zone).flat_map(|z| &z.rules);
                if !rules.any(|r| r.what == value) {
                    return Some(Err(tr!("This rule doesn’t exist anymore.").into()));
                }
                let what = value.to_owned();
                Change::Remove { zone, what }
            }
            "rule" => {
                let wish = match of("on") {
                    "true" => Wish::TurnOn,
                    _ => Wish::TurnOff,
                };
                return self.wish_for(seq, value, wish);
            }
            "delete-rule" => return self.wish_for(seq, value, Wish::Delete),
            "decide" => return self.decide_about(seq, value),
            "install" => return Some(self.install(value)),
            _ => return Some(Err("unhandled".into())),
        };
        (self.jobs)(Job::Change(seq, change));
        None
    }

    /// What someone has typed, as the firewall calls it
    fn allowable(&self, typed: &str) -> Result<String, String> {
        let typed = typed.trim();
        let small = typed.to_lowercase();
        if is_port(&small) {
            return Ok(small);
        }
        let incoming = self.state.incoming.as_ref();
        let mut known = incoming.iter().flat_map(|i| &i.services);
        let known = known.find(|s| s.to_lowercase() == small);
        known
            .cloned()
            .ok_or_else(|| tr!("“{typed}” isn’t a known service or port.", typed))
    }

    fn install(&mut self, name: &str) -> Result<(), String> {
        let (at, component) = match name {
            "firewalld" => (0, &FIREWALLD),
            "OpenSnitch" => (1, &OPENSNITCH),
            _ => return Err("unhandled".into()),
        };
        // The task of both has the same ID.
        if self.installers.iter().any(Installer::is_running) {
            return Err(tr!("Another installation is in progress.").into());
        }
        self.state.trouble.clear();
        self.installers[at].look_again();
        self.installers[at].act("get-component", &self.out);
        // Nothing here can install it.
        if !self.installers[at].is_running() && self.installers[at].trouble().is_none() {
            return Err(component.hint());
        }
        if let Some(why) = self.installers[at].trouble() {
            self.state.trouble = why.to_owned();
        }
        self.installed();
        Ok(())
    }

    /// Say how far it is.
    fn installed(&mut self) {
        let running = [&FIREWALLD, &OPENSNITCH].into_iter().zip(&self.installers);
        let mut running = running.filter(|(_, i)| i.is_running());
        let name = running.next().map(|(c, _)| c.name.to_owned());
        if self.state.installs != name || !self.state.trouble.is_empty() {
            self.state.installs = name;
            self.touch();
        }
    }

    fn progress(&mut self, at: usize, news: Progress) {
        let has_ended = |i: &Installer| !i.is_running();
        match self.installers[at].hear(news, &self.out) {
            Heard::Nothing => return,
            Heard::Installed => self.look(),
            Heard::Changed if has_ended(&self.installers[at]) => {
                self.state.trouble = self.installers[at].shown().status();
            }
            Heard::Changed => {}
        }
        self.installed();
    }

    // -- What others may connect to --------------------------------------------

    fn found(&mut self, found: Found) {
        match found {
            Found::Looked(incoming) => {
                self.is_looking = false;
                if self.state.incoming.as_ref() != Some(&incoming) {
                    self.state.incoming = Some(incoming);
                    self.touch();
                }
            }
            Found::Changed(seq, result) => self.answer(seq, result),
        }
    }

    fn answer(&self, seq: u64, result: Result<(), String>) {
        let error = result.err().map(|e| val("error", e));
        self.respond("change", seq, error.as_slice());
    }

    /// Someone else has changed something.
    fn stale(&mut self) {
        if self.state.incoming.is_none() {
            return;
        }
        match self.waiting.is_empty() {
            // It is read again once someone wants to see it.
            true => self.state.incoming = None,
            false => self.look(),
        }
    }

    // -- What programs connect to ------------------------------------------------

    fn said(&mut self, said: Said, now: Instant) {
        let Some(apps) = &mut self.state.apps else {
            return;
        };
        match said {
            Said::Status(status) => {
                if apps.status == status {
                    return;
                }
                apps.status = status;
            }
            Said::News(News::Here {
                rules,
                default_action,
            }) => {
                apps.status = Status::Connected;
                apps.allows_unanswered = default_action == "allow";
                self.rules = rules;
                self.show_rules();
            }
            Said::News(News::Asks(call, connection)) => {
                self.questions.insert(call, Question::new(*connection));
                return self.draw(now);
            }
            Said::News(News::Withdrawn(call)) => {
                self.questions.remove(&call);
                return self.draw(now);
            }
            Said::News(News::Happened(events)) => self.happened(events),
            Said::News(News::Done(id, result)) => {
                let Some(wanted) = self.wanted.remove(&id) else {
                    return;
                };
                if result.is_ok() {
                    self.done(wanted.wish, wanted.rule);
                }
                self.answer(wanted.seq, result);
            }
            Said::News(News::Gone) => {
                apps.status = Status::Waits;
                self.rules.clear();
                self.questions.clear();
                for (_, wanted) in std::mem::take(&mut self.wanted) {
                    self.answer(wanted.seq, Err(tr!("OpenSnitch isn’t running.").into()));
                }
                self.show_rules();
                self.draw(now);
            }
        }
        self.touch();
    }

    fn show_rules(&mut self) {
        if let Some(apps) = &mut self.state.apps {
            apps.rules = self.rules.iter().map(show_rule).collect();
        }
    }

    fn happened(&mut self, events: Vec<proto::Event>) {
        let Some(apps) = &mut self.state.apps else {
            return;
        };
        for event in events {
            let rule = event.rule.as_ref();
            let of = event.connection;
            let mut new = Connection {
                number: 0,
                program: of.path.clone(),
                to: of.to().to_owned(),
                port: of.port,
                protocol: of.protocol.clone(),
                is_allowed: rule.map_or(apps.allows_unanswered, |r| r.action == "allow"),
                rule: rule.map(|r| r.name.clone()).unwrap_or_default(),
                count: 1,
                at: event.nanoseconds / 1_000_000_000,
            };
            match apps.connections.iter().position(|c| c.is_same(&new)) {
                Some(at) => {
                    let old = apps.connections.remove(at);
                    (new.number, new.count) = (old.number, old.count + 1);
                }
                None => {
                    self.last_connection += 1;
                    new.number = self.last_connection;
                }
            }
            self.connections.insert(new.number, of);
            apps.connections.insert(0, new);
        }
        let end = apps.connections.len().min(MOST);
        for old in apps.connections.drain(end..) {
            self.connections.remove(&old.number);
        }
    }

    /// Have OpenSnitch do something with one of its rules.
    fn wish_for(&mut self, seq: u64, name: &str, wish: Wish) -> Option<Result<(), String>> {
        let Some(rule) = self.rules.iter().find(|r| r.name == name) else {
            return Some(Err(tr!("This rule doesn’t exist anymore.").into()));
        };
        let rule = rule.clone();
        self.wish(seq, wish, rule)
    }

    fn wish(&mut self, seq: u64, wish: Wish, rule: Rule) -> Option<Result<(), String>> {
        self.last_wish += 1;
        if !self.service.wish(self.last_wish, wish, &rule) {
            return Some(Err(tr!("OpenSnitch isn’t running.").into()));
        }
        let wanted = Wanted { seq, wish, rule };
        self.wanted.insert(self.last_wish, wanted);
        None
    }

    /// It has done it.
    fn done(&mut self, wish: Wish, rule: Rule) {
        let at = self.rules.iter().position(|r| r.name == rule.name);
        match (wish, at) {
            (Wish::Delete, Some(at)) => drop(self.rules.remove(at)),
            (Wish::TurnOn | Wish::TurnOff, Some(at)) => {
                self.rules[at].is_on = wish == Wish::TurnOn;
            }
            (Wish::Change, Some(at)) => self.rules[at] = rule,
            (Wish::Change, None) => self.rules.push(rule),
            _ => {}
        }
        self.show_rules();
    }

    /// The opposite of what has happened with a connection, from now on
    fn decide_about(&mut self, seq: u64, number: &str) -> Option<Result<(), String>> {
        let number = number.parse::<u64>().ok();
        let mut shown = self.state.apps.iter().flat_map(|a| &a.connections);
        let shown = shown.find(|c| Some(c.number) == number);
        let known = number.and_then(|n| self.connections.get(&n));
        let (Some(shown), Some(connection)) = (shown, known) else {
            return Some(Err(tr!("This connection isn’t in the list anymore.").into()));
        };
        let rule = rule_for(connection, true, !shown.is_allowed, snitch::Lasts::Always);
        // Of two rules, the one that blocks something counts.
        let blocks = |r: &&Rule| r.name == shown.rule && r.is_on && r.action != "allow";
        let old = self.rules.iter().find(blocks);
        if !shown.is_allowed
            && let Some(old) = old.filter(|o| o.name != rule.name)
        {
            return Some(Err(tr!(
                "The rule “{name}” blocks this. Turn it off first.",
                name = old.name
            )));
        }
        self.wish(seq, Wish::Change, rule)
    }

    // -- Questions ---------------------------------------------------------------

    fn draw(&mut self, now: Instant) {
        let mut page = Page::new(());
        // The one that is there stays, so that nothing changes below the pointer.
        let questions = &self.questions;
        if let Some(old) = self.shown.take_if(|s| !questions.contains_key(&s.call)) {
            page.remove("view", &ask::root(old.number));
        }
        if self.shown.is_none()
            && let Some(call) = self.questions.keys().next()
        {
            self.last_shown += 1;
            self.shown = Some(Shown {
                call: *call,
                number: self.last_shown,
                since: now,
                commands: Vec::new(),
            });
        }
        if let Some(shown) = &mut self.shown
            && let Some(question) = self.questions.get(&shown.call)
        {
            let around = Around {
                number: shown.number,
                is_ready: now.saturating_duration_since(shown.since) >= TIME_TO_READ,
                allows_unanswered: self
                    .state
                    .apps
                    .as_ref()
                    .is_some_and(|a| a.allows_unanswered),
                more: self.questions.len() - 1,
            };
            let mut content = Page::new(());
            ask::draw(question, &around, &mut content);
            // Asking for one time only has fewer controls.
            if content.commands != shown.commands {
                page.commands.extend_from_slice(&content.commands);
                shown.commands = content.commands;
            }
        }
        page.send(&self.out);
    }

    /// When the buttons can be used, if they can't yet
    fn ready_at(&self) -> Option<Instant> {
        self.shown.as_ref().map(|s| s.since + TIME_TO_READ)
    }

    /// Something in the question that is there. Returns whether it was for that.
    fn asked(&mut self, kind: &str, id: &str, props: &[Prop], now: Instant) -> bool {
        let id = id.rsplit(':').next().unwrap_or(id);
        let (Some((name, number)), Some(shown)) = (id.rsplit_once('-'), &self.shown) else {
            return false;
        };
        // A click on the one before it doesn't count.
        if shown.number.to_string() != number {
            return false;
        }
        let call = shown.call;
        let is_ready = self.ready_at().is_some_and(|at| at <= now);
        let Some(question) = self.questions.get_mut(&call) else {
            return false;
        };
        let value = get(props, "value").unwrap_or_default();
        match (kind, name) {
            ("press", "allow" | "deny") if is_ready => {
                let Question {
                    connection,
                    lasts,
                    is_only_there,
                } = &*question;
                let is_only_there = *is_only_there || *lasts == snitch::Lasts::Once;
                let rule = rule_for(connection, is_only_there, name == "allow", *lasts);
                self.questions.remove(&call);
                self.service.decide(call, Some(&rule));
                // Those for once are over already.
                if rule.duration != snitch::Lasts::Once.name() {
                    self.done(Wish::Change, rule);
                    self.touch();
                }
            }
            ("change", "lasts") => question.lasts = ask::lasts(value),
            ("change", "only") => question.is_only_there = get(props, "checked") == Some("true"),
            // Nothing goes to what is behind it.
            ("press" | "pointerdown", _) => {}
            _ => return false,
        }
        self.draw(now);
        true
    }

    // -- What the orchestrator says ----------------------------------------------

    fn command(&mut self, command: Command, now: Instant) {
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
                ..
            } => {
                let is_ours = targets.iter().any(|t| is_mine(t));
                match kind.as_str() {
                    "status" if is_ours => self.status(seq, &props),
                    "change" if is_ours => {
                        if let Some(result) = self.change(seq, &props) {
                            self.answer(seq, result);
                        }
                    }
                    other => self.respond(other, seq, &[val("error", "unhandled")]),
                }
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let kind = kind.as_str();
                let (mut installers, out) = (self.installers.iter_mut(), &self.out);
                let mut handled = installers.any(|i| i.is_running() && i.event(kind, &id, out));
                if handled {
                    self.installed();
                }
                handled |= self.asked(kind, &id, &props, now);
                let handled = [val("handled", handled.to_string())];
                self.out.batch(|em| em.ack(kind, seq, &handled));
            }
            _ => {}
        }
    }

    fn input(&mut self, input: Input, now: Instant) -> bool {
        match input {
            Input::Commands(all) => {
                // What is known of the rules has words in it.
                if byo_kit::formats::is_new(&all) {
                    self.show_rules();
                    self.stale();
                    self.touch();
                }
                all.into_iter().for_each(|c| self.command(c, now));
            }
            Input::Found(found) => self.found(found),
            Input::Stale => self.stale(),
            Input::Said(said) => self.said(said, now),
            Input::Progress(at, news) => self.progress(at, news),
            Input::End => return false,
        }
        true
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let (jobs, todo) = mpsc::channel();
    let shared = Shared::default();
    let place = Place::default();
    let do_job = move |job| drop(jobs.send(job));
    let out = SharedOut::new(io::stdout());
    byo_kit::formats::observe(&out);
    let mut daemon = Daemon::new(out, Box::new(do_job), Box::new(shared.clone()));
    for (at, installer) in daemon.installers.iter_mut().enumerate() {
        let sender = sender.clone();
        installer.tell(move |news| drop(sender.send(Input::Progress(at, news))));
    }
    let (stale, found) = (sender.clone(), sender.clone());
    std::thread::spawn(move || {
        let system = System::new(move || drop(stale.send(Input::Stale)));
        incoming::run(system, &todo, |f| drop(found.send(Input::Found(f))));
    });
    if cfg!(target_os = "linux") {
        let (sender, place) = (sender.clone(), place.clone());
        std::thread::spawn(move || {
            listen::run(&shared, &place, |said| {
                sender.send(Input::Said(said)).is_ok()
            });
        });
    }
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        drop(sender.send(Input::End));
    });
    loop {
        let now = Instant::now();
        let wait = daemon
            .ready_at()
            .map(|at| at.saturating_duration_since(now));
        let wait = wait.filter(|w| !w.is_zero());
        match inputs.recv_timeout(wait.unwrap_or(Duration::from_secs(3600))) {
            Ok(input) => {
                if !daemon.input(input, Instant::now()) {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        // The buttons may be ready now.
        daemon.draw(Instant::now());
    }
    place.remove();
}

#[cfg(test)]
mod tests;

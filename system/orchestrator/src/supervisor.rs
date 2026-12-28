//! Starts the configured processes, and starts them again if they crash.
//!
//! The router keeps the state of all objects, so a compositor or daemon that is new
//! gets everything that its predecessor had.
//!
//! Each process that runs has a `process` object, by its name, for those who `#observe`
//! them. It has the flag `not-responding` while that is so.

use std::collections::HashMap;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::mpsc::{Receiver, Sender, channel};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tracing::{error, info, warn};

use byo::byo_vec;
use byo::protocol::{Command, Prop};

#[cfg(unix)]
use crate::attach::Door;
use crate::channel::{TrackedUnboundedReceiver, TrackedUnboundedSender, tracked_unbounded_channel};
use crate::config::ProcessConfig;
use crate::console::{Console, Told};
use crate::firewall::{Access, Action, Firewall, Place, Profiles, Says, is_kept};
use crate::journal::Entries;
use crate::log::Log;
use crate::people::{self, Difference, Own};
use crate::permissions::{self, App, find_program};
#[cfg(unix)]
use crate::process::attach_process;
use crate::process::{Exit, Process, ProcessId, ProcessKind, WriteMsg, signal, spawn_process};
use crate::report::{ProfileRules, Report, Runs};
use crate::router::{Router, RouterMsg};
use crate::sandbox::{self, Sandbox};
use crate::session::{self, Ask, Decision, Environment, Program, Tell, Trial};

/// How often a process may crash in a row before it counts as broken.
const MAX_CRASHES: u32 = 5;

/// After so many crashes in a row, what a process has saved may be the reason.
const MAX_CRASHES_WITH_STATE: u32 = 2;

/// The consoles of how many programs are kept after they have ended
const OLD_CONSOLES: usize = 8;

/// How long an app may take to end that loses something it could reach
const LAST_WORDS: Duration = Duration::from_secs(3);

/// How long processes may take to end when they are told to.
const END_TIMEOUT: Duration = Duration::from_secs(2);

/// How long to wait before starting processes again.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// After the first crash. It doubles with each crash that follows.
    pub first: Duration,
    /// The longest that it gets.
    pub longest: Duration,
    /// A process that ran for so long works. If it crashes, it is the first time. This has
    /// to be longer than it takes to notice that one doesn't respond.
    pub healthy: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            first: Duration::from_millis(250),
            longest: Duration::from_secs(30),
            healthy: Duration::from_secs(30),
        }
    }
}

impl Timing {
    fn delay(&self, crashes: u32) -> Duration {
        let factor = 2u32.saturating_pow(crashes.saturating_sub(1));
        self.first.saturating_mul(factor).min(self.longest)
    }
}

/// How many can wait for what others are refused
const MOST_WATCHERS: usize = 8;

/// The rules that people have added, see `people.rs`
#[derive(Default)]
struct People {
    file: Option<PathBuf>,
    owns: Vec<Own>,
    /// What is wrong with each, or nothing
    mistakes: Vec<String>,
    /// What is wrong with the file
    trouble: String,
    /// How often they were changed
    revision: u64,
    /// They don't count until the next start, as something doesn't work with them.
    is_safe: bool,
}

/// Rules that someone has to agree to, and the request for them
struct Change {
    kind: String,
    seq: u64,
    question: String,
    owns: Vec<Own>,
}

/// A request for what was refused, which waits until there is something new
struct Watcher {
    kind: String,
    seq: u64,
    after: u64,
    with_allowed: bool,
}

/// Why the orchestrator ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// All processes have ended, or an essential one that was done.
    Done,
    /// An essential process keeps crashing.
    Broken,
    /// It was told to.
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Running {
        id: ProcessId,
        system_id: Option<u32>,
        since: Instant,
        /// Someone wants it to end, so it is done after that.
        is_ending: bool,
    },
    /// It has ended, but the router may still have things of it.
    Leaving {
        id: ProcessId,
        start_at: Option<Instant>,
    },
    Waiting {
        start_at: Instant,
    },
    Ended,
}

/// The object for a process that has crashed
fn crash_id(process: ProcessId) -> String {
    format!("crash{}", process.0)
}

/// What the object of a crash says about it
fn crash_props(name: &str, exit: &Exit, system_id: Option<u32>) -> Vec<Prop> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let mut props = vec![
        Prop::val("process", format!("orchestrator:{name}")),
        Prop::val("reason", exit.reason.clone()),
        Prop::val("time", now.map_or(0, |t| t.as_secs()).to_string()),
    ];
    let number = |name: &'static str, n: Option<i32>| n.map(|n| Prop::val(name, n.to_string()));
    props.extend(number("signal", exit.signal));
    props.extend(number("code", exit.code));
    props.extend(system_id.map(|p| Prop::val("pid", p.to_string())));
    props
}

struct Service {
    config: ProcessConfig,
    console: Option<Console>,
    /// If it has no console
    log: Option<Arc<Log>>,
    state: State,
    /// In a row.
    crashes: u32,
}

impl State {
    fn after(start_at: Option<Instant>) -> Self {
        start_at.map_or(Self::Ended, |start_at| Self::Waiting { start_at })
    }
}

impl Service {
    fn new(config: ProcessConfig) -> Self {
        let start_at = Instant::now();
        Self {
            config,
            console: None,
            log: None,
            state: State::Waiting { start_at },
            crashes: 0,
        }
    }

    /// Count a crash. Returns when to start again, if at all.
    fn crashed(&mut self, now: Instant, ran_for: Duration, timing: &Timing) -> Option<Instant> {
        if ran_for >= timing.healthy {
            self.crashes = 0;
        }
        self.crashes += 1;
        let broken = self.config.essential && self.crashes >= MAX_CRASHES;
        (self.config.restart && !broken).then(|| now + timing.delay(self.crashes))
    }
}

pub struct Supervisor {
    firewall: Firewall,
    services: Vec<Service>,
    timing: Timing,
    id: ProcessId,
    next_id: u32,
    router_tx: TrackedUnboundedSender<RouterMsg>,
    exit_tx: UnboundedSender<Exit>,
    exit_rx: UnboundedReceiver<Exit>,
    end: Option<End>,
    /// What the router sends to the orchestrator itself.
    inbox: TrackedUnboundedReceiver<WriteMsg>,
    inbox_tx: TrackedUnboundedSender<WriteMsg>,
    environment: Environment,
    /// What programs write to their consoles
    written: (Sender<Told>, Receiver<Told>),
    /// Those of programs that have ended, the last one at the end
    old_consoles: VecDeque<(ProcessId, String, Console)>,
    /// What services wrote that have crashed, and how they ended
    old_logs: VecDeque<(ProcessId, String, Arc<Log>)>,
    #[cfg(unix)]
    door: Option<(Door, Profiles)>,
    /// Those that came through it, and how many there were
    attached: Vec<(ProcessId, String)>,
    guests: u32,
    /// Sandboxes don't work here, although it looked like they would.
    has_no_sandbox: bool,
    /// Those that have to be gone by then
    leaving: Vec<(ProcessId, Instant)>,
    people: People,
    change: Option<Change>,
    /// For the IDs of questions
    changes: u64,
    watchers: Vec<Watcher>,
}

impl Supervisor {
    /// `next_id` is the first process ID that isn't in use. The supervisor itself has it.
    pub fn new(
        processes: Vec<ProcessConfig>,
        timing: Timing,
        next_id: u32,
        router_tx: TrackedUnboundedSender<RouterMsg>,
    ) -> Self {
        let (exit_tx, exit_rx) = unbounded_channel();
        let (inbox_tx, inbox) = tracked_unbounded_channel("write-orchestrator", 512, 256);
        Self {
            firewall: Firewall::built_in(),
            services: processes.into_iter().map(Service::new).collect(),
            timing,
            id: ProcessId(next_id),
            next_id: next_id + 1,
            router_tx,
            exit_tx,
            exit_rx,
            end: None,
            inbox,
            inbox_tx,
            environment: Environment::default(),
            written: channel(16),
            old_consoles: VecDeque::new(),
            old_logs: VecDeque::new(),
            #[cfg(unix)]
            door: None,
            attached: Vec::new(),
            guests: 0,
            has_no_sandbox: false,
            leaving: Vec::new(),
            people: People::default(),
            change: None,
            changes: 0,
            watchers: Vec::new(),
        }
    }

    /// Have more rules than those that are there anyway. Before those of people.
    pub fn guard(&mut self, firewall: Firewall) {
        self.firewall = Firewall::built_in().with(firewall);
    }

    /// Have the rules that people have added, which are in this file. If it `is_safe`, they are only
    /// shown. Nothing in it can keep us from going on.
    pub fn listen_to_people(&mut self, file: Option<PathBuf>, is_safe: bool) {
        let content = file.as_ref().map(std::fs::read_to_string);
        let (owns, trouble) = match content {
            Some(Ok(content)) => people::read(&content),
            Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => (Vec::new(), e.to_string()),
            _ => (Vec::new(), String::new()),
        };
        if !trouble.is_empty() {
            error!("not all rules of people can be used: {trouble}");
        }
        self.people = People {
            file,
            trouble,
            is_safe,
            ..People::default()
        };
        self.have_people(owns);
        for (own, mistake) in self.people.owns.iter().zip(&self.people.mistakes) {
            if !mistake.is_empty() {
                error!("a rule for '{}' isn't used: {mistake}", own.subject());
            }
        }
        if is_safe {
            warn!("the rules of people don't count until the next start");
        }
    }

    fn have_people(&mut self, owns: Vec<Own>) {
        self.people.mistakes = self.firewall.set_people(&owns);
        if self.people.is_safe {
            self.firewall.set_people(&[]);
        }
        self.people.owns = owns;
    }

    fn access(
        &self,
        name: &str,
        app: Option<App>,
        rules: &[String],
        profiles: &Profiles,
    ) -> Access {
        access_by(&self.firewall, name, app, rules, profiles)
    }

    /// What a service may do, by the name of its process
    fn access_of(&self, name: &str) -> Option<Access> {
        let service = self.services.iter().find(|s| s.config.name == name)?;
        let config = &service.config;
        Some(self.access(name, config.app.clone(), &config.rules, &config.profile))
    }

    /// The same for all that run, with these rules
    fn access_with(&self, firewall: &Firewall, name: &str, app: Option<App>) -> Access {
        let service = self.services.iter().find(|s| s.config.name == name);
        if let Some(config) = service.map(|s| &s.config) {
            let app = config.app.clone();
            return access_by(firewall, name, app, &config.rules, &config.profile);
        }
        access_by(firewall, name, app, &[], &self.guest_profiles(name))
    }

    /// The profiles of a program that has attached itself
    fn guest_profiles(&self, name: &str) -> Profiles {
        let is_guest = self.attached.iter().any(|(_, n)| n == name);
        #[cfg(unix)]
        let profiles = self.door.as_ref().map(|(_, p)| p.clone());
        #[cfg(not(unix))]
        let profiles: Option<Profiles> = None;
        profiles.filter(|_| is_guest).unwrap_or_default()
    }

    /// The rules are others now, for everything that runs already, too.
    fn refresh(&self, router: &mut Router) {
        for (id, name) in router.guarded() {
            let app = router.app_of(id).map(|a| App::clone(&a));
            router.set_access(id, self.access_with(&self.firewall, &name, app));
        }
    }

    /// Let programs attach themselves. All that start from here are told where.
    #[cfg(unix)]
    pub fn attach_at(&mut self, door: Door, profiles: Profiles) {
        info!(
            "programs can attach themselves at {}",
            door.path().display()
        );
        self.door = Some((door, profiles));
    }

    #[cfg(unix)]
    async fn guest(door: Option<&(Door, Profiles)>) -> tokio::net::UnixStream {
        match door {
            Some((door, _)) => door.accept().await,
            None => std::future::pending().await,
        }
    }

    #[cfg(unix)]
    fn attach(&mut self, stream: tokio::net::UnixStream, router: &mut Router) {
        let id = ProcessId(self.next_id);
        self.next_id += 1;
        // Nobody else ever gets the same, nor what was saved for it.
        self.guests += 1;
        let name = format!("{}{}", crate::attach::PREFIX, self.guests);
        let pid = stream.peer_cred().ok().and_then(|c| c.pid());
        info!("'{name}' has attached itself (process {pid:?})");
        let router_tx = self.router_tx.clone();
        let profiles = self
            .door
            .as_ref()
            .map(|(_, p)| p.clone())
            .unwrap_or_default();
        // An app doesn't get around what was decided about it by coming back this way.
        let app = pid.and_then(|p| self.app_of_group(p));
        let access = self.access(&name, app, &[], &profiles);
        let process = attach_process(id, name.clone(), stream, access, router_tx);
        router.add_process(process);
        let mut props = vec![Prop::flag("attached")];
        props.extend(pid.map(|p| Prop::val("pid", p.to_string())));
        self.announce(router, byo_vec! { +process {name.as_str()} {..props} });
        self.attached.push((id, name));
    }

    /// The app that has started a process, if that hasn't left its group
    #[cfg(unix)]
    fn app_of_group(&self, pid: libc::pid_t) -> Option<App> {
        // SAFETY: This only returns a number.
        let group = u32::try_from(unsafe { libc::getpgid(pid) }).ok()?;
        let mut services = self.services.iter();
        services.find_map(|s| match s.state {
            State::Running {
                system_id: Some(id),
                ..
            } if id == group => s.config.app.clone(),
            _ => None,
        })
    }

    fn forget_guests(&mut self, router: &mut Router) {
        let is_gone = |(id, _): &mut (ProcessId, String)| !router.has_process(*id);
        let gone: Vec<_> = self.attached.extract_if(.., is_gone).collect();
        for (_, name) in gone {
            info!("'{name}' is gone");
            self.announce(router, byo_vec! { -process {name.as_str()} });
            router.forget_saved(&name);
        }
    }

    /// Run everything until there is nothing left to run, or until `stop`.
    pub async fn run(
        mut self,
        router: &mut Router,
        router_rx: &mut TrackedUnboundedReceiver<RouterMsg>,
        stop: impl Future<Output = ()>,
    ) -> End {
        router.add_process(Process {
            id: self.id,
            name: "orchestrator".into(),
            kind: ProcessKind::InProcess,
            access: Access::all(),
            tx: self.inbox_tx.clone(),
        });
        match self.firewall.permissions() {
            Ok(kinds) => router.permissions.set_kinds(kinds),
            // The configuration was checked for this.
            Err(e) => error!("{e}"),
        }
        self.announce(router, byo_vec! { #observe environment +session session });
        tokio::pin!(stop);
        let end = tokio::select! {
            end = self.supervise(router, router_rx) => end,
            () = &mut stop => End::Stopped,
        };
        self.end_all().await;
        router.permissions.save();
        end
    }

    /// End all processes that are left.
    async fn end_all(&mut self) {
        for force in [false, true] {
            for service in &self.services {
                if let State::Running {
                    system_id: Some(system_id),
                    ..
                } = service.state
                {
                    signal(system_id, force);
                }
            }
            let ended = async {
                let is_running = |s: &Service| matches!(s.state, State::Running { .. });
                while self.services.iter().any(is_running)
                    && let Some(exit) = self.exit_rx.recv().await
                {
                    let is_it = |s: &&mut Service| matches!(s.state, State::Running { id, .. } if id == exit.process);
                    if let Some(service) = self.services.iter_mut().find(is_it) {
                        service.state = State::Ended;
                    }
                }
            };
            if tokio::time::timeout(END_TIMEOUT, ended).await.is_ok() {
                return;
            }
        }
    }

    async fn supervise(
        &mut self,
        router: &mut Router,
        router_rx: &mut TrackedUnboundedReceiver<RouterMsg>,
    ) -> End {
        let mut ticks = tokio::time::interval(Duration::from_secs(1));
        loop {
            self.react_to_stuck(router);
            self.start_due(router, Instant::now());
            self.forget_guests(router);
            self.end_overdue(Instant::now());
            self.forget_change(router);
            if let Some(end) = self.end {
                return end;
            }
            // Nothing is worth running just for something that is broken.
            let alive = self.services.iter().any(|s| match s.state {
                State::Running { .. } => true,
                State::Leaving { start_at, .. } => start_at.is_some() && s.crashes < MAX_CRASHES,
                State::Waiting { .. } => s.crashes < MAX_CRASHES,
                State::Ended => false,
            });
            if !alive && !router.has_processes() {
                return End::Done;
            }
            let next_start = self.next_start();
            #[cfg(unix)]
            let guest = Self::guest(self.door.as_ref());
            #[cfg(not(unix))]
            let guest = std::future::pending::<()>();
            tokio::select! {
                Some(msg) = router_rx.recv() => router.handle(msg).await,
                Some(msg) = self.inbox.recv() => self.receive(msg, router),
                Some(exit) = self.exit_rx.recv() => {
                    self.end_console(&exit, router);
                    self.exited(exit, Instant::now());
                }
                stream = guest => {
                    #[cfg(unix)]
                    self.attach(stream, router);
                    #[cfg(not(unix))]
                    let () = stream;
                }
                Some(written) = self.written.1.recv() => self.add_output(written, router),
                now = ticks.tick() => {
                    router.check_timeouts(now.into_std());
                    self.tell_watchers(router);
                }
                () = tokio::time::sleep_until(next_start.unwrap_or_else(Instant::now).into()),
                    if next_start.is_some() => {}
            }
        }
    }

    fn add_output(&mut self, (process, news): Told, router: &mut Router) {
        let mut running = self.services.iter_mut();
        let running = running.find_map(|s| match s.state {
            State::Running { id, .. } | State::Leaving { id, .. } if id == process => {
                s.console.as_mut()
            }
            _ => None,
        });
        let mut old = self.old_consoles.iter_mut();
        let old = || old.find(|(id, ..)| *id == process).map(|(.., c)| c);
        if let Some(console) = running.or_else(old) {
            console.add(news);
            let answers = console.answers();
            self.answer_all("output", answers, router);
        }
    }

    /// The console of a process, also if it has ended a short while ago, or the one of a crash
    fn console(&mut self, name: &str) -> Option<&mut Console> {
        let mut running = self.services.iter_mut().filter(|s| s.config.name == name);
        let running = running.find_map(|s| s.console.as_mut());
        let mut old = self.old_consoles.iter_mut().rev();
        running.or_else(|| {
            old.find(|(id, n, _)| n == name || crash_id(*id) == name)
                .map(|(.., c)| c)
        })
    }

    fn answer_all(&self, kind: &str, answers: Vec<(u64, Vec<Prop>)>, router: &mut Router) {
        for (seq, props) in answers {
            self.announce(router, vec![session::answer(kind, seq, props)]);
        }
    }

    /// Show which processes don't respond, and end those that are to run again.
    fn react_to_stuck(&self, router: &mut Router) {
        for (process, is_stuck) in router.liveness.take_changes() {
            let service = self.services.iter().find_map(|s| match s.state {
                State::Running { id, system_id, .. } if id == process => Some((s, system_id)),
                _ => None,
            });
            let Some((service, system_id)) = service else {
                if let Some((_, name)) = self.attached.iter().find(|(id, _)| *id == process) {
                    let name = name.as_str();
                    let commands = match is_stuck {
                        true => byo_vec! { @process {name} not-responding },
                        false => byo_vec! { @process {name} ~not-responding },
                    };
                    self.announce(router, commands);
                }
                continue;
            };
            let name = service.config.name.as_str();
            if !is_stuck {
                info!("'{name}' responds again");
                self.announce(router, byo_vec! { @process {name} ~not-responding });
                continue;
            }
            warn!("'{name}' doesn't respond");
            self.announce(router, byo_vec! { @process {name} not-responding });
            if service.config.restart
                && let Some(system_id) = system_id
            {
                signal(system_id, true);
            }
        }
    }

    fn announce(&self, router: &mut Router, commands: Vec<Command>) {
        let from = self.id;
        router.handle_now(RouterMsg::Byo { from, commands });
    }

    fn receive(&mut self, msg: WriteMsg, router: &mut Router) {
        let WriteMsg::Byo(commands) = msg else {
            return;
        };
        let asked: Vec<_> = commands.iter().filter_map(session::ask).collect();
        let mut may = HashMap::new();
        let mut environment = std::mem::take(&mut self.environment);
        let mut may_set = |client: &str, variable: &str| {
            let access = may
                .entry(client.to_owned())
                .or_insert_with(|| self.access_of(client));
            let access = access.as_ref();
            access.is_some_and(|a| a.may(client, Action::Set, variable, "", ""))
        };
        environment.update(&commands, &mut may_set);
        self.environment = environment;
        for (process, tell) in commands.iter().filter_map(session::tell) {
            match (self.console(&process), tell) {
                (Some(console), Tell::Type(data)) => console.type_in(data),
                (Some(console), Tell::Size(cols, rows)) => console.resize(cols, rows),
                (None, _) => {}
            }
        }
        for (kind, seq, asked) in asked {
            if let Ok(Ask::Output { process, from }) = &asked
                && let Some(console) = self.console(process)
            {
                console.wait(seq, *from);
                let answers = console.answers();
                self.answer_all(&kind, answers, router);
                continue;
            }
            if let Ok(Ask::Output { process, from }) = &asked
                && let Some(props) = self.old_log(process, *from)
            {
                self.answer_all(&kind, vec![(seq, props)], router);
                continue;
            }
            let sender = router.who_asked(self.id, &kind, seq);
            let sender = self.services.iter().find_map(|s| {
                let is_it = matches!(s.state, State::Running { id, .. } if Some(id) == sender);
                is_it.then(|| s.config.name.clone())
            });
            let is_asker = sender.as_deref() == Some(permissions::ASKER);
            let asked_by = sender.clone().unwrap_or_default();
            let may = sender.is_some_and(|name| {
                let access = self.access_of(&name);
                let what = match &asked {
                    Ok(Ask::Start(program)) => (Action::Start, program.file()),
                    Ok(Ask::End { process, .. }) => {
                        (Action::End, process.clone().unwrap_or_default())
                    }
                    // The router has asked for these.
                    Ok(
                        Ask::Output { .. }
                        | Ask::Decide(_)
                        | Ask::Rules
                        | Ask::ChangeRules { .. }
                        | Ask::Try(_)
                        | Ask::Refused { .. },
                    )
                    | Err(_) => return true,
                };
                access.is_some_and(|a| a.may(&name, what.0, &what.1, "", ""))
            });
            let done = match asked {
                Ok(_) if !may => Err("not-allowed".to_owned()),
                Ok(Ask::Start(program)) => self.start_program(program, router),
                Ok(Ask::End { process, force }) => {
                    self.end_program(process.as_deref(), force, router)
                }
                // Only a person in front of the question can agree to that, and it is there only.
                Ok(Ask::Decide(Decision::Answer { question, answer }))
                    if question.contains(people::QUESTION) =>
                {
                    match is_asker {
                        true => self.decide_rules(&question, &answer, router),
                        false => Err("not-allowed".to_owned()),
                    }
                }
                Ok(Ask::Decide(decision)) => self.decide(decision, router),
                Ok(Ask::Rules) => self.report(router),
                Ok(Ask::Try(trial)) => self.try_rule(&trial, router),
                Ok(Ask::ChangeRules { rules, revision }) => {
                    match self.plan_change(&rules, revision, router) {
                        Ok(None) => Ok(vec![Prop::val("revision", revision.to_string())]),
                        Ok(Some((owns, difference))) => {
                            let request = (kind, seq);
                            self.ask_people(request, &asked_by, owns, &difference, router);
                            continue;
                        }
                        Err(e) => Err(e),
                    }
                }
                Ok(Ask::Refused {
                    after,
                    with_allowed,
                }) if self.watchers.len() < MOST_WATCHERS => {
                    self.watchers.push(Watcher {
                        kind,
                        seq,
                        after,
                        with_allowed,
                    });
                    continue;
                }
                Ok(Ask::Refused { .. }) => Err("busy".to_owned()),
                Ok(Ask::Output { .. }) => Err("not-found".to_owned()),
                Err(e) => Err(e.to_owned()),
            };
            let props = match done {
                Ok(props) => props,
                Err(e) => vec![Prop::val("error", e)],
            };
            self.announce(router, vec![session::answer(&kind, seq, props)]);
        }
    }

    /// Start a program that someone has asked for. It doesn't start again by itself.
    fn start_program(
        &mut self,
        program: Program,
        router: &mut Router,
    ) -> Result<Vec<Prop>, String> {
        let path = program.command.first().and_then(|word| find_program(word));
        let app = App::new(&program.name, path.as_deref());
        let is_free = |name: &str| self.services.iter().all(|s| s.config.name != name);
        let more = (2..).map(|n| format!("{}-{n}", app.id));
        let mut names = std::iter::once(app.id.clone()).chain(more);
        let name = names.find(|n| is_free(n)).expect("there are enough");
        let mut words = program.command.into_iter();
        let word = words.next().unwrap_or_default();
        // What we have looked at is what has to run, even if it gets another `PATH`.
        let first = match app.is_ours {
            true => app.program.clone(),
            false => word,
        };
        let config = ProcessConfig {
            name: name.clone(),
            command: shlex::try_quote(&first)
                .map_err(|e| e.to_string())?
                .into_owned(),
            args: words.collect(),
            folder: program.folder,
            env: program.environment.into_iter().collect(),
            foreign: program.is_foreign,
            has_console: true,
            sandbox: program.sandbox,
            app: Some(app),
            ..Default::default()
        };
        self.services.push(Service::new(config));
        match self.start(self.services.len() - 1, router, Instant::now()) {
            Ok(()) => Ok(vec![Prop::val("process", format!("orchestrator:{name}"))]),
            Err(e) => {
                self.services.pop();
                Err(e.to_string())
            }
        }
    }

    /// Someone has answered a question, or changed something in the settings.
    fn decide(&mut self, decision: Decision, router: &mut Router) -> Result<Vec<Prop>, String> {
        let answered = match decision {
            Decision::Answer { question, answer } => {
                router.permissions.answer(&question, &answer)?
            }
            Decision::Choice {
                app,
                permission,
                allowed,
                end,
            } => {
                let kind = router.permissions.kind(&permission);
                let is_outside = kind.is_some_and(|k| k.is_sandbox);
                let running = match is_outside || permission == permissions::SANDBOX {
                    true => self.running(&app),
                    false => Vec::new(),
                };
                // Nothing can change the sandbox of a program that runs.
                if !running.is_empty() && !end {
                    return Err("running".into());
                }
                let answered = router.permissions.choose(&app, &permission, allowed)?;
                for (process, name) in running {
                    self.end_program(Some(&name), false, router)?;
                    self.leaving.push((process, Instant::now() + LAST_WORDS));
                }
                answered
            }
        };
        router.decided(answered);
        Ok(Vec::new())
    }

    // -- The rules of people ----------------------------------------------------

    /// All that there is to know about the rules
    fn report(&self, router: &Router) -> Result<Vec<Prop>, String> {
        let runs = |name: &str, app: Option<&App>, rules: &[String], own: &Profiles| {
            let order = self.firewall.order(name, own);
            let order = order.map(|(o, _)| o).unwrap_or_default().into_iter();
            Runs {
                name: name.to_owned(),
                app: app.map(|a| a.id.clone()).unwrap_or_default(),
                program: app.map(|a| a.program.clone()).unwrap_or_default(),
                is_ours: app.is_none_or(|a| a.is_ours),
                is_kept: is_kept(name, app, own),
                profiles: order.map(str::to_owned).collect(),
                matched: self.firewall.matching(name).cloned().collect(),
                rules: rules.to_vec(),
                ..Runs::default()
            }
        };
        let mut programs = Vec::new();
        for service in &self.services {
            let config = &service.config;
            let app = config.app.as_ref();
            programs.push(Runs {
                is_running: matches!(service.state, State::Running { .. }),
                is_configured: app.is_none(),
                ..runs(&config.name, app, &config.rules, &config.profile)
            });
        }
        for (id, name) in &self.attached {
            let app = router.app_of(*id);
            programs.push(Runs {
                is_running: true,
                is_ours: false,
                ..runs(name, app.as_deref(), &[], &self.guest_profiles(name))
            });
        }
        let profiles = self.firewall.profiles().iter();
        let profiles = profiles.map(|(name, profile)| ProfileRules {
            name: name.clone(),
            include: profile.include.clone(),
            rules: profile.rules.clone(),
        });
        let file = self.people.file.as_ref();
        let report = Report {
            revision: self.people.revision,
            log_only: self.firewall.log_only,
            is_safe: self.people.is_safe,
            file: file.map_or(String::new(), |f| f.display().to_string()),
            trouble: self.people.trouble.clone(),
            types: router.known_types(),
            mistakes: self.people.mistakes.clone(),
            sets: self.firewall.sets().clone(),
            rule: self.people.owns.clone(),
            program: programs,
            profile: profiles.collect(),
        };
        let content = toml::to_string(&report).map_err(|e| e.to_string())?;
        Ok(vec![Prop::val("content", content)])
    }

    /// What would happen if a program did something, and which rule says that
    fn try_rule(&self, trial: &Trial, router: &Router) -> Result<Vec<Prop>, String> {
        let action = Action::named(&trial.action).ok_or("invalid")?;
        let mut firewall = self.firewall.clone();
        if let Some(rules) = &trial.rules {
            let owns = people::read_new(rules, &firewall)?;
            firewall.set_people(&owns);
        }
        let id = router
            .guarded()
            .into_iter()
            .find(|(_, n)| *n == trial.process);
        let id = id.map(|(id, _)| id);
        let app = id.and_then(|id| router.app_of(id));
        let access = self.access_with(&firewall, &trial.process, app.map(|a| App::clone(&a)));
        let Trial { what, part, of, .. } = trial;
        let answer = |allowed: &str, by: &str| {
            vec![
                Prop::val("allowed", allowed.to_owned()),
                Prop::val("by", by.to_owned()),
            ]
        };
        let to_others = matches!(action, Action::Event | Action::Ask);
        if to_others && *of == trial.process && part != "screenshot" {
            return Ok(answer("true", "own"));
        }
        let says = access.says(action, what, part, of);
        // Without a process, only what was said for longer is known.
        let id = id.unwrap_or(ProcessId(u32::MAX));
        if let Some(app) = &access.app
            && says != Says::Own(false)
            && let Some(kind) = router.permissions.covering(action, what, part, of)
        {
            let is_asked = !app.is_ours && !matches!(says, Says::Own(_));
            let allowed = match router.permissions.choice(app, id, kind) {
                Some(true) => Some("true"),
                Some(false) => Some("false"),
                None => is_asked.then_some("ask"),
            };
            if let Some(allowed) = allowed {
                let mut answer = answer(allowed, "permission");
                answer.push(Prop::val("permission", kind.name.clone()));
                return Ok(answer);
            }
        }
        let allowed = says.allows().to_string();
        let Some(rule) = access.deciding(action, what, part, of) else {
            return Ok(answer(&allowed, "nothing"));
        };
        let (by, profile) = match &rule.place {
            Place::Process => ("process", ""),
            Place::Profile(name) => ("profile", name.as_str()),
            Place::People => ("people", ""),
        };
        let mut answer = answer(&allowed, by);
        answer.push(Prop::val("rule", rule.text.clone()));
        if !profile.is_empty() {
            answer.push(Prop::val("profile", profile.to_owned()));
        }
        Ok(answer)
    }

    /// What a request for other rules would change, or `None` if nothing
    fn plan_change(
        &self,
        rules: &str,
        revision: u64,
        router: &Router,
    ) -> Result<Option<(Vec<Own>, Difference)>, String> {
        if self.change.is_some() {
            return Err("busy".into());
        }
        // It was made from others than those that are there now.
        if revision != self.people.revision {
            return Err("changed".into());
        }
        let owns = people::read_new(rules, &self.firewall)?;
        let difference = Difference::of(&self.people.owns, &owns, &self.firewall);
        if difference.is_empty() {
            return Ok(None);
        }
        if self.people.file.is_none() {
            return Err("not-saved".into());
        }
        if !router.can_ask(people::QUESTION) {
            return Err("nobody-to-ask".into());
        }
        Ok(Some((owns, difference)))
    }

    /// Have `byo-permissions` show what would change. Everything in the question is from us.
    fn ask_people(
        &mut self,
        (kind, seq): (String, u64),
        asked_by: &str,
        owns: Vec<Own>,
        difference: &Difference,
        router: &mut Router,
    ) {
        self.changes += 1;
        let question = format!("{}{}", people::QUESTION, self.changes);
        let service = self.services.iter().find(|s| s.config.name == asked_by);
        let app = service.and_then(|s| s.config.app.as_ref());
        let warnings = difference.risks.iter().map(|r| people::in_words(r));
        let mut props = vec![
            Prop::val("app", app.map_or(asked_by, |a| &a.id).to_owned()),
            Prop::val("program", app.map_or("", |a| &a.program).to_owned()),
            Prop::val("added", difference.added.join("\n")),
            Prop::val("removed", difference.removed.join("\n")),
            Prop::val("risks", difference.risks.join(" ")),
            Prop::val("warnings", warnings.collect::<Vec<_>>().join("\n")),
        ];
        props.extend(difference.is_moved.then(|| Prop::flag("moved")));
        let shown = Command::Upsert {
            kind: people::QUESTION.into(),
            id: question.as_str().into(),
            props,
        };
        self.announce(router, vec![shown]);
        self.change = Some(Change {
            kind,
            seq,
            question,
            owns,
        });
    }

    /// Someone has answered the question about other rules. Nothing but `allow` changes any.
    fn decide_rules(
        &mut self,
        question: &str,
        answer: &str,
        router: &mut Router,
    ) -> Result<Vec<Prop>, String> {
        let id = question.strip_prefix("orchestrator:").unwrap_or(question);
        let change = self.change.take_if(|c| c.question == id);
        let change = change.ok_or("not-found")?;
        self.announce(router, vec![no_question(&change.question)]);
        let done = match answer {
            "allow" => self.save_rules(change.owns, router),
            _ => Err("not-allowed"),
        };
        let props = match done {
            Ok(()) => vec![Prop::val("revision", self.people.revision.to_string())],
            Err(e) => vec![Prop::val("error", e)],
        };
        let answer = session::answer(&change.kind, change.seq, props);
        self.announce(router, vec![answer]);
        Ok(Vec::new())
    }

    fn save_rules(&mut self, owns: Vec<Own>, router: &mut Router) -> Result<(), &'static str> {
        let file = self.people.file.as_ref().ok_or("not-saved")?;
        if let Err(e) = people::save(file, &owns) {
            error!("can't save rules in {}: {e}", file.display());
            return Err("not-saved");
        }
        info!(
            "someone has changed the rules, there are {} now",
            owns.len()
        );
        self.people.trouble.clear();
        self.people.revision += 1;
        self.have_people(owns);
        self.refresh(router);
        Ok(())
    }

    /// Whoever wanted other rules may be gone before someone has answered.
    fn forget_change(&mut self, router: &mut Router) {
        let is_gone = |c: &mut Change| router.who_asked(self.id, &c.kind, c.seq).is_none();
        if let Some(change) = self.change.take_if(is_gone) {
            self.announce(router, vec![no_question(&change.question)]);
        }
    }

    /// Say what was refused since the last time, once a second at most.
    fn tell_watchers(&mut self, router: &mut Router) {
        let id = self.id;
        self.watchers
            .retain(|w| router.who_asked(id, &w.kind, w.seq).is_some());
        let journal = Arc::clone(&self.firewall.journal);
        journal.want_allowed(self.watchers.iter().any(|w| w.with_allowed));
        let mut answers = Vec::new();
        self.watchers.retain(|w| {
            let (entry, last) = journal.after(w.after, w.with_allowed);
            if entry.is_empty() {
                return true;
            }
            let content = toml::to_string(&Entries { entry }).unwrap_or_default();
            let props = vec![
                Prop::val("content", content),
                Prop::val("last", last.to_string()),
            ];
            answers.push(session::answer(&w.kind, w.seq, props));
            false
        });
        for answer in answers {
            self.announce(router, vec![answer]);
        }
    }

    /// The processes of an app
    fn running(&self, app: &str) -> Vec<(ProcessId, String)> {
        let services = self.services.iter();
        let running = services.filter_map(|s| match s.state {
            State::Running { id, .. } if s.config.app.as_ref().is_some_and(|a| a.id == app) => {
                Some((id, s.config.name.clone()))
            }
            _ => None,
        });
        running.collect()
    }

    fn end_overdue(&mut self, now: Instant) {
        let overdue = self.leaving.extract_if(.., |(_, at)| *at <= now);
        for (process, _) in overdue {
            for service in &self.services {
                if let State::Running {
                    id,
                    system_id: Some(system_id),
                    ..
                } = service.state
                    && id == process
                {
                    signal(system_id, true);
                }
            }
        }
    }

    /// The sandbox that a process should have, if any. What it is like is shown in the settings.
    fn sandbox(&self, config: &ProcessConfig, router: &mut Router) -> Option<Sandbox> {
        let name = &config.name;
        let wanted = self.firewall.sandbox_for(name);
        let wanted = wanted.or(config.sandbox.as_deref())?;
        let Some(profile) = self.firewall.sandbox(wanted) else {
            warn!("there is no sandbox '{wanted}', so '{name}' has none");
            return None;
        };
        let word = shlex::split(&config.command)?.into_iter().next()?;
        let program = find_program(&word)?;
        if config.foreign || sandbox::has_its_own(&program) {
            // It couldn't reach its display.
            warn!("'{name}' can't be in the sandbox '{wanted}', as it needs what that keeps away");
            return None;
        }
        let app = config.app.as_ref();
        if let Some(app) = app
            && !router.permissions.wants_sandbox(app)
        {
            info!("'{name}' isn't in a sandbox, as someone wants it that way");
            router.permissions.has_sandbox(app, "off", String::new());
            return None;
        }
        let has = |what| app.is_some_and(|a| router.permissions.has_outside(a, what));
        let plan = profile.plan(&program, has("files"), has("network"));
        let sandbox = Sandbox::new(&plan, self.firewall.mac_sandbox);
        let report = &sandbox.report;
        match self.has_no_sandbox || report.keeps.is_empty() {
            true => warn!("'{name}' has no sandbox, as this system can't have any"),
            false if report.lacks.is_empty() => info!("'{name}' is in a sandbox"),
            false => warn!(
                "the sandbox of '{name}' doesn't hold everything here: {}",
                report.lacks.join(", ")
            ),
        }
        if self.has_no_sandbox {
            self.show_no_sandbox(&sandbox, app, router);
            return None;
        }
        if let Some(app) = app {
            let lacks = report.lacks.join(" ");
            router.permissions.has_sandbox(app, report.state(), lacks);
        }
        Some(sandbox)
    }

    fn show_no_sandbox(&self, sandbox: &Sandbox, app: Option<&App>, router: &mut Router) {
        if let Some(app) = app {
            let all = sandbox.report.keeps.iter().chain(&sandbox.report.lacks);
            let all: Vec<&str> = all.copied().collect();
            router.permissions.has_sandbox(app, "none", all.join(" "));
        }
    }

    fn end_program(
        &mut self,
        name: Option<&str>,
        force: bool,
        router: &mut Router,
    ) -> Result<Vec<Prop>, String> {
        let Some(name) = name else {
            info!("told to end");
            self.end = Some(End::Stopped);
            return Ok(Vec::new());
        };
        if let Some((process, _)) = self.attached.iter().find(|(_, n)| n == name) {
            // Its input ends, which is when it should, too.
            let process = *process;
            router.handle_now(RouterMsg::Disconnected { process });
            return Ok(Vec::new());
        }
        let service = self.services.iter_mut().find(|s| s.config.name == name);
        match service.map(|s| &mut s.state) {
            Some(State::Running {
                system_id,
                is_ending,
                ..
            }) => {
                *is_ending = true;
                if let Some(system_id) = system_id {
                    signal(*system_id, force);
                }
            }
            Some(state @ State::Waiting { .. }) => *state = State::Ended,
            Some(State::Leaving { start_at, .. }) => *start_at = None,
            Some(State::Ended) | None => return Err("not-found".into()),
        }
        Ok(Vec::new())
    }

    fn next_start(&self) -> Option<Instant> {
        let starts = self.services.iter().filter_map(|s| match s.state {
            State::Waiting { start_at } => Some(start_at),
            _ => None,
        });
        starts.min()
    }

    fn end_console(&mut self, exit: &Exit, router: &mut Router) {
        let service = self.services.iter_mut().find_map(|s| match s.state {
            State::Running {
                id,
                is_ending,
                system_id,
                ..
            } if id == exit.process => Some((s, is_ending, system_id)),
            _ => None,
        });
        let Some((service, is_ending, system_id)) = service else {
            return;
        };
        let name = service.config.name.clone();
        let Some(mut console) = service.console.take() else {
            let mut props = crash_props(&name, exit, system_id);
            if service.config.app.is_none() {
                props.push(Prop::flag("service"));
            }
            if service.config.restart {
                props.push(Prop::flag("restarts"));
            }
            let log = service.log.take();
            if let Some(log) = log.filter(|_| !exit.success && !is_ending) {
                if let Some(pid) = system_id.filter(|_| exit.has_core) {
                    log.clone().trace(pid);
                }
                self.keep_log(exit, props, log, router);
            }
            return;
        };
        // What it wrote last may still be on its way.
        while let Ok((id, news)) = self.written.1.try_recv() {
            match id == exit.process {
                true => console.add(news),
                false => self.add_output((id, news), router),
            }
        }
        let is_done = exit.success || is_ending;
        console.end(match is_done {
            true => "done".to_owned(),
            false => exit.reason.clone(),
        });
        console.wait_for_rest(exit.process, self.written.0.clone());
        if exit.has_core && !is_done {
            console.trace(exit.process, self.written.0.clone());
        }
        let answers = console.answers();
        self.answer_all("output", answers, router);
        if !is_done {
            let props = crash_props(&name, exit, system_id);
            let id = crash_id(exit.process);
            self.announce(router, byo_vec! { +crash {id.as_str()} {..props} });
        }
        self.old_consoles.push_back((exit.process, name, console));
        if self.old_consoles.len() > OLD_CONSOLES
            && let Some((process, ..)) = self.old_consoles.pop_front()
        {
            let id = crash_id(process);
            self.announce(router, byo_vec! { -crash {id.as_str()} });
        }
    }

    /// Say that a service has crashed, and keep what it wrote for a while.
    fn keep_log(&mut self, exit: &Exit, props: Vec<Prop>, log: Arc<Log>, router: &mut Router) {
        let id = crash_id(exit.process);
        self.announce(router, byo_vec! { +crash {id.as_str()} {..props} });
        self.old_logs
            .push_back((exit.process, exit.reason.clone(), log));
        if self.old_logs.len() > OLD_CONSOLES
            && let Some((process, ..)) = self.old_logs.pop_front()
        {
            let id = crash_id(process);
            self.announce(router, byo_vec! { -crash {id.as_str()} });
        }
    }

    /// What a service wrote before the crash with this ID
    fn old_log(&self, crash: &str, from: u64) -> Option<Vec<Prop>> {
        let mut logs = self.old_logs.iter();
        let (_, reason, log) = logs.find(|(id, ..)| crash_id(*id) == crash)?;
        Some(log.answer(from, reason))
    }

    fn exited(&mut self, exit: Exit, now: Instant) {
        let service = self.services.iter_mut().find_map(|s| match s.state {
            State::Running {
                id,
                since,
                is_ending,
                ..
            } if id == exit.process => Some((s, since, is_ending)),
            _ => None,
        });
        let Some((service, since, is_ending)) = service else {
            return;
        };
        let name = service.config.name.clone();
        let is_done = exit.success || is_ending;
        let start_at = if is_done {
            info!("'{name}' has ended");
            None
        } else {
            warn!("'{name}' has crashed ({})", exit.reason);
            service.crashed(now, now - since, &self.timing)
        };
        service.state = State::Leaving {
            id: exit.process,
            start_at,
        };
        let essential = service.config.essential;
        if start_at.is_none() && essential {
            self.end_without(&name, is_done);
        }
    }

    fn end_without(&mut self, name: &str, done: bool) {
        if done {
            info!("nothing works without '{name}', shutting down");
            self.end = Some(End::Done);
        } else {
            error!("nothing works without '{name}', which is broken, shutting down");
            self.end = Some(End::Broken);
        }
    }

    /// Start what is due. A process has the name of its predecessor, so that has to
    /// be gone from the router first.
    fn start_due(&mut self, router: &mut Router, now: Instant) {
        for i in 0..self.services.len() {
            if let State::Leaving { id, start_at } = self.services[i].state
                && !router.has_process(id)
            {
                self.services[i].state = State::after(start_at);
                let name = self.services[i].config.name.as_str();
                self.announce(router, byo_vec! { -process {name} });
                if start_at.is_none() {
                    router.forget_saved(name);
                }
            }
            let service = &self.services[i];
            if matches!(service.state, State::Waiting { start_at } if start_at <= now) {
                let _ = self.start(i, router, now);
            }
        }
        // Those that someone has started could become many. They have names of their own.
        let is_over = |s: &Service| matches!(s.state, State::Ended) && !s.config.restart;
        self.services.retain(|s| !is_over(s));
    }

    fn start(&mut self, i: usize, router: &mut Router, now: Instant) -> std::io::Result<()> {
        let id = ProcessId(self.next_id);
        self.next_id += 1;
        let name = self.services[i].config.name.clone();
        let access = self.access_of(&name).unwrap_or_else(Access::none);
        let sandbox = self.sandbox(&self.services[i].config, router);
        let service = &self.services[i];
        let config = &service.config;
        if service.crashes > MAX_CRASHES_WITH_STATE {
            router.forget_saved(&config.name);
        }
        #[cfg(unix)]
        let door = self.door.iter().map(|(door, _)| {
            let path = door.path().to_string_lossy().into_owned();
            (crate::attach::VARIABLE.to_owned(), path)
        });
        #[cfg(not(unix))]
        let door = std::iter::empty();
        info!(
            "starting '{}' (id={}): {} {:?}",
            config.name, id.0, config.command, config.args
        );
        let (console, terminal) = match config.has_console.then(|| Console::open(!config.foreign)) {
            Some(Ok((console, terminal))) => (Some(console), Some(terminal)),
            Some(Err(e)) => {
                warn!("'{}' has no console: {e}", config.name);
                (None, None)
            }
            None => (None, None),
        };
        let (log, terminal) = match terminal {
            None if !config.foreign => match Log::open() {
                Ok((log, terminal)) => (Some(log), Some(terminal)),
                Err(e) => {
                    warn!("what '{}' writes isn't kept: {e}", config.name);
                    (None, None)
                }
            },
            terminal => (None, terminal),
        };
        // A compositor that starts again would open its window in the display that it shows itself.
        let is_compositor = config.profile.has("compositor");
        let environment = self.environment.all().filter(|_| !is_compositor);
        let environment: Vec<_> = environment.chain(door).collect();
        let spawn = |sandbox: Option<&Sandbox>, terminal| {
            spawn_process(
                id,
                config,
                access.clone(),
                terminal,
                environment.iter().cloned(),
                sandbox,
                self.router_tx.clone(),
                self.exit_tx.clone(),
            )
        };
        let spare = terminal.as_ref().filter(|_| sandbox.is_some());
        let spare = spare.and_then(|t| t.try_clone().ok());
        let mut spawned = spawn(sandbox.as_ref(), terminal);
        let mut has_failed = false;
        if let Err(e) = &spawned
            && sandbox.is_some()
        {
            warn!("'{name}' can't be started in its sandbox: {e}");
            spawned = spawn(None, spare);
            has_failed = spawned.is_ok();
        }
        let app = config.app.clone();
        if has_failed && let Some(sandbox) = &sandbox {
            self.has_no_sandbox = true;
            self.show_no_sandbox(sandbox, app.as_ref(), router);
        }
        let service = &mut self.services[i];
        match spawned {
            Ok((process, system_id)) => {
                if let Some(process) = process {
                    router.add_process(process);
                }
                service.state = State::Running {
                    id,
                    system_id,
                    since: now,
                    is_ending: false,
                };
                service.log = log;
                let name = service.config.name.clone();
                let mut props: Vec<Prop> = Vec::new();
                props.extend(system_id.map(|p| Prop::val("pid", p.to_string())));
                if let Some(mut console) = console {
                    console.run(id, system_id, self.written.0.clone());
                    service.console = Some(console);
                    props.push(Prop::flag("console"));
                }
                self.announce(router, byo_vec! { +process {name.as_str()} {..props} });
                Ok(())
            }
            Err(e) => {
                error!("can't start '{name}': {e}");
                let start_at = service.crashed(now, Duration::ZERO, &self.timing);
                service.state = State::after(start_at);
                if start_at.is_none() && service.config.essential {
                    let name = service.config.name.clone();
                    self.end_without(&name, false);
                }
                Err(e)
            }
        }
    }
}

/// The question is gone.
fn no_question(id: &str) -> Command {
    Command::Destroy {
        kind: people::QUESTION.into(),
        id: id.to_owned().into(),
    }
}

/// What a program may do with these rules, and nothing if they make no sense
fn access_by(
    firewall: &Firewall,
    name: &str,
    app: Option<App>,
    rules: &[String],
    profiles: &Profiles,
) -> Access {
    let access = firewall.access_for(name, app.as_ref(), rules, profiles);
    let mut access = access.unwrap_or_else(|e| {
        // The configuration was checked for this.
        error!("{e}");
        Access::none()
    });
    access.app = app.map(Arc::new);
    access
}

#[cfg(test)]
mod tests {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD as BASE64;

    use super::*;
    use crate::config::Config;

    const FAST: Timing = Timing {
        first: Duration::from_millis(1),
        longest: Duration::from_millis(5),
        healthy: Duration::from_secs(60),
    };

    /// A process that runs a shell script. `$LOG` is a file of the test's own.
    fn shell(name: &str, script: &str, options: &str) -> String {
        format!(
            "[[process]]\nname = \"{name}\"\ncommand = \"sh\"\nargs = [\"-c\", '''{script}''']\n{options}\n"
        )
    }

    /// Run processes to the end. Returns that, and what they wrote to `$LOG`.
    async fn run(test: &str, config: &str) -> (End, String) {
        run_until(test, config, std::future::pending()).await
    }

    async fn run_until(test: &str, config: &str, stop: impl Future<Output = ()>) -> (End, String) {
        let log =
            std::env::temp_dir().join(format!("byo-supervisor-{}-{test}", std::process::id()));
        std::fs::write(&log, "").unwrap();
        let config = config.replace("$LOG", log.to_str().unwrap());
        let processes = Config::parse(&config).unwrap().process;
        let (tx, mut rx) = tracked_unbounded_channel("router", 1024, 512);
        let supervisor = Supervisor::new(processes, FAST, 1, tx);
        let mut router = Router::new();
        router.liveness.timing = crate::liveness::Timing {
            quiet: Duration::ZERO,
            answer: Duration::from_millis(1500),
            longest: Duration::ZERO,
        };
        let end = tokio::time::timeout(
            Duration::from_secs(20),
            supervisor.run(&mut router, &mut rx, stop),
        );
        let end = end.await.expect("it doesn't end");
        let written = std::fs::read_to_string(&log).unwrap();
        std::fs::remove_file(&log).unwrap();
        (end, written)
    }

    #[test]
    fn crashes_of_services_leave_a_log() {
        let processes = Config::parse(&shell("a", "exit 1", "")).unwrap().process;
        let (tx, _rx) = tracked_unbounded_channel("router", 1024, 512);
        let mut supervisor = Supervisor::new(processes, FAST, 1, tx);
        let mut router = Router::new();
        let mut end = |id: u32, code: i32| {
            let log = Arc::new(Log::default());
            log.add(b"why\n");
            let process = ProcessId(id);
            let service = &mut supervisor.services[0];
            service.log = Some(log);
            service.state = State::Running {
                id: process,
                system_id: None,
                since: Instant::now(),
                is_ending: false,
            };
            let exit = Exit {
                process,
                success: code == 0,
                reason: format!("exit status: {code}"),
                code: Some(code),
                signal: None,
                has_core: false,
            };
            supervisor.end_console(&exit, &mut router);
            supervisor.old_log(&crash_id(process), 0)
        };
        assert!(end(1000, 0).is_none());
        let props = end(1001, 1).unwrap();
        let next = Prop::val("next", "4");
        assert!(props.contains(&next), "{props:?}");
        // Only the last ones are kept.
        for id in 0..OLD_CONSOLES as u32 {
            assert!(end(2000 + id, 1).is_some());
        }
        assert!(supervisor.old_log("crash1001", 0).is_none());
        let ended = supervisor.old_log("crash2001", 4).unwrap();
        assert_eq!(ended, [Prop::val("ended", "exit status: 1")]);
    }

    #[tokio::test]
    async fn crashed_processes_start_again() {
        // It works the third time.
        let script = "echo x >> $LOG; [ $(wc -l < $LOG) -ge 3 ]";
        let (end, log) = run("again", &shell("a", script, "")).await;
        assert_eq!((end, log.lines().count()), (End::Done, 3));
    }

    #[tokio::test]
    async fn processes_that_end_or_must_not_restart_stay_away() {
        let config = shell("a", "echo a >> $LOG", "")
            + &shell("b", "echo b >> $LOG; exit 1", "restart = false");
        let (end, log) = run("stay", &config).await;
        assert_eq!((end, log.lines().count()), (End::Done, 2));
    }

    #[tokio::test]
    async fn broken_processes_dont_keep_it_running() {
        let (end, log) = run("broken", &shell("a", "echo x >> $LOG; kill -9 $$", "")).await;
        assert_eq!(end, End::Done);
        assert_eq!(log.lines().count(), MAX_CRASHES as usize);
    }

    #[tokio::test]
    async fn everything_ends_with_an_essential_process() {
        let other = shell("b", "exec sleep 60", "");
        let essential = "essential = true";
        let config = shell("a", "echo x >> $LOG; exit 1", essential) + &other;
        let (end, log) = run("essential", &config).await;
        assert_eq!(end, End::Broken);
        assert_eq!(log.lines().count(), MAX_CRASHES as usize);

        let (end, _) = run("closed", &(shell("a", "exit 0", essential) + &other)).await;
        assert_eq!(end, End::Done);

        let missing =
            "[[process]]\nname = \"a\"\ncommand = \"/no/such/program\"\nessential = true\n";
        let (end, _) = run("missing", &(missing.to_owned() + &other)).await;
        assert_eq!(end, End::Broken);
    }

    #[tokio::test]
    async fn stuck_processes_start_again_with_what_they_saved() {
        // The first time, it answers a ping, and then nothing any more. What it started
        // has to go away, too. The second time, it prints what it gets.
        let script = r"echo x >> $LOG
            [ $(wc -l < $LOG) -ge 2 ] && { head -c 22 >> $LOG; exit; }
            printf '\033_B#claim t +state s a=1 @state s b=2\033\\'
            head -c 9 > /dev/null
            printf '\033_B!ack ping 0\033\\'
            sleep 60; echo never >> $LOG";
        let (end, log) = run("stuck", &shell("a", script, "rules = ['allow claim t']")).await;
        assert_eq!(end, End::Done);
        assert!(log.starts_with("x\nx\n"), "{log}");
        assert!(log.contains("+state s a=1 b=2"), "{log}");
    }

    #[tokio::test]
    async fn everything_ends_when_it_is_told_to() {
        // One goes at once, and one doesn't want to.
        let config = shell("a", "sleep 60; echo never >> $LOG", "")
            + &shell(
                "b",
                "trap '' TERM; echo b >> $LOG; while :; do sleep 0.1; done",
                "",
            );
        let start = Instant::now();
        let stop = tokio::time::sleep(Duration::from_millis(500));
        let (end, log) = run_until("told", &config, stop).await;
        assert_eq!((end, log.as_str()), (End::Stopped, "b\n"));
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[tokio::test]
    async fn programs_start_others() {
        // It waits for each answer.
        let ask = |ask: &str| {
            format!("printf '\\033_B{ask}\\033\\\\'; read -r l; read -r l; echo \"$l\" >> $LOG;")
        };
        let script = ask(
            "+environment e X=7 ?start 0 orchestrator:session name=x command=\"sh -c \\\"echo \\\\\\$X >> $LOG; sleep 60\\\"\" foreign",
        ) + &ask("?start 1 orchestrator:session command=/no/such/program")
            + "sleep 0.5;"
            + &ask("?end 0 orchestrator:session process=orchestrator:app-x");
        let config = shell("a", &script, "profile = 'launcher'");
        let (end, log) = run("start", &config).await;
        assert_eq!(end, End::Done);
        assert!(log.contains(".start 0 process=orchestrator:app-x"), "{log}");
        assert!(log.contains(".start 1 error="), "{log}");
        // It can be faster than the answer.
        assert!(log.lines().any(|l| l == "7"), "{log}");
        assert!(log.contains(".end 0"), "{log}");

        // Others may not.
        let script = ask("?start 0 orchestrator:session command=true");
        let (_, log) = run("no-start", &shell("a", &script, "")).await;
        assert!(log.contains(".start 0 error=not-allowed"), "{log}");
    }

    #[tokio::test]
    async fn a_compositor_is_not_in_its_own_display() {
        // Each crashes once, when there is the variable.
        let crash = |name: &str| {
            format!(
                "echo {name}=$D >> $LOG; [ $(grep -c {name}= $LOG) = 2 ] || {{ sleep 0.5; kill -9 $$; }}"
            )
        };
        let show = r"printf '\033_B+environment e D=x\033\\'; sleep 2";
        let config = shell("c", &crash("c"), "profile = 'compositor'")
            + &shell("a", &crash("a"), "")
            + &shell("w", show, "rules = ['allow set *D']");
        let (_, log) = run("display", &config).await;
        let mut lines: Vec<_> = log.lines().collect();
        lines.sort_unstable();
        assert_eq!(lines, ["a=", "a=x", "c=", "c="]);
    }

    #[tokio::test]
    async fn programs_attach_themselves() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let folder = std::env::temp_dir().join(format!("byo-attach-{}", std::process::id()));
        let door = Door::open(&folder, "door").unwrap();
        let path = door.path().to_owned();
        let log = folder.join("log");
        let script = r"printf '\033_B#observe process,note\033\\' ; echo $BYO_SOCKET > $LOG; cat >> $LOG; true";
        let script = script.replace("$LOG", log.to_str().unwrap());
        let processes = Config::parse(&shell("a", &script, "")).unwrap().process;
        let (tx, mut rx) = tracked_unbounded_channel("router", 1024, 512);
        let mut supervisor = Supervisor::new(processes, FAST, 1, tx);
        supervisor.attach_at(door, Profiles::None);
        let mut router = Router::new();
        let guest = async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            let mut guest = tokio::net::UnixStream::connect(&path).await.unwrap();
            let commands =
                b"\x1b_B+note n text=hi +ime spy ?start 0 orchestrator:session command=true\x1b\\";
            guest.write_all(commands).await.unwrap();
            let mut answer = vec![0; 1000];
            let count = guest.read(&mut answer).await.unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            drop(guest);
            tokio::time::sleep(Duration::from_millis(300)).await;
            String::from_utf8_lossy(&answer[..count]).into_owned()
        };
        let (answers, mut answer) = tokio::sync::oneshot::channel();
        let stop = async { answers.send(guest.await).unwrap() };
        assert_eq!(
            supervisor.run(&mut router, &mut rx, stop).await,
            End::Stopped
        );
        let answer = answer.try_recv().unwrap();
        assert!(answer.contains(".start 0 error=not-allowed"), "{answer}");
        let seen = std::fs::read_to_string(&log).unwrap();
        assert!(seen.starts_with(path.to_str().unwrap()), "{seen}");
        assert!(
            seen.contains("+process orchestrator:attached-1 attached pid="),
            "{seen}"
        );
        assert!(seen.contains("+note attached-1:n text=hi"), "{seen}");
        assert!(seen.contains("-note attached-1:n"), "{seen}");
        assert!(seen.contains("-process orchestrator:attached-1"), "{seen}");
        assert!(!path.exists());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[tokio::test]
    async fn programs_have_consoles() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let folder = std::env::temp_dir().join(format!("byo-console-{}", std::process::id()));
        let door = Door::open(&folder, "door").unwrap();
        let path = door.path().to_owned();
        let processes = Config::parse(&shell("a", "sleep 60", "")).unwrap().process;
        let (tx, mut rx) = tracked_unbounded_channel("router", 1024, 512);
        let mut supervisor = Supervisor::new(processes, FAST, 1, tx);
        supervisor.attach_at(door, Profiles::One("console".into()));
        let mut router = Router::new();
        // Ctrl+C has the system drop what is written at the same moment.
        let script = "trap 'sleep 0.1; echo stopped; exit 3' INT; stty size; read v; echo \"<$v>\" >&2; \
                      while :; do sleep 0.05; done";
        let program = Program {
            name: "app-x".into(),
            command: ["sh", "-c", script].map(str::to_owned).to_vec(),
            is_foreign: true,
            ..Program::default()
        };
        supervisor.start_program(program, &mut router).unwrap();
        let guest = async {
            let mut guest = tokio::net::UnixStream::connect(&path).await.unwrap();
            guest
                .write_all(b"\x1b_B#observe crash\x1b\\")
                .await
                .unwrap();
            let (mut all, mut text) = (String::new(), String::new());
            let mut next = "0".to_owned();
            for seq in 0.. {
                let ask = format!("?output {seq} orchestrator:session process=app-x from={next}");
                guest
                    .write_all(format!("\x1b_B{ask}\x1b\\").as_bytes())
                    .await
                    .unwrap();
                let mut answer = String::new();
                while !answer.contains(&format!(".output {seq} ")) || !answer.ends_with("\x1b\\") {
                    let mut buffer = vec![0; 4096];
                    let read =
                        tokio::time::timeout(Duration::from_secs(5), guest.read(&mut buffer));
                    let count = read.await.unwrap().unwrap();
                    answer += std::str::from_utf8(&buffer[..count]).unwrap();
                }
                all += &answer;
                let answer = answer
                    .split_once(".output")
                    .unwrap()
                    .1
                    .trim_end_matches("\x1b\\");
                let value = |name: &str| {
                    let rest = answer.split_once(&format!("{name}="))?.1;
                    let rest = rest.trim_start_matches('"');
                    Some(rest.split([' ', '"', '\n']).next().unwrap().to_owned())
                };
                let Some(data) = value("data") else {
                    break;
                };
                text += &String::from_utf8(BASE64.decode(data).unwrap()).unwrap();
                next = value("next").unwrap();
                // Each once
                for (after, keys) in [("30 100", "aGkN"), ("<hi>", "Aw==")] {
                    if text.trim_end().ends_with(after) {
                        let tell =
                            format!(".type orchestrator:session process=app-x data=\"{keys}\"");
                        guest
                            .write_all(format!("\x1b_B{tell}\x1b\\").as_bytes())
                            .await
                            .unwrap();
                    }
                }
            }
            while !all.contains("+crash") {
                let mut buffer = vec![0; 4096];
                let read = tokio::time::timeout(Duration::from_secs(5), guest.read(&mut buffer));
                let count = read.await.unwrap().unwrap();
                all += std::str::from_utf8(&buffer[..count]).unwrap();
            }
            (all, text)
        };
        let (answers, mut answer) = tokio::sync::oneshot::channel();
        let stop = async { answers.send(guest.await).unwrap() };
        let end = supervisor.run(&mut router, &mut rx, stop).await;
        assert_eq!(end, End::Stopped);
        let (all, text) = answer.try_recv().unwrap();
        assert!(
            text.contains("<hi>") && text.contains("stopped"),
            "{text:?}"
        );
        assert!(all.contains("ended=") && all.contains('3'), "{all}");
        let crash = all.split_once("+crash orchestrator:crash").unwrap().1;
        assert!(
            crash.contains("process=orchestrator:app-x") && crash.contains("code=3"),
            "{all}"
        );
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[tokio::test]
    async fn apps_are_who_they_are() {
        let firewall = "[sandbox.own]\n[[match]]\nprocess = 'app-x*'\nsandbox = 'own'";
        let (tx, mut rx) = tracked_unbounded_channel("router", 1024, 512);
        let mut supervisor = Supervisor::new(Vec::new(), FAST, 1, tx);
        supervisor.guard(toml::from_str(firewall).unwrap());
        let mut router = Router::new();
        let kinds = supervisor.firewall.permissions().unwrap();
        router.permissions.set_kinds(kinds);
        let mut start = |name: &str| {
            let program = Program {
                name: name.into(),
                command: ["sh", "-c", "sleep 60"].map(str::to_owned).to_vec(),
                ..Program::default()
            };
            supervisor.start_program(program, &mut router).unwrap()
        };
        // It says that it is one of ours.
        let evil = start("app-byo-keyring");
        assert_eq!(
            evil,
            [Prop::val("process", "orchestrator:app-other-byo-keyring")]
        );
        let second = start("app-byo-keyring");
        let name = "orchestrator:app-other-byo-keyring-2";
        assert_eq!(second, [Prop::val("process", name)]);
        start("app-x");
        let evil = supervisor.access_of("app-other-byo-keyring").unwrap();
        assert!(!evil.may("p", Action::Ask, "vaults", "entries", "passwords"));
        let app = supervisor.access_of("app-x").unwrap().app.unwrap();
        assert!(app.program.ends_with("/sh") && !app.is_ours);
        assert_eq!(supervisor.running("app-other-byo-keyring").len(), 2);

        // The sandbox can only change while it doesn't run.
        let decide = |end| Decision::Choice {
            app: "app-x".into(),
            permission: "network".into(),
            allowed: Some(true),
            end,
        };
        let done = supervisor.decide(decide(false), &mut router);
        assert_eq!(done.unwrap_err(), "running");
        assert!(!router.permissions.has_outside(&app, "network"));
        supervisor.decide(decide(true), &mut router).unwrap();
        assert!(router.permissions.has_outside(&app, "network"));
        let end = supervisor.run(&mut router, &mut rx, async {
            tokio::time::sleep(Duration::from_millis(300)).await;
        });
        assert_eq!(end.await, End::Stopped);
    }

    /// `byo-rules`, `byo-permissions` and two others, with the rules of people in a file
    struct Desk {
        supervisor: Supervisor,
        router: Router,
        told: HashMap<&'static str, TrackedUnboundedReceiver<WriteMsg>>,
        folder: PathBuf,
    }

    const RULES: ProcessId = ProcessId(11);
    const ASKER: ProcessId = ProcessId(12);
    const NOTES: ProcessId = ProcessId(13);
    const DECIDER: ProcessId = ProcessId(14);

    impl Desk {
        fn new(test: &str, rules: &str, is_safe: bool) -> Self {
            let folder = std::env::temp_dir().join(format!("byo-{test}-{}", std::process::id()));
            let file = folder.join("rules.toml");
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(&file, rules).unwrap();
            let (tx, _) = tracked_unbounded_channel("router", 1024, 512);
            let mut supervisor = Supervisor::new(Vec::new(), FAST, 1, tx);
            supervisor.listen_to_people(Some(file), is_safe);
            let mut router = Router::new();
            router.add_process(Process {
                id: supervisor.id,
                name: "orchestrator".into(),
                kind: ProcessKind::InProcess,
                access: Access::all(),
                tx: supervisor.inbox_tx.clone(),
            });
            supervisor.announce(&mut router, byo_vec! { +session session });
            let mut told = HashMap::new();
            for (id, name, profile) in [
                (RULES, people::APP, ""),
                (ASKER, permissions::ASKER, "permissions"),
                (NOTES, "app-notes", ""),
                // It may decide about apps, as Settings does.
                (DECIDER, "decider", "permissions"),
            ] {
                let app = name.starts_with("app-").then(|| App {
                    id: name.into(),
                    program: format!("/usr/bin/{name}"),
                    is_ours: name == people::APP,
                });
                let profile = match profile {
                    "" => Profiles::None,
                    name => Profiles::One(name.into()),
                };
                supervisor.services.push(Service {
                    state: State::Running {
                        id,
                        system_id: None,
                        since: Instant::now(),
                        is_ending: false,
                    },
                    ..Service::new(ProcessConfig {
                        name: name.into(),
                        profile,
                        app,
                        ..ProcessConfig::default()
                    })
                });
                let (tx, rx) = tracked_unbounded_channel("test", 1024, 512);
                router.add_process(Process {
                    id,
                    name: name.into(),
                    kind: ProcessKind::Subprocess,
                    access: supervisor.access_of(name).unwrap(),
                    tx,
                });
                told.insert(name, rx);
            }
            Self {
                supervisor,
                router,
                told,
                folder,
            }
        }

        fn send(&mut self, from: ProcessId, commands: &str) {
            let commands = byo::parser::parse(commands).unwrap();
            self.router.handle_now(RouterMsg::Byo { from, commands });
            while let Ok(message) = self.supervisor.inbox.try_recv() {
                self.supervisor.receive(message, &mut self.router);
            }
        }

        fn heard(&mut self, name: &str) -> String {
            let mut all = Vec::new();
            while let Ok(message) = self.told.get_mut(name).unwrap().try_recv() {
                if let WriteMsg::Byo(commands) = message {
                    byo::emitter::Emitter::new(&mut all)
                        .commands(&commands)
                        .unwrap();
                }
            }
            String::from_utf8(all).unwrap()
        }

        /// `byo-rules` wants these.
        fn change(&mut self, seq: u64, revision: u64, rules: &str) {
            let rules = rules.replace('\n', "\\n");
            let ask = format!(
                "?change-rules {seq} orchestrator:session revision={revision} rules=\"{rules}\""
            );
            self.send(RULES, &ask);
        }

        fn file(&self) -> String {
            std::fs::read_to_string(self.folder.join("rules.toml")).unwrap()
        }

        fn may(&self, name: &str, action: Action, what: &str, part: &str) -> bool {
            let access = self.supervisor.access_of(name).unwrap();
            access.may(name, action, what, part, "x")
        }
    }

    impl Drop for Desk {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    const TAP: &str = "[[rule]]\nprocess = 'app-notes'\nrule = 'allow tap view!keydown'\n";

    #[test]
    fn rules_only_change_once_someone_has_agreed() {
        let mut desk = Desk::new("agree", "", false);
        // Nobody could ask.
        desk.change(0, 0, TAP);
        assert!(desk.heard(people::APP).contains("error=nobody-to-ask"));
        desk.send(ASKER, "#observe rules-question");
        desk.change(1, 0, TAP);
        assert_eq!(desk.heard(people::APP), "");
        let question = desk.heard(permissions::ASKER);
        for part in [
            "+rules-question orchestrator:rules-question1",
            "app=app-byo-rules",
            "app-notes: allow tap view!keydown",
            "risks=typing",
        ] {
            assert!(question.contains(part), "{part}: {question}");
        }
        assert!(!desk.may("app-notes", Action::Tap, "view", "keydown"));
        assert_eq!(desk.file(), "");
        // One at a time, and nobody else can agree, whatever else they may decide.
        desk.change(2, 0, "");
        assert!(desk.heard(people::APP).contains("error=busy"));
        let agree = "?decide 0 orchestrator:session \
                     question=orchestrator:rules-question1 answer=allow";
        desk.send(DECIDER, agree);
        assert!(desk.heard("decider").contains("error=not-allowed"));
        for from in [RULES, NOTES] {
            desk.send(from, agree);
        }
        assert!(!desk.may("app-notes", Action::Tap, "view", "keydown"));
        desk.heard(people::APP);
        desk.send(ASKER, agree);
        assert!(
            desk.heard(people::APP)
                .contains(".change-rules 1 revision=1")
        );
        let gone = desk.heard(permissions::ASKER);
        assert!(
            gone.contains("-rules-question orchestrator:rules-question1"),
            "{gone}"
        );
        assert!(desk.may("app-notes", Action::Tap, "view", "keydown"));
        assert!(desk.file().contains("allow tap view!keydown"));
        // Twice is not possible, and neither is a change of something that is over.
        desk.send(ASKER, agree);
        assert!(desk.heard(permissions::ASKER).contains("error=not-found"));
        desk.change(3, 0, "");
        assert!(desk.heard(people::APP).contains("error=changed"));
        // Everything but a yes is a no.
        desk.change(4, 1, "");
        desk.heard(permissions::ASKER);
        let no = "?decide 1 orchestrator:session \
                  question=orchestrator:rules-question2 answer=later";
        desk.send(ASKER, no);
        assert!(
            desk.heard(people::APP)
                .contains(".change-rules 4 error=not-allowed")
        );
        assert!(desk.may("app-notes", Action::Tap, "view", "keydown"));
    }

    #[test]
    fn only_the_app_for_rules_gets_them() {
        let mut desk = Desk::new("only", "", false);
        desk.send(ASKER, "#observe rules-question");
        for (from, name) in [(NOTES, "app-notes"), (DECIDER, "decider")] {
            let ask = "?rules 0 orchestrator:session ?refused 1 orchestrator:session
                ?change-rules 2 orchestrator:session revision=0 rules=''
                ?try-rule 3 orchestrator:session process=notes action=make what=ime";
            desk.send(from, ask);
            let answers = desk.heard(name);
            assert_eq!(answers.matches(" error=").count(), 4, "{answers}");
            assert!(!answers.contains("content="), "{answers}");
        }
        assert_eq!(desk.heard(permissions::ASKER), "");
        // Nor can it see or make the question.
        desk.change(0, 0, TAP);
        desk.send(NOTES, "#observe rules-question +rules-question q added=x");
        assert!(!desk.heard("app-notes").contains("rules-question"));
        assert!(!desk.heard(permissions::ASKER).contains("app-notes:q"));
        // The question goes with whoever has asked.
        let process = RULES;
        desk.router.handle_now(RouterMsg::Disconnected { process });
        desk.supervisor.forget_change(&mut desk.router);
        assert!(desk.supervisor.change.is_none());
        assert!(desk.heard(permissions::ASKER).contains("-rules-question"));
    }

    #[test]
    fn changes_count_at_once() {
        let mut desk = Desk::new("at-once", TAP, false);
        desk.send(ASKER, "#observe rules-question");
        let have = "#tap view!keydown #claim org.x.Map +tray-item n +view v";
        desk.send(NOTES, have);
        desk.send(DECIDER, "#observe tray-item,not-allowed.tray-item");
        desk.change(
            0,
            0,
            "[[rule]]\nprocess = 'app-notes'\nrule = 'deny make tray-item'\n\
             [[rule]]\nprocess = 'app-notes'\nrule = 'deny claim *'\n",
        );
        let agree = "?decide 0 orchestrator:session \
                     question=orchestrator:rules-question1 answer=allow";
        desk.heard("decider");
        desk.send(ASKER, agree);
        let seen = desk.heard("decider");
        assert!(
            seen.contains("+not-allowed.tray-item app-notes:n"),
            "{seen}"
        );
        desk.send(DECIDER, "+org.x.Map m");
        assert!(!desk.heard("app-notes").contains("?expand"));
    }

    #[test]
    fn what_there_is_and_what_would_happen() {
        let rules = format!("{TAP}[[rule]]\nprocess = 'app-notes'\nrule = 'dance'\n");
        let mut desk = Desk::new("report", &rules, false);
        let content = desk.supervisor.report(&desk.router).unwrap();
        let Some(Prop::Value { value, .. }) = content.first() else {
            panic!("no content");
        };
        let report = Report::read(value).unwrap();
        assert_eq!(report.rule.len(), 2);
        assert!(report.mistakes[0].is_empty() && !report.mistakes[1].is_empty());
        let runs = |name: &str| report.program.iter().find(|p| p.name == name).unwrap();
        assert_eq!(runs(people::APP).profiles, ["app", "rules"]);
        assert_eq!(runs(people::APP).matched, ["rules"]);
        assert!(runs(people::APP).is_kept && runs("permissions").is_kept);
        assert!(!runs("app-notes").is_kept && runs("app-notes").is_running);
        assert!(report.profile.iter().any(|p| p.name == "screen"));
        for (ask, expected) in [
            (
                "process=app-notes action=tap what=view part=keydown",
                "allowed=true by=people rule=\"allow tap view!keydown\"",
            ),
            (
                "process=app-notes action=tap what=view part=keydown rules=''",
                "allowed=false by=nothing",
            ),
            (
                "process=app-byo-rules action=ask what=session part=rules to=orchestrator",
                "by=profile rule=\"allow ask session?rules,change-rules,try-rule,refused\" profile=rules",
            ),
            (
                "process=app-notes action=event what=view part=click to=app-notes",
                "allowed=true by=own",
            ),
            ("process=app-notes action=dance", "error=invalid"),
        ] {
            desk.send(RULES, &format!("?try-rule 0 orchestrator:session {ask}"));
            let answer = desk.heard(people::APP);
            assert!(answer.contains(expected), "{ask}: {answer}");
        }
        // Nothing has changed because of that.
        assert!(desk.may("app-notes", Action::Tap, "view", "keydown"));
    }

    #[test]
    fn those_who_watch_hear_what_was_refused() {
        let mut desk = Desk::new("watch", "", false);
        desk.send(RULES, "?refused 0 orchestrator:session after=0");
        desk.supervisor.tell_watchers(&mut desk.router);
        assert_eq!(desk.heard(people::APP), "");
        desk.send(NOTES, "#tap view!keydown #tap view!keydown +view v");
        desk.supervisor.tell_watchers(&mut desk.router);
        let answer = desk.heard(people::APP);
        assert!(
            answer.contains(".refused 0") && answer.contains("last=2"),
            "{answer}"
        );
        assert!(answer.contains("count = 2"), "{answer}");
        assert!(!answer.contains("allowed = true"), "{answer}");
        // Everything that is allowed is only written down for those who want to know.
        desk.send(RULES, "?refused 1 orchestrator:session after=2 allowed");
        desk.supervisor.tell_watchers(&mut desk.router);
        desk.send(NOTES, "+view v");
        desk.supervisor.tell_watchers(&mut desk.router);
        let answer = desk.heard(people::APP);
        assert!(answer.contains("allowed = true"), "{answer}");
        desk.supervisor.tell_watchers(&mut desk.router);
        assert!(!desk.supervisor.firewall.journal.wants_allowed());
        for seq in 2..20 {
            desk.send(
                RULES,
                &format!("?refused {seq} orchestrator:session after=99"),
            );
        }
        assert_eq!(desk.supervisor.watchers.len(), MOST_WATCHERS);
        assert!(desk.heard(people::APP).contains("error=busy"));
    }

    #[test]
    fn there_is_a_way_back() {
        let lost = "[[rule]]\nprofile = 'app'\nrule = 'deny all'\n";
        let desk = Desk::new("lost", lost, false);
        assert!(!desk.may("app-notes", Action::Make, "view", ""));
        // The app for it still works, and so does whoever asks.
        for name in [people::APP, permissions::ASKER] {
            assert!(desk.may(name, Action::Make, "view", ""), "{name}");
        }
        assert!(desk.may(people::APP, Action::Ask, "session", "change-rules"));
        drop(desk);
        let desk = Desk::new("safe", lost, true);
        assert!(desk.may("app-notes", Action::Make, "view", ""));
        assert_eq!(desk.supervisor.people.owns.len(), 1);
        // A file that makes no sense changes nothing.
        let desk = Desk::new("nonsense", "[[[", false);
        assert!(desk.may("app-notes", Action::Make, "view", ""));
        assert!(!desk.supervisor.people.trouble.is_empty());
        assert_eq!(desk.file(), "[[[");
    }

    #[test]
    fn crashes_count_until_it_works() {
        let config = Config::parse(&shell("a", "", ""))
            .unwrap()
            .process
            .remove(0);
        let state = State::Ended;
        let mut service = Service {
            config,
            console: None,
            log: None,
            state,
            crashes: 0,
        };
        let timing = Timing::default();
        let now = Instant::now();
        let mut wait = |ran_for| {
            let start_at = service.crashed(now, Duration::from_secs(ran_for), &timing);
            (start_at.unwrap() - now).as_millis()
        };
        // The last one is what happens to those that got stuck right away.
        assert_eq!([wait(0), wait(1), wait(18)], [250, 500, 1000]);
        assert_eq!([wait(30), wait(0)], [250, 500]);
        for _ in 0..40 {
            wait(0);
        }
        assert_eq!(wait(0), 30_000);
    }
}

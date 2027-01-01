//! Containers, images, volumes and networks of Docker, Podman and others. See `CONTAINERS.md`.

mod apple;
mod backend;
mod compose;
mod docker;
mod draw;
mod engines;
mod form;
mod http;
#[allow(dead_code)] // Nobody drags files here.
#[path = "../../terminal/src/keys.rs"]
mod keys;
mod link;
mod logs;
mod model;
#[allow(dead_code)] // Only the terminal wants to know what runs in one.
#[path = "../../terminal/src/pty.rs"]
mod pty;
mod settings;
mod sheets;
mod terminal;
mod tool;
mod worker;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime};

use byo::{Command, Prop};
use byo_kit::alert::Answer;
use byo_kit::component::{self, Installer, Job};
use byo_kit::copied::Copied;
use byo_kit::find::{compare_names, simplify};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Parts, cut};
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};
use byo_kit::{context, folders, routes};
use byo_kit::{tr, tr_now};

use crate::backend::{Backend, Can, Change, Error, Progress, Stop};
use crate::compose::Up;
use crate::engines::{Engine, Here, Starter, Status};
use crate::form::New;
use crate::model::{
    Container, Details, Image, Info, Network, Row, State, Usage, Volume, in_order, rows, safe,
    shown,
};
use crate::sheets::{Clean, Found, Run};
use crate::terminal::{Term, Told};
use crate::worker::{Ask, Polled, What};

const APP: &str = "org.byo.Containers";

/// How often to look for engines while none runs, and while one is being started
const PAUSE: Duration = Duration::from_secs(10);
const SHORT_PAUSE: Duration = Duration::from_secs(3);

/// Something that hasn't started after that won't.
const STARTING: Duration = Duration::from_secs(180);

/// Downloads say more often how far they are than anyone can see.
const STEP: Duration = Duration::from_millis(250);

enum Input {
    Commands(Vec<Command>),
    Engines(Vec<(Engine, Status)>, Vec<Starter>),
    Polled(Polled),
    Said(Said),
    /// About one of the terminals
    Term(u64, Told),
    /// About installing Podman
    Component(component::News),
    /// The orchestrator has gone.
    Gone,
}

/// What threads say that do one thing
enum Said {
    /// Something was done to these, or why it wasn't.
    Done(Vec<String>, Option<String>),
    /// An engine was started.
    Started(Result<(), String>),
    /// What an image has ports for
    Exposed(String, Vec<String>),
    /// The container of the sheet runs.
    Ran(u64, Result<(), String>),
    /// What can be deleted
    Unused(u64, Result<Found, String>),
    /// What was, in words
    Cleaned(String),
    Task(u64, Step),
}

enum Step {
    At(Progress),
    Does(String),
    /// What to stop if nobody wants it any more
    Job(Job),
    Ended(Result<(), String>),
}

/// What a request was for
enum Asked {
    /// So many bytes for one of the terminals
    Write(u64, usize),
    /// What is selected, to copy it for this seat
    Selection(String),
    /// The text for one of the terminals
    Paste(u64),
    Open,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Containers,
    Images,
    Volumes,
    Networks,
    Engine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    Info,
    Logs,
    Terminal,
}

/// How the current engine is
#[derive(Debug, Clone, PartialEq)]
enum Health {
    Connecting,
    Runs,
    Is(Error),
}

enum Sheet {
    Run(Run),
    Clean(Clean),
    Pull,
    NewVolume,
    NewNetwork,
    /// Whether to delete the thing with this ID on a page
    Delete(Page, String),
    Down(String),
    Up(Up),
}

/// What someone has chosen
enum Picked<'a> {
    Nothing,
    Container(&'a Container),
    Project(&'a str, Vec<&'a Container>),
    Image(&'a Image),
    Volume(&'a Volume),
    Network(&'a Network),
}

impl Picked<'_> {
    fn is_up(&self) -> bool {
        match self {
            Self::Container(container) => container.state.is_up(),
            Self::Project(_, all) => all.iter().any(|c| c.state.is_up()),
            _ => false,
        }
    }

    fn is_paused(&self) -> bool {
        matches!(self, Self::Container(c) if c.state == State::Paused)
    }
}

/// Something that takes long. The panel shows it.
struct Task {
    title: String,
    status: String,
    at: Progress,
    stop: Stop,
    job: Option<Job>,
    is_stopped: bool,
    /// What is said if it worked, or not
    done: String,
    failed: String,
}

impl Task {
    fn new(title: String, done: String, failed: String) -> Self {
        Self {
            title,
            status: String::new(),
            at: Progress::default(),
            stop: Stop::default(),
            job: None,
            is_stopped: false,
            done,
            failed,
        }
    }

    fn props(&self) -> Vec<Prop> {
        let mut props = vec![
            val("title", cut(&shown(&self.title), 200)),
            val("status", cut(&shown(&self.status), 200)),
            val("can", "cancel"),
            val("app-id", APP),
            flag("default"),
        ];
        if self.at.all > 0 {
            props.push(val("done", self.at.done.to_string()));
            props.push(val("total", self.at.all.to_string()));
            props.push(val("unit", "bytes"));
        }
        props
    }

    fn stop(&mut self) {
        self.is_stopped = true;
        self.stop.stop();
        if let Some(job) = &self.job {
            job.stop();
        }
    }
}

struct App {
    out: SharedOut,
    sender: Sender<Input>,
    asks: Sender<Ask>,
    /// Has someone look for engines, who says `Input::Engines` then.
    find: Box<dyn Fn()>,
    is_looking: bool,
    looked: Instant,
    installer: Installer,
    settings: Settings,
    is_open: bool,
    has_ended: bool,
    width: f64,
    /// In a narrow window, there is only space for the sidebar or the rest.
    shows_side: bool,

    engines: Vec<(Engine, Status)>,
    /// Someone has looked for them.
    are_known: bool,
    starters: Vec<Starter>,
    /// What is being started, and since when
    starting: Option<String>,
    started: Instant,
    /// The ID of the engine that all else is about
    current: Option<String>,
    /// Someone wants that one, whether it runs or not.
    is_by_hand: bool,
    /// It counts up with each engine, so that nothing old is taken for the new one.
    generation: u64,
    backend: Option<Arc<dyn Backend>>,
    can: Can,
    health: Health,

    info: Info,
    containers: Vec<Container>,
    images: Vec<Image>,
    volumes: Vec<Volume>,
    networks: Vec<Network>,
    volume_sizes: HashMap<String, u64>,
    usage: HashMap<String, Usage>,
    details: Option<Details>,
    /// Those that something is being done to
    busy: HashSet<String>,
    /// So many threads do something.
    pending: usize,
    /// The last thing that a sheet waits for
    awaited: u64,

    page: Page,
    query: String,
    /// What is selected in the list, by its key
    chosen: Option<String>,
    closed: HashSet<String>,
    range: (usize, usize),
    /// The container that the window shows instead of the list
    open: Option<String>,
    tab: Tab,
    shows_values: bool,
    log_query: String,
    terms: Vec<Term>,
    sheet: Option<Sheet>,
    problem: String,
    tasks: BTreeMap<u64, Task>,

    asked: HashMap<u64, Asked>,
    copied: Copied,
    /// The clipboard of each seat
    clips: HashMap<String, String>,
    opener: Option<String>,
    next: u64,
    drawn: Drawn,
}

/// What is in each place of the window
#[derive(Default)]
struct Drawn {
    /// Props of what is there all the time
    fixed: HashMap<&'static str, Vec<Prop>>,
    places: Parts,
    bar: Parts,
    stage: Parts,
    items: Parts,
    /// The list that they are in
    items_of: &'static str,
    terms: Parts,
    sheet: Parts,
    menus: Parts,
}

/// Do something to all of them at the same time. Returns the first problem.
fn together<T: Sync>(all: &[T], act: impl Fn(&T) -> Option<String> + Sync) -> Option<String> {
    let act = &act;
    std::thread::scope(|scope| {
        let threads: Vec<_> = all
            .iter()
            .map(|one| scope.spawn(move || act(one)))
            .collect();
        let mut problems = threads.into_iter().map(|t| t.join().ok().flatten());
        problems.find_map(|p| p)
    })
}

fn couldnt(change: Change, name: &str, error: &Error) -> String {
    let name = shown(name);
    match change {
        Change::Start => tr!("Couldn’t start “{name}”: {error}", name, error),
        Change::Stop | Change::Kill => tr!("Couldn’t stop “{name}”: {error}", name, error),
        Change::Restart => tr!("Couldn’t restart “{name}”: {error}", name, error),
        Change::Pause => tr!("Couldn’t pause “{name}”: {error}", name, error),
        Change::Resume => tr!("Couldn’t resume “{name}”: {error}", name, error),
        Change::Delete { .. } => couldnt_delete(&name, error),
    }
}

fn couldnt_delete(name: &str, error: &Error) -> String {
    tr!(
        "Couldn’t delete “{name}”: {error}",
        name = shown(name),
        error
    )
}

/// Whether two names mean the same image. Some engines write where it is from.
fn is_same_image(a: &str, b: &str) -> bool {
    let plain = |name: &str| {
        let starts = ["docker.io/", "library/", "localhost/"];
        starts.iter().fold(form::with_tag(name), |name, start| {
            let rest = name.strip_prefix(*start).map(str::to_owned);
            rest.unwrap_or(name)
        })
    };
    plain(a) == plain(b)
}

impl App {
    fn new(out: SharedOut, sender: Sender<Input>, asks: Sender<Ask>, find: Box<dyn Fn()>) -> Self {
        out.batch(|em| {
            em.observe_many(&["opener", "clipboard"])?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        byo_kit::formats::observe(&out);
        let settings = Settings::new(
            byo_kit::here!(),
            settings::DOMAIN,
            APP,
            byo_kit::tr_later!("Containers"),
            &settings::CARDS,
        );
        settings.start(&out);
        let mut installer = Installer::new(&engines::COMPONENT, APP);
        installer.can_copy = true;
        Self {
            out,
            sender,
            asks,
            find,
            is_looking: false,
            looked: Instant::now(),
            installer,
            settings,
            is_open: false,
            has_ended: false,
            width: 0.0,
            shows_side: false,
            engines: Vec::new(),
            are_known: false,
            starters: Vec::new(),
            starting: None,
            started: Instant::now(),
            current: None,
            is_by_hand: false,
            generation: 0,
            backend: None,
            can: Can::NOTHING,
            health: Health::Connecting,
            info: Info::default(),
            containers: Vec::new(),
            images: Vec::new(),
            volumes: Vec::new(),
            networks: Vec::new(),
            volume_sizes: HashMap::new(),
            usage: HashMap::new(),
            details: None,
            busy: HashSet::new(),
            pending: 0,
            awaited: 0,
            page: Page::Containers,
            query: String::new(),
            chosen: None,
            closed: HashSet::new(),
            range: (0, 0),
            open: None,
            tab: Tab::Info,
            shows_values: false,
            log_query: String::new(),
            terms: Vec::new(),
            sheet: None,
            problem: String::new(),
            tasks: BTreeMap::new(),
            asked: HashMap::new(),
            copied: Copied::default(),
            clips: HashMap::new(),
            opener: None,
            next: 0,
            drawn: Drawn::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut byo_kit::page::Page)) {
        let mut page = byo_kit::page::Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    fn ask(&mut self, kind: &str, target: &str, props: &[Prop], what: Asked) {
        self.next += 1;
        self.asked.insert(self.next, what);
        self.out
            .batch(|em| em.request(kind, self.next, target, props));
    }

    fn tell_worker(&self, ask: Ask) {
        if self.asks.send(ask).is_err() {
            tracing::error!("the thread that looks at containers has ended");
        }
    }

    fn now(&self) -> i64 {
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        now.map_or(0, |n| n.as_secs() as i64)
    }

    // -- The window -----------------------------------------------------------

    fn show(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.drawn = Drawn::default();
        self.page(draw::window);
        self.connect();
        self.draw();
    }

    fn draw(&mut self) {
        if self.is_open {
            let mut page = byo_kit::page::Page::new(());
            draw::all(self, &mut page);
            page.send(&self.out);
        }
    }

    /// Downloads go on without the window. Terminals and logs end.
    fn close(&mut self) {
        if !self.is_open {
            return;
        }
        self.close_sheet();
        self.settings.close(&self.out);
        self.is_open = false;
        self.terms.clear();
        self.open = None;
        self.page(|page| {
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
        self.tell_worker(Ask::Engine(self.generation, None));
        self.end_if_idle();
    }

    fn end_if_idle(&mut self) {
        let is_busy = !self.tasks.is_empty() || self.pending > 0 || self.installer.is_running();
        self.has_ended |= !self.is_open && !is_busy;
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    fn complain(&mut self, problem: String) {
        self.problem = problem;
        self.draw();
    }

    // -- What there is ----------------------------------------------------------

    fn engine(&self) -> Option<&Engine> {
        let mut engines = self.engines.iter().map(|(engine, _)| engine);
        engines.find(|e| Some(&e.id) == self.current.as_ref())
    }

    fn container(&self, id: &str) -> Option<&Container> {
        self.containers.iter().find(|c| c.id == id)
    }

    fn open_container(&self) -> Option<&Container> {
        self.container(self.open.as_deref()?)
    }

    fn project(&self, name: &str) -> Vec<&Container> {
        let all = self.containers.iter();
        all.filter(|c| c.project() == name).collect()
    }

    fn found<'a, T>(&self, all: &'a [T], text: impl Fn(&T) -> String) -> Vec<&'a T> {
        let query = simplify(&self.query);
        let words: Vec<_> = query.split_whitespace().collect();
        let is_it = |one: &&T| {
            let text = simplify(&text(one));
            words.iter().all(|w| text.contains(w))
        };
        all.iter().filter(is_it).collect()
    }

    fn found_images(&self) -> Vec<&Image> {
        self.found(&self.images, |i| match i.names.is_empty() {
            true => i.name(),
            false => i.names.join(" "),
        })
    }

    fn found_volumes(&self) -> Vec<&Volume> {
        self.found(&self.volumes, |v| v.name.clone())
    }

    fn found_networks(&self) -> Vec<&Network> {
        self.found(&self.networks, |n| n.name.clone())
    }

    /// The keys of all that is in the list
    fn keys(&self) -> Vec<String> {
        match self.page {
            Page::Containers => {
                let rows = rows(&self.containers, &self.query, &self.closed);
                rows.iter().map(Row::key).collect()
            }
            Page::Images => self.found_images().iter().map(|i| i.id.clone()).collect(),
            Page::Volumes => {
                let all = self.found_volumes();
                all.iter().map(|v| v.name.clone()).collect()
            }
            Page::Networks => self.found_networks().iter().map(|n| n.id.clone()).collect(),
            Page::Engine => Vec::new(),
        }
    }

    fn count(&self) -> usize {
        self.keys().len()
    }

    /// Where in the list is what was chosen
    fn position(&self) -> Option<usize> {
        let chosen = self.chosen.as_ref()?;
        self.keys().iter().position(|k| k == chosen)
    }

    fn range(&self, count: usize) -> std::ops::Range<usize> {
        self.range.0.min(count)..self.range.1.min(count)
    }

    fn picked(&self) -> Picked<'_> {
        if let Some(container) = self.open_container() {
            return Picked::Container(container);
        }
        let Some(key) = &self.chosen else {
            return Picked::Nothing;
        };
        let found = match self.page {
            Page::Containers => match key.strip_prefix("project:") {
                Some(name) => {
                    let all = self.project(name);
                    let first = all.first().map(|c| c.project());
                    first.map(|name| Picked::Project(name, all))
                }
                None => self.container(key).map(Picked::Container),
            },
            Page::Images => {
                let image = self.images.iter().find(|i| i.id == *key);
                image.map(Picked::Image)
            }
            Page::Volumes => {
                let volume = self.volumes.iter().find(|v| v.name == *key);
                volume.map(Picked::Volume)
            }
            Page::Networks => {
                let network = self.networks.iter().find(|n| n.id == *key);
                network.map(Picked::Network)
            }
            Page::Engine => None,
        };
        found.unwrap_or(Picked::Nothing)
    }

    /// The containers of what was chosen
    fn targets(&self) -> Vec<Container> {
        match self.picked() {
            Picked::Container(container) => vec![container.clone()],
            Picked::Project(_, all) => all.into_iter().cloned().collect(),
            _ => Vec::new(),
        }
    }

    /// Compose can read the files of projects, as they are here.
    fn has_compose(&self) -> bool {
        self.can.compose && self.engine().is_some_and(Engine::is_here)
    }

    /// Whether something in the menus and toolbars can be done now
    fn can_do(&self, name: &str) -> bool {
        let runs = self.health == Health::Runs;
        let picked = self.picked();
        match name {
            "back" => self.open.is_some() || (self.is_narrow() && !self.shows_side),
            "find" => match self.open {
                Some(_) => self.tab == Tab::Logs,
                None => runs && self.page != Page::Engine,
            },
            "run" | "pull" | "new-volume" | "new-network" | "clean" => runs,
            "compose-open" => runs && self.has_compose(),
            _ if !runs => {
                let always = [
                    "settings",
                    "close",
                    "look",
                    "again",
                    "toolbar",
                    "hide-problem",
                    "get-component",
                    "stop-component",
                    "component-info",
                    "show-components",
                    "copy-command",
                ];
                always.contains(&name) || name.starts_with("page-")
            }
            "toggle" | "restart" | "pause" | "kill" | "delete" | "up" | "down" => {
                self.can_change(name, &picked)
            }
            "info" | "logs" => matches!(picked, Picked::Container(_)),
            "terminal" => matches!(picked, Picked::Container(c) if c.state.is_up()),
            "browse" => match picked {
                Picked::Container(c) => c.state.is_up() && c.ports.iter().any(|p| p.is_web()),
                _ => false,
            },
            "copy-name" => !matches!(picked, Picked::Nothing),
            "copy-id" => matches!(
                picked,
                Picked::Container(_) | Picked::Image(_) | Picked::Network(_)
            ),
            _ => true,
        }
    }

    fn can_change(&self, name: &str, picked: &Picked) -> bool {
        let is_free = |c: &Container| !self.busy.contains(&c.id) && c.state != State::Leaving;
        let project = match picked {
            Picked::Container(c) => c.project(),
            Picked::Project(name, _) => *name,
            _ => "",
        };
        match (name, picked) {
            ("up", _) => {
                let mut all = self.containers.iter().filter(|c| c.project() == project);
                let has_files =
                    |c: &Container| c.compose.as_ref().is_some_and(|c| !c.files.is_empty());
                !project.is_empty() && self.has_compose() && all.any(has_files)
            }
            ("down", _) => {
                let mut all = self.containers.iter().filter(|c| c.project() == project);
                !project.is_empty() && all.all(is_free)
            }
            ("toggle" | "delete", Picked::Container(c)) => is_free(c),
            ("restart" | "kill", Picked::Container(c)) => is_free(c) && c.state.is_up(),
            ("pause", Picked::Container(c)) => {
                let is_right = matches!(c.state, State::Running | State::Paused);
                self.can.pause && is_right && is_free(c)
            }
            ("toggle", Picked::Project(_, all)) => all.iter().all(|c| is_free(c)),
            ("restart", Picked::Project(_, all)) => {
                picked.is_up() && all.iter().all(|c| is_free(c))
            }
            ("delete", Picked::Image(i)) => {
                !self.busy.contains(&i.id) && i.users(&self.containers).is_empty()
            }
            ("delete", Picked::Volume(v)) => {
                !self.busy.contains(&v.name) && v.users(&self.containers).is_empty()
            }
            ("delete", Picked::Network(n)) => {
                let is_used = !n.users(&self.containers).is_empty();
                !n.is_own && !is_used && !self.busy.contains(&n.id)
            }
            _ => false,
        }
    }

    // -- Engines ----------------------------------------------------------------

    fn look(&mut self) {
        self.looked = Instant::now();
        if !std::mem::replace(&mut self.is_looking, true) {
            (self.find)();
        }
    }

    /// Returns how long to wait until there is something to do again.
    fn wait(&mut self, now: Instant) -> Duration {
        if !self.is_open || self.health == Health::Runs || self.is_looking {
            return Duration::from_secs(3600);
        }
        if self.starting.is_some() && now >= self.started + STARTING {
            self.starting = None;
            self.draw();
        }
        let pause = match self.starting {
            Some(_) => SHORT_PAUSE,
            None => PAUSE,
        };
        let next = self.looked + pause;
        if now >= next {
            self.look();
            return pause;
        }
        next.saturating_duration_since(now)
    }

    /// Someone has looked for engines.
    fn found_engines(&mut self, engines: Vec<(Engine, Status)>, starters: Vec<Starter>) {
        self.is_looking = false;
        self.are_known = true;
        (self.engines, self.starters) = (engines, starters);
        let started = self.engines.iter().find(|(engine, status)| {
            self.starting.as_ref() == Some(&engine.name) && *status == Status::Runs
        });
        if let Some(id) = started.map(|(engine, _)| engine.id.clone()) {
            self.starting = None;
            self.choose_engine(Some(id));
        }
        if self.current.is_some() && self.engine().is_none() {
            self.is_by_hand = false;
            self.choose_engine(None);
        }
        self.pick_engine();
        self.draw();
    }

    /// Take the best one, unless there is one that runs or that someone wants.
    fn pick_engine(&mut self) {
        let is_gone = self.health == Health::Is(Error::Gone);
        if self.current.is_some() && (self.is_by_hand || !is_gone) {
            return;
        }
        let saved = self.settings.get("engine");
        let find = |is_it: &dyn Fn(&Engine, &Status) -> bool| {
            let found = self.engines.iter().find(|(e, s)| is_it(e, s));
            found.map(|(e, _)| e.id.clone())
        };
        let runs = |s: &Status| *s == Status::Runs;
        let best = find(&|e, s| e.id == saved && (runs(s) || *s == Status::Unknown))
            .or_else(|| find(&|e, s| e.is_default && runs(s)))
            .or_else(|| find(&|_, s| runs(s)))
            .or_else(|| find(&|_, s| matches!(s, Status::Is(e) if *e != Error::Gone)));
        if best.is_some() {
            self.choose_engine(best);
        }
    }

    fn choose_engine(&mut self, id: Option<String>) {
        if self.current == id {
            return;
        }
        self.current = id;
        self.terms.clear();
        self.info = Info::default();
        self.containers.clear();
        self.images.clear();
        self.volumes.clear();
        self.networks.clear();
        self.volume_sizes.clear();
        self.usage.clear();
        self.busy.clear();
        self.closed.clear();
        (self.open, self.details, self.chosen) = (None, None, None);
        self.close_sheet();
        self.connect();
    }

    /// Start to look at the current engine.
    fn connect(&mut self) {
        let engine = self.engine().cloned();
        self.backend = engine.as_ref().and_then(Engine::open);
        self.can = self.backend.as_ref().map_or(Can::NOTHING, |b| b.can());
        self.health = match engine.map(|e| e.place) {
            Some(engines::Place::Never(why)) => Health::Is(Error::Refused(why)),
            _ => Health::Connecting,
        };
        self.generation += 1;
        self.tell_worker(Ask::Engine(self.generation, self.backend.clone()));
        self.tell_worker(Ask::Page(self.page));
    }

    fn start_engine(&mut self, index: usize) {
        let Some(starter) = self.starters.get(index).cloned() else {
            return;
        };
        self.starting = Some(starter.name.clone());
        self.started = Instant::now();
        self.problem.clear();
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let result = starter.start();
            drop(sender.send(Input::Said(Said::Started(result))));
        });
        self.draw();
    }

    // -- What engines say -------------------------------------------------------

    fn polled(&mut self, polled: Polled) {
        if polled.generation != self.generation || !self.is_open {
            return;
        }
        match polled.what {
            What::Containers(Ok(all)) => self.new_containers(all),
            What::Containers(Err(e)) => {
                if self.health == Health::Runs {
                    self.terms.clear();
                    (self.open, self.details) = (None, None);
                    self.close_sheet();
                }
                self.health = Health::Is(e);
            }
            What::Info(info) => self.info = info,
            What::Images(mut images) => {
                images.sort_by(|a, b| {
                    let key = |i: &Image| i.names.is_empty();
                    key(a)
                        .cmp(&key(b))
                        .then_with(|| compare_names(&a.name(), &b.name()))
                });
                self.images = images;
            }
            What::Volumes(mut volumes) => {
                volumes.sort_by(|a, b| {
                    let order = a.is_anonymous.cmp(&b.is_anonymous);
                    order.then_with(|| compare_names(&a.name, &b.name))
                });
                self.volumes = volumes;
            }
            What::Networks(mut networks) => {
                networks.sort_by(|a, b| compare_names(&a.name, &b.name));
                self.networks = networks;
            }
            What::VolumeSizes(sizes) => self.volume_sizes = sizes,
            What::Usage(usage) => self.usage = usage,
            What::Details(details) => {
                if self.open.as_ref() == Some(&details.id) {
                    let old = self.details.as_ref().filter(|old| old.id == details.id);
                    if old.is_some_and(|old| old.started != details.started) {
                        // It has started again so fast that nobody has seen it stopped. Its log has ended with that.
                        let id = &details.id;
                        self.terms.retain(|t| !(t.is_logs() && t.container == *id));
                    }
                    self.details = Some(*details);
                    self.follow_tab();
                }
            }
        }
        self.draw();
    }

    fn new_containers(&mut self, all: Vec<Container>) {
        self.health = Health::Runs;
        let was_up = |id: &str| self.container(id).is_some_and(|c| c.state.is_up());
        let new = all.iter().filter(|c| c.state.is_up() && !was_up(&c.id));
        let new: Vec<String> = new.map(|c| c.id.clone()).collect();
        self.containers = all;
        if self.open_container().is_none() {
            (self.open, self.details) = (None, None);
        }
        let is_there = |id: &str| self.containers.iter().any(|c| c.id == id);
        self.terms.retain(|t| is_there(&t.container));
        // The logs of one that starts again go on.
        self.terms
            .retain(|t| !(t.is_logs() && t.has_ended() && new.contains(&t.container)));
        self.follow_tab();
    }

    /// Have what the tab of the container shows.
    fn follow_tab(&mut self) {
        let Some(container) = self.open_container() else {
            return;
        };
        let (id, is_up) = (container.id.clone(), container.state.is_up());
        match self.tab {
            Tab::Logs => self.open_logs(&id),
            Tab::Terminal if is_up => self.open_shell(&id),
            _ => {}
        }
    }

    fn said(&mut self, said: Said) {
        match said {
            Said::Done(ids, problem) => {
                self.pending = self.pending.saturating_sub(1);
                for id in &ids {
                    self.busy.remove(id);
                }
                self.tell_worker(Ask::Again);
                if let Some(problem) = problem {
                    self.fail(problem);
                }
                self.end_if_idle();
            }
            Said::Started(Ok(())) => self.look(),
            Said::Started(Err(why)) => {
                let name = self.starting.take().unwrap_or_default();
                self.problem = tr!("Couldn’t start {name}: {error}", name, error = why);
            }
            Said::Exposed(image, ports) => {
                if let Some(Sheet::Run(run)) = &mut self.sheet {
                    run.offer(&image, &ports);
                }
            }
            Said::Ran(number, result) => {
                self.pending = self.pending.saturating_sub(1);
                self.tell_worker(Ask::Again);
                let is_last = number == self.awaited;
                let waits = is_last && matches!(&self.sheet, Some(Sheet::Run(run)) if run.is_busy);
                match (result, waits) {
                    (Ok(()), true) => self.close_sheet(),
                    (Ok(()), false) => {}
                    (Err(why), true) => {
                        if let Some(Sheet::Run(run)) = &mut self.sheet {
                            (run.is_busy, run.problem) = (false, why);
                        }
                    }
                    (Err(why), false) => self.fail(why),
                }
                self.end_if_idle();
            }
            Said::Unused(number, found) => {
                if let Some(Sheet::Clean(clean)) = &mut self.sheet
                    && matches!(clean, Clean::Looks(n) if *n == number)
                {
                    clean.found(found);
                }
            }
            Said::Cleaned(words) => {
                self.pending = self.pending.saturating_sub(1);
                self.tell_worker(Ask::Again);
                if let Some(Sheet::Clean(clean)) = &mut self.sheet
                    && matches!(clean, Clean::Works)
                {
                    *clean = Clean::Done(words);
                }
                self.end_if_idle();
            }
            Said::Task(n, step) => self.task_step(n, step),
        }
        self.draw();
    }

    /// Something didn't work. If there is no window, the desktop shows it.
    fn fail(&mut self, problem: String) {
        if !self.is_open {
            self.notify(tr!("Containers"), &problem);
        }
        self.problem = problem;
    }

    fn notify(&self, title: &str, body: &str) {
        let note = [
            val("app", tr!("Containers")),
            val("app-id", APP),
            val("summary", title),
            val("body", cut(&shown(body), 400)),
            flag("transient"),
        ];
        self.page(|page| page.put("notification", "note", &note));
    }

    /// What is said while Podman is being installed
    fn heard(&mut self, news: component::News) {
        match self.installer.hear(news, &self.out) {
            component::Heard::Nothing => return,
            component::Heard::Changed => {}
            component::Heard::Installed => self.look(),
        }
        self.draw();
        self.end_if_idle();
    }

    // -- Doing something --------------------------------------------------------

    /// Do something in a thread, which returns what went wrong.
    fn work(
        &mut self,
        ids: Vec<String>,
        act: impl FnOnce(&dyn Backend) -> Option<String> + Send + 'static,
    ) {
        let Some(backend) = self.backend.clone() else {
            return;
        };
        self.busy.extend(ids.iter().cloned());
        self.pending += 1;
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let problem = act(&*backend);
            drop(sender.send(Input::Said(Said::Done(ids, problem))));
        });
    }

    fn change(&mut self, targets: Vec<Container>, change: Change) {
        let ids = targets.iter().map(|c| c.id.clone()).collect();
        self.work(ids, move |backend| {
            let act = |c: &Container| {
                let done = backend.change(&c.id, change);
                done.err().map(|e| couldnt(change, &c.name, &e))
            };
            match change {
                // Those that others need come first.
                Change::Start => in_order(targets).iter().find_map(act),
                _ => together(&targets, act),
            }
        });
    }

    fn toggle(&mut self) {
        let is_up = self.picked().is_up();
        let mut targets = self.targets();
        targets.retain(|c| c.state.is_up() == is_up);
        self.change(targets, if is_up { Change::Stop } else { Change::Start });
    }

    /// Someone has said yes.
    fn delete(&mut self, page: Page, id: &str, with_volumes: bool) {
        let failed = |name: &str| {
            let name = name.to_owned();
            move |e: Error| couldnt_delete(&name, &e)
        };
        match page {
            Page::Containers => {
                let targets = self.container(id).cloned().into_iter().collect();
                self.terms.retain(|t| t.container != id);
                if self.open.as_deref() == Some(id) {
                    self.leave();
                }
                self.change(targets, Change::Delete { with_volumes });
            }
            Page::Images => {
                let Some(image) = self.images.iter().find(|i| i.id == id).cloned() else {
                    return;
                };
                let failed = failed(&image.name());
                self.work(vec![id.to_owned()], move |backend| {
                    backend.delete_image(&image).err().map(failed)
                });
            }
            Page::Volumes => {
                let (failed, name) = (failed(id), id.to_owned());
                self.work(vec![id.to_owned()], move |backend| {
                    backend.delete_volume(&name).err().map(failed)
                });
            }
            Page::Networks => {
                let Some(network) = self.networks.iter().find(|n| n.id == id).cloned() else {
                    return;
                };
                let failed = failed(&network.name);
                self.work(vec![id.to_owned()], move |backend| {
                    backend.delete_network(&network.id).err().map(failed)
                });
            }
            Page::Engine => {}
        }
    }

    /// Delete the containers and networks of a project.
    fn compose_down(&mut self, project: &str) {
        let targets: Vec<_> = self.project(project).into_iter().cloned().collect();
        let networks = self.networks.iter().filter(|n| n.project == project);
        let networks: Vec<_> = networks.filter(|n| !n.is_own).cloned().collect();
        let ids = targets.iter().map(|c| c.id.clone()).collect();
        self.work(ids, move |backend| {
            together(&targets, |c| {
                let delete = Change::Delete {
                    with_volumes: false,
                };
                let is_up = c.state.is_up();
                let stopped = if is_up {
                    backend.change(&c.id, Change::Stop)
                } else {
                    Ok(())
                };
                let done = stopped.and_then(|()| backend.change(&c.id, delete));
                done.err().map(|e| couldnt_delete(&c.name, &e))
            })
            .or_else(|| {
                networks.iter().find_map(|n| {
                    let done = backend.delete_network(&n.id);
                    done.err().map(|e| couldnt_delete(&n.name, &e))
                })
            })
        });
    }

    // -- Tasks --------------------------------------------------------------------

    fn add_task(&mut self, task: Task) -> u64 {
        self.next += 1;
        let n = self.next;
        self.page(|page| page.put("task", &format!("task-{n}"), &task.props()));
        self.tasks.insert(n, task);
        n
    }

    /// Get an image, and then make a container of it if someone wants that.
    fn pull(&mut self, image: &str, then: Option<New>) {
        let Some(backend) = self.backend.clone() else {
            return;
        };
        let name = shown(image);
        let task = Task::new(
            tr!("Pulling “{name}”", name),
            match then {
                Some(_) => tr!("“{name}” is running.", name),
                None => tr!("“{name}” was pulled.", name),
            },
            tr!("Couldn’t pull “{name}”", name),
        );
        let stop = task.stop.clone();
        let n = self.add_task(task);
        let (image, sender) = (image.to_owned(), self.sender.clone());
        std::thread::spawn(move || {
            let tell = |step| drop(sender.send(Input::Said(Said::Task(n, step))));
            let mut last: Option<Instant> = None;
            let mut at = |progress| {
                if last.is_none_or(|l| l.elapsed() >= STEP) {
                    last = Some(Instant::now());
                    tell(Step::At(progress));
                }
            };
            let mut done = backend.pull(&image, &mut at, &stop);
            if let Some(new) = then.filter(|_| done.is_ok() && !stop.is_over()) {
                tell(Step::Does(tr!("Starting the container…").to_owned()));
                done = backend.run(&new);
            }
            tell(Step::Ended(done.map_err(|e| e.to_string())));
        });
    }

    fn compose_up(&mut self, up: Up) {
        let Some(backend) = self.backend.clone() else {
            return;
        };
        let name = shown(&up.name());
        let task = Task::new(
            tr!("Starting “{name}”", name),
            tr!("“{name}” is running.", name),
            tr!("Couldn’t start “{name}”", name),
        );
        let n = self.add_task(task);
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let tell = move |step| drop(sender.send(Input::Said(Said::Task(n, step))));
            let Some(tool) = compose::find() else {
                return tell(Step::Ended(Err(tr_now!(compose::MISSING).to_owned())));
            };
            let Some(host) = backend.docker_host() else {
                return tell(Step::Ended(Err(Error::Gone.to_string())));
            };
            let said = tell.clone();
            let job = Job::start(&mut up.command(&tool, &host), move |what| match what {
                component::What::At(done, all) => said(Step::At(Progress { done, all })),
                component::What::Percent(_) => {}
                component::What::Does(what) => said(Step::Does(what)),
                component::What::Ended(result) => said(Step::Ended(result)),
            });
            tell(match job {
                Ok(job) => Step::Job(job),
                Err(e) => Step::Ended(Err(e.to_string())),
            });
        });
    }

    fn task_step(&mut self, n: u64, step: Step) {
        let Some(task) = self.tasks.get_mut(&n) else {
            return;
        };
        match step {
            Step::At(at) => task.at = at,
            Step::Does(what) => (task.status, task.at) = (what, Progress::default()),
            Step::Job(job) => {
                if task.is_stopped {
                    job.stop();
                }
                task.job = Some(job);
                return;
            }
            Step::Ended(result) => return self.end_task(n, result),
        }
        // `done` and `total` may have to go, so it is said again as a whole.
        let props = task.props();
        self.page(|page| page.put("task", &format!("task-{n}"), &props));
    }

    fn end_task(&mut self, n: u64, result: Result<(), String>) {
        let Some(task) = self.tasks.remove(&n) else {
            return;
        };
        self.page(|page| page.remove("task", &format!("task-{n}")));
        self.tell_worker(Ask::Again);
        match result {
            Ok(()) if !self.is_open => self.notify(tr!("Containers"), &task.done),
            Err(why) if !task.is_stopped => self.fail(format!("{}: {why}", task.failed)),
            _ => {}
        }
        self.end_if_idle();
    }

    // -- Sheets -------------------------------------------------------------------

    fn show_sheet(&mut self, sheet: Sheet) {
        self.close_sheet();
        self.page(|page| sheets::open(self, &sheet, page));
        self.sheet = Some(sheet);
        self.draw();
    }

    fn close_sheet(&mut self) {
        match self.sheet.take() {
            None => {}
            Some(Sheet::Run(_) | Sheet::Clean(_)) => {
                self.drawn.sheet.clear();
                self.page(|page| page.remove("app-window", "sheet"));
            }
            Some(_) => self.page(|page| page.remove("alert", "ask")),
        }
    }

    fn show_run(&mut self) {
        let image = match self.picked() {
            Picked::Image(image) => image.names.first().cloned(),
            _ => None,
        };
        let mut run = Run::default();
        if let Some(image) = image {
            run.form.image.clone_from(&image);
            if let Some(backend) = self.backend.clone() {
                let sender = self.sender.clone();
                std::thread::spawn(move || {
                    let ports = backend.exposed(&image);
                    drop(sender.send(Input::Said(Said::Exposed(image, ports))));
                });
            }
        }
        self.show_sheet(Sheet::Run(run));
        self.page(|page| page.focus("run-image", ""));
    }

    /// Someone wants the container that is in the sheet.
    fn run(&mut self) {
        let Some(Sheet::Run(run)) = &mut self.sheet else {
            return;
        };
        if run.is_busy {
            return;
        }
        let new = match run.form.read(&folders::home().to_string_lossy()) {
            Ok(new) => new,
            Err(why) => {
                run.problem = why;
                return;
            }
        };
        let mut names = self.images.iter().flat_map(|i| &i.names);
        if !names.any(|n| is_same_image(n, &new.image)) {
            self.close_sheet();
            return self.pull(&new.image.clone(), Some(new));
        }
        let Some(backend) = self.backend.clone() else {
            return;
        };
        run.is_busy = true;
        run.problem.clear();
        self.pending += 1;
        self.awaited += 1;
        let (number, sender) = (self.awaited, self.sender.clone());
        std::thread::spawn(move || {
            let result = backend.run(&new).map_err(|e| e.to_string());
            drop(sender.send(Input::Said(Said::Ran(number, result))));
        });
    }

    fn show_clean(&mut self) {
        let Some(backend) = self.backend.clone() else {
            return;
        };
        self.awaited += 1;
        let number = self.awaited;
        self.show_sheet(Sheet::Clean(Clean::Looks(number)));
        self.page(|page| page.focus("sheet-body", ""));
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let found = sheets::look(&*backend).map_err(|e| e.to_string());
            drop(sender.send(Input::Said(Said::Unused(number, found))));
        });
    }

    fn clean(&mut self) {
        let (Some(Sheet::Clean(clean)), Some(backend)) = (&mut self.sheet, self.backend.clone())
        else {
            return;
        };
        let wanted = clean.wanted();
        if wanted.is_empty() {
            return;
        }
        *clean = Clean::Works;
        self.pending += 1;
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let words = sheets::delete(&*backend, &wanted);
            drop(sender.send(Input::Said(Said::Cleaned(words))));
        });
    }

    /// A button of an alert
    fn answered(&mut self, answer: &Answer) {
        if answer.button != "yes" {
            return self.close_sheet();
        }
        let text = answer.text.trim().to_owned();
        let is_wrong = match &self.sheet {
            Some(Sheet::Pull) => !form::is_image(&text),
            Some(Sheet::NewVolume | Sheet::NewNetwork) => !form::is_name(&text),
            _ => false,
        };
        if let Some(sheet) = self.sheet.as_ref().filter(|_| is_wrong) {
            // What was typed stays.
            return self.page(|page| sheets::complain(sheet, page));
        }
        let sheet = self.sheet.take();
        self.page(|page| page.remove("alert", "ask"));
        match sheet {
            Some(Sheet::Pull) => self.pull(&form::with_tag(&text), None),
            Some(Sheet::NewVolume) => self.work(Vec::new(), move |backend| {
                let done = backend.create_volume(&text);
                done.err()
                    .map(|e| tr!("Couldn’t create “{name}”: {error}", name = text, error = e))
            }),
            Some(Sheet::NewNetwork) => self.work(Vec::new(), move |backend| {
                let done = backend.create_network(&text);
                done.err()
                    .map(|e| tr!("Couldn’t create “{name}”: {error}", name = text, error = e))
            }),
            Some(Sheet::Delete(page, id)) => self.delete(page, &id, answer.is_checked),
            Some(Sheet::Down(project)) => self.compose_down(&project),
            Some(Sheet::Up(up)) => self.compose_up(up),
            Some(Sheet::Run(_) | Sheet::Clean(_)) | None => {}
        }
        self.draw();
    }

    // -- What people do -------------------------------------------------------------

    fn copy(&mut self, text: String, seat: &str) {
        if text.is_empty() {
            return;
        }
        let mut page = byo_kit::page::Page::new(());
        self.copied.put(&mut page, text, seat);
        page.send(&self.out);
    }

    /// A terminal isn't in it, as an address shouldn't start a program.
    fn route(&self) -> String {
        if let Some(container) = self.open_container() {
            let logs = (self.tab == Tab::Logs).then_some("logs");
            return routes::of(["containers", &container.name].into_iter().chain(logs));
        }
        let page = draw::PAGES.iter().find(|p| p.0 == self.page);
        routes::of([page.map_or("engine", |p| p.1)])
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn navigate(&mut self, route: &str, seat: &str) -> bool {
        let Some(parts) = routes::parts(route) else {
            return false;
        };
        let parts: Vec<_> = parts.iter().map(String::as_str).collect();
        let (tab, name) = match parts.as_slice() {
            [] => return self.navigate("/containers", seat),
            ["containers", name] => (Tab::Info, *name),
            ["containers", name, "logs"] => (Tab::Logs, *name),
            [page] => {
                let known = draw::PAGES.iter().find(|p| p.1 == *page).map(|p| p.0);
                let Some(page) = known.or((*page == "engine").then_some(Page::Engine)) else {
                    return false;
                };
                self.go_to(page);
                self.draw();
                return true;
            }
            _ => return false,
        };
        let found = self.containers.iter().find(|c| c.name == name);
        let Some(id) = found.map(|c| c.id.clone()) else {
            return false;
        };
        if self.open.as_ref() != Some(&id) {
            self.go_to(Page::Containers);
            self.chosen = Some(id);
        }
        self.shows_side = false;
        self.enter(tab, seat);
        true
    }

    fn go_to(&mut self, page: Page) {
        self.leave();
        self.shows_side = false;
        if self.page != page {
            self.page = page;
            self.query.clear();
            self.chosen = None;
            self.range = (0, 0);
            self.tell_worker(Ask::Page(page));
        }
    }

    /// Show one container.
    fn enter(&mut self, tab: Tab, seat: &str) {
        let Picked::Container(container) = self.picked() else {
            return;
        };
        let id = container.id.clone();
        if self.open.as_ref() != Some(&id) {
            self.close_logs();
            self.log_query.clear();
            (self.details, self.shows_values) = (None, false);
            self.open = Some(id.clone());
            self.tell_worker(Ask::Open(Some(id)));
        }
        self.tab = tab;
        self.follow_tab();
        self.draw();
        self.focus_term(seat);
    }

    /// Go back to the list. Terminals go on.
    fn leave(&mut self) {
        if let Some(id) = self.open.take() {
            self.chosen = Some(id);
            (self.details, self.shows_values) = (None, false);
            self.terms.retain(|t| !t.is_logs() && !t.has_ended());
            self.tell_worker(Ask::Open(None));
        }
    }

    fn browse(&mut self, container: &str, port: Option<u16>) {
        let host = self.engine().map_or("localhost", Engine::host);
        let container = self.container(container);
        let mut ports = container.into_iter().flat_map(|c| &c.ports);
        let port = ports.find(|p| p.is_web() && (port.is_none() || p.outside == port));
        if let (Some(url), Some(opener)) = (port.and_then(|p| p.url(host)), self.opener.clone()) {
            self.ask("open", &opener, &[val("url", url)], Asked::Open);
        }
    }

    fn ask_for_file(&mut self) {
        let props = [
            val("mode", "open"),
            val("title", tr!("Open Compose File")),
            val(
                "filters",
                format!(
                    "{}:*.yaml *.yml;{}:*",
                    tr!("Compose files"),
                    tr!("All files")
                ),
            ),
            val("parent", "w"),
        ];
        self.page(|page| page.put("file-dialog", "open-file", &props));
    }

    /// Something from a menu or a button. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        if !self.can_do(name) {
            return false;
        }
        let page = draw::PAGES
            .iter()
            .find(|(_, page, ..)| name.strip_prefix("page-") == Some(*page));
        if let Some((page, ..)) = page {
            self.go_to(*page);
            self.draw();
            return true;
        }
        match name {
            "back" if self.open.is_some() => self.leave(),
            "back" => self.shows_side = true,
            "close" => self.close(),
            "settings" => self.settings.show(seat, &self.out),
            "toolbar" => {
                let props = (!seat.is_empty()).then(|| val("seat", seat));
                self.page(|page| page.message("customize", "bar-top", props.as_slice()));
            }
            "find" => {
                let field = if self.open.is_some() {
                    "log-find"
                } else {
                    "find"
                };
                self.page(|page| page.focus(field, seat));
            }
            "look" | "again" => {
                self.installer.look_again();
                self.problem.clear();
                self.look();
            }
            "get-component" | "stop-component" | "component-info" | "show-components" => {
                self.installer.act(name, &self.out);
            }
            "copy-command" => {
                let command = self.installer.command().unwrap_or_default();
                self.copy(command, seat);
            }
            "hide-problem" => self.problem.clear(),
            "run" => self.show_run(),
            "pull" => self.show_sheet(Sheet::Pull),
            "new-volume" => self.show_sheet(Sheet::NewVolume),
            "new-network" => self.show_sheet(Sheet::NewNetwork),
            "clean" => self.show_clean(),
            "compose-open" => self.ask_for_file(),
            "toggle" => self.toggle(),
            "restart" => {
                let mut targets = self.targets();
                targets.retain(|c| c.state.is_up());
                self.change(targets, Change::Restart);
            }
            "pause" => {
                let change = match self.picked().is_paused() {
                    true => Change::Resume,
                    false => Change::Pause,
                };
                self.change(self.targets(), change);
            }
            "kill" => self.change(self.targets(), Change::Kill),
            "delete" => {
                let id = match self.picked() {
                    Picked::Container(c) => c.id.clone(),
                    Picked::Image(i) => i.id.clone(),
                    Picked::Volume(v) => v.name.clone(),
                    Picked::Network(n) => n.id.clone(),
                    _ => return false,
                };
                self.show_sheet(Sheet::Delete(self.page, id));
            }
            "up" | "down" => {
                let project = match self.picked() {
                    Picked::Container(c) => c.project().to_owned(),
                    Picked::Project(name, _) => name.to_owned(),
                    _ => return false,
                };
                match (name, Up::of(&self.containers, &project)) {
                    ("down", _) => self.show_sheet(Sheet::Down(project)),
                    (_, Some(up)) => self.show_sheet(Sheet::Up(up)),
                    (_, None) => {
                        let project = shown(&project);
                        self.problem =
                            tr!("The Compose files of “{project}” weren’t found.", project);
                    }
                }
            }
            "info" => self.enter(Tab::Info, seat),
            "logs" => self.enter(Tab::Logs, seat),
            "terminal" => self.enter(Tab::Terminal, seat),
            "browse" => {
                if let Some(container) = self.targets().first() {
                    self.browse(&container.id, None);
                }
            }
            "copy-name" => {
                let name = match self.picked() {
                    Picked::Nothing => return false,
                    Picked::Container(c) => c.name.clone(),
                    Picked::Project(name, _) => name.to_owned(),
                    Picked::Image(i) => i.name(),
                    Picked::Volume(v) => v.name.clone(),
                    Picked::Network(n) => n.name.clone(),
                };
                self.copy(name, seat);
            }
            "copy-id" => {
                let id = match self.picked() {
                    Picked::Container(c) => c.id.clone(),
                    Picked::Image(i) => i.id.clone(),
                    Picked::Network(n) => n.id.clone(),
                    _ => return false,
                };
                self.copy(id, seat);
            }
            "copy-logs" => self.copy_logs(seat),
            "logs-end" => self.scroll_logs_to_end(),
            "values" => self.shows_values = !self.shows_values,
            _ => return false,
        }
        self.draw();
        true
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let found = byo_kit::menus::pressed(&draw::MENUS, props);
        let target = get(props, "target").unwrap_or("body");
        let is_in_field = target != "body" && !target.starts_with("list-");
        if let Some(name) = found {
            // It deletes text there.
            let is_text = is_in_field && name == "delete";
            return !is_text && self.act(name, seat);
        }
        match get(props, "key").unwrap_or_default() {
            "Escape" if self.open.is_some() => self.act("back", seat),
            "Delete" | "Backspace" if !is_in_field => self.act("delete", seat),
            _ => false,
        }
    }

    /// Something in the sidebar
    fn choose_place(&mut self, index: usize) {
        if let Some((page, ..)) = draw::PAGES.get(index) {
            return self.go_to(*page);
        }
        let engine = index.checked_sub(draw::PAGES.len() + 1);
        let engine = engine.and_then(|i| self.engines.get(i));
        if let Some(id) = engine.map(|(engine, _)| engine.id.clone()) {
            self.is_by_hand = true;
            self.settings.set("engine", &id, &self.out);
            self.go_to(Page::Engine);
            self.choose_engine(Some(id));
        }
    }

    // -- Commands -------------------------------------------------------------------

    /// Returns the answer.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> Vec<Prop> {
        if let Some(answer) = self.term_event(kind, id, props) {
            return answer;
        }
        let is_handled = self.other_event(kind, id, props);
        vec![val("handled", is_handled.to_string())]
    }

    fn other_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return true,
            Heard::Changed { key, is_first } => {
                match key {
                    "engine" if is_first && !self.is_by_hand => self.take_saved(),
                    "log-lines" | "timestamps" => {
                        self.close_logs();
                        self.follow_tab();
                    }
                    _ => {}
                }
                self.draw();
                return true;
            }
        }
        if self.installer.event(kind, id, &self.out) {
            self.draw();
            return true;
        }
        match (id, kind) {
            (_, "ping") => {}
            ("main", "activate") => self.show(),
            ("main", "open") => {
                self.show();
                let paths = get(props, "paths").unwrap_or_default();
                self.open_file(paths.lines().next());
            }
            ("main", "action") => {
                self.show();
                return self.act("settings", seat);
            }
            ("main", "quit") => {
                self.close();
                self.tasks.values_mut().for_each(Task::stop);
                self.has_ended = true;
            }
            ("w", "close") => self.close(),
            ("w" | "sheet", "configure") => {
                // Rows have another height there.
                if id == "w" && byo_kit::device::configured("w", props) {
                    self.draw();
                }
                self.page(|page| page.resize(id, props));
            }
            ("w", "activate") => {
                let list = draw::list_of(self.page);
                match self.drawn.stage.has(list) {
                    true => self.page(|page| page.focus(list, seat)),
                    false => self.focus_term(seat),
                }
            }
            ("sheet", "close") => self.close_sheet(),
            ("sheet-body", "keydown") => match get(props, "key") {
                Some("Escape") => self.close_sheet(),
                _ => return false,
            },
            ("body", "keydown") => return self.key(props, seat),
            ("split", "navigate") => {
                return self.navigate(get(props, "route").unwrap_or_default(), seat);
            }
            ("split", "back") => return self.act("back", seat),
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("places", "select") => {
                if let Some(index) = get(props, "selected").and_then(|s| s.trim().parse().ok()) {
                    self.choose_place(index);
                }
                self.draw();
            }
            ("find", "input") => {
                value.clone_into(&mut self.query);
                self.draw();
            }
            ("log-find", "input") => {
                self.search_logs(value);
                self.draw();
            }
            ("tab", "change") => {
                let tab = draw::TABS.iter().find(|(_, name, _)| *name == value);
                self.enter(tab.map_or(Tab::Info, |(tab, ..)| *tab), seat);
            }
            ("stage", "pointerdown") => {
                if !context::is_wanted(props, "item-") {
                    return false;
                }
                let items = draw::context(self);
                if items.is_empty() {
                    return false;
                }
                self.page(|page| context::open("popup", props, &items, page));
            }
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("open-file", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", "open-file"));
                self.open_file(get(props, "paths").unwrap_or_default().lines().next());
            }
            ("ask", "press") => self.answered(&Answer::of(props)),
            _ if id.starts_with("list-") => return self.list_event(kind, id, props),
            _ => return self.part_event(kind, id, props),
        }
        true
    }

    /// The setting has come after the engines were found.
    fn take_saved(&mut self) {
        let saved = self.settings.get("engine");
        let is_there = self
            .engines
            .iter()
            .any(|(e, s)| e.id == saved && matches!(s, Status::Runs | Status::Unknown));
        if is_there {
            let saved = saved.to_owned();
            self.choose_engine(Some(saved));
        }
    }

    fn open_file(&mut self, path: Option<&str>) {
        let Some(path) = path else {
            return;
        };
        match self.can_do("compose-open") {
            true => self.show_sheet(Sheet::Up(Up::file(path))),
            false => self.complain(tr!("This engine can’t open Compose files.").to_owned()),
        }
    }

    fn list_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        // One that is gone may still have something to say.
        if id != draw::list_of(self.page) {
            return false;
        }
        let seat = get(props, "seat").unwrap_or_default();
        let key = |name| {
            let index: usize = get(props, name)?.trim().parse().ok()?;
            self.keys().get(index).cloned()
        };
        match kind {
            "range" => {
                let at = |name| number(props, name).unwrap_or(0.0) as usize;
                self.range = (at("first"), at("last") + 1);
            }
            "select" => self.chosen = key("selected"),
            "open" => {
                let key = key("index");
                self.chosen = key.or(self.chosen.take());
                let (what, project) = match self.picked() {
                    Picked::Container(_) => ("info", None),
                    Picked::Image(_) => ("run", None),
                    Picked::Project(name, _) => ("fold", Some(name.to_owned())),
                    _ => return false,
                };
                match project {
                    Some(project) => self.fold(&project),
                    None => return self.act(what, seat),
                }
            }
            _ => return false,
        }
        self.draw();
        true
    }

    fn fold(&mut self, project: &str) {
        if !self.closed.remove(project) {
            self.closed.insert(project.to_owned());
        }
    }

    /// Events of what has a name in two parts
    fn part_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        let is_on = match get(props, "checked") {
            Some(checked) => checked == "true",
            None => has(props, "checked"),
        };
        let Some((start, name)) = id.split_once('-') else {
            return false;
        };
        match (start, kind) {
            ("do" | "here" | "menu" | "pop", "press" | "activate") => return self.act(name, seat),
            ("start", "press") => {
                if let Ok(index) = name.parse() {
                    self.start_engine(index);
                }
            }
            ("sheet", "press") => {
                match name {
                    "run" => self.run(),
                    "clean" => self.clean(),
                    _ => self.close_sheet(),
                }
                self.draw();
            }
            ("run", "input" | "change") => {
                let Some(Sheet::Run(run)) = &mut self.sheet else {
                    return false;
                };
                run.set(name, value, is_on);
                self.draw();
            }
            ("heap", "change") => {
                let Some(Sheet::Clean(clean)) = &mut self.sheet else {
                    return false;
                };
                clean.want(name, is_on);
                self.draw();
            }
            ("fold", "pointerdown") => {
                let mut projects = self.containers.iter().map(Container::project);
                let is_it = |p: &&str| safe(&format!("project:{p}")) == name;
                if let Some(project) = projects.find(is_it).map(str::to_owned) {
                    self.fold(&project);
                }
                self.draw();
            }
            ("port", "pointerdown") => {
                let Some((key, port)) = name.rsplit_once('-') else {
                    return false;
                };
                let id = match key {
                    "info" => self.open.clone(),
                    key => {
                        let found = self.containers.iter().find(|c| safe(&c.id) == key);
                        found.map(|c| c.id.clone())
                    }
                };
                if let (Some(id), Ok(port)) = (id, port.parse()) {
                    self.browse(&id, Some(port));
                }
            }
            ("task", "cancel") => {
                let task = name.parse().ok().and_then(|n: u64| self.tasks.get_mut(&n));
                if let Some(task) = task {
                    task.stop();
                }
            }
            ("task", "activate") => self.show(),
            _ => return false,
        }
        true
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                let answer = self.copied.answer(kind.as_str(), &target, &props);
                let answer = answer.unwrap_or_else(|| vec![val("error", "unhandled")]);
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let answer = self.event(kind.as_str(), &id, &props);
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            Command::Response { seq, props, .. } => self.responded(seq, &props),
            Command::Upsert { kind, id, .. } if kind == "opener" => {
                self.opener = Some(id.to_string());
            }
            Command::Destroy { kind, .. } if kind == "opener" => self.opener = None,
            Command::Upsert { kind, id, props } if kind == "clipboard" => {
                if !has(&props, "primary") {
                    let seat = get(&props, "seat").unwrap_or_default().to_owned();
                    self.clips.insert(seat, id.to_string());
                }
            }
            Command::Destroy { kind, id } if kind == "clipboard" => {
                self.clips.retain(|_, clip| *clip != *id);
            }
            _ => {}
        }
    }

    fn responded(&mut self, seq: u64, props: &[Prop]) {
        match self.asked.remove(&seq) {
            Some(Asked::Write(n, count)) => {
                if let Some(error) = get(props, "error") {
                    tracing::warn!("some output is lost: {error}");
                }
                self.written(n, count);
            }
            Some(Asked::Selection(seat)) => {
                let text = get(props, "text").unwrap_or_default().to_owned();
                self.copy(text, &seat);
            }
            Some(Asked::Paste(n)) => self.pasted(n, props),
            Some(Asked::Open) => {
                if let Some(error) = get(props, "error") {
                    self.complain(tr!("Couldn’t open the browser: {error}", error));
                }
            }
            None => {}
        }
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let (asks, asked) = mpsc::channel();
    let says = sender.clone();
    let worker = std::thread::spawn(move || {
        worker::run(&asked, move |polled| {
            drop(says.send(Input::Polled(polled)));
        });
    });
    let says = sender.clone();
    let find = Box::new(move || {
        let says = says.clone();
        std::thread::spawn(move || {
            let found = engines::ask_all(Here::new().find());
            drop(says.send(Input::Engines(found, engines::starters())));
        });
    });
    let out = SharedOut::new(io::stdout());
    let mut app = App::new(out, sender.clone(), asks, find);
    let news = sender.clone();
    app.installer
        .tell(move |said| drop(news.send(Input::Component(said))));
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::Gone);
    });
    app.show();
    app.look();
    for argument in std::env::args().skip(1) {
        match argument.as_str() {
            "--settings" => drop(app.act("settings", "")),
            other => tracing::warn!("unknown argument: {other}"),
        }
    }
    while !app.has_ended {
        let wait = app.wait(Instant::now());
        match inputs.recv_timeout(wait) {
            Ok(Input::Commands(commands)) => {
                if byo_kit::formats::is_new(&commands) {
                    app.draw();
                }
                commands.into_iter().for_each(|c| app.command(c));
            }
            Ok(Input::Engines(engines, starters)) => app.found_engines(engines, starters),
            Ok(Input::Polled(polled)) => app.polled(polled),
            Ok(Input::Said(said)) => app.said(said),
            Ok(Input::Term(n, told)) => app.told(n, told),
            Ok(Input::Component(news)) => app.heard(news),
            Ok(Input::Gone) => break,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    // The thread may have the last word with an `ssh` that has to end, too.
    drop(app);
    let end = Instant::now() + Duration::from_secs(2);
    while !worker.is_finished() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(test)]
mod tests;

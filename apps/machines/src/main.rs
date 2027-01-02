//! Virtual machines, which QEMU runs. It is a program of its own, and only this app talks to it. See `MACHINES.md`.

mod disk;
mod display;
mod draw;
mod engine;
mod guest;
mod machine;
mod qemu;
mod qmp;
mod settings;
mod system;

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::mime;
use byo::{Command, Prop};
use byo_kit::alert::Answer;
use byo_kit::component::{self, Installer};
use byo_kit::copied::Copied;
use byo_kit::out::{Image, SharedOut, clean, val};
use byo_kit::page::{Page, Parts, cut};
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};
use byo_kit::tr;
use byo_kit::{context, folders, help, routes, uri};
use serde_json::{Value, json};

use crate::disk::Info;
use crate::display::Display;
use crate::engine::{Change, Control, Link, New, Said, Source, Wish};
use crate::guest::Guest;
use crate::machine::{Arch, Machine, Port, System};
use crate::qemu::{Found, Program};

const APP: &str = "org.byo.Machines";
const LIST: &str = "text/uri-list";

/// Without anyone who has the settings, there are the usual ones.
const UNKNOWN: Duration = Duration::from_secs(2);

/// The window has had the same size for so long, so machines can get it, too.
const CALM: Duration = Duration::from_millis(300);

/// How often there are new pictures in the list, and how long hidden machines may draw for that
const OFTEN: Duration = Duration::from_secs(10);
const PEEK: Duration = Duration::from_secs(1);

/// Systems may take some time to shut down, but usually less than this.
const ENDING: Duration = Duration::from_secs(90);

/// QEMU ends at once if it is told to. After that, there are other ways.
const FORCED: Duration = Duration::from_secs(3);

/// If the desktop has ended, so do we.
const HURRY: Duration = Duration::from_secs(20);

/// Who asked for text of a machine isn't kept waiting.
const PATIENCE: Duration = Duration::from_secs(3);

/// The largest disk that can be made here, in gigabytes
const MOST_DISK: u32 = 16384;

/// Text that is larger isn't given to machines.
const MOST_TEXT: u64 = 16 << 20;

enum Input {
    Commands(Vec<Command>),
    Said(Said),
    /// About installing QEMU
    Component(component::News),
    /// The orchestrator has gone.
    Gone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Starting,
    Running,
    Paused,
}

/// A machine that runs
struct Run {
    phase: Phase,
    control: Option<Box<dyn Control>>,
    display: Option<Box<dyn Display>>,
    guest: Guest,
    /// When it was told to shut down
    ending: Option<Instant>,
    /// When it was told to end at once
    forced: Option<Instant>,
}

impl Run {
    fn new() -> Self {
        Self {
            phase: Phase::Starting,
            control: None,
            display: None,
            guest: Guest::default(),
            ending: None,
            forced: None,
        }
    }

    fn send(&self, id: &str, command: &str, arguments: Value) {
        if let Some(control) = &self.control {
            control.send(id, command, arguments);
        }
    }

    fn can_be_seen(&self) -> bool {
        self.display.is_some() && self.phase != Phase::Starting
    }
}

struct Entry {
    folder: PathBuf,
    key: String,
    machine: Result<Machine, String>,
    run: Option<Run>,
    small: Option<Image>,
    disk: Option<Result<Info, String>>,
    /// Something is being done with its disk.
    is_busy: bool,
}

impl Entry {
    fn name(&self) -> String {
        let name = self.machine.as_ref().map(|m| m.name.clone());
        clean(&name.unwrap_or_else(|_| machine::name_of(&self.folder)), 80)
    }

    fn runs(&self) -> bool {
        self.run.is_some()
    }

    fn status(&self) -> &'static str {
        match (&self.run, &self.machine) {
            (None, Err(_)) => tr!("Can’t be opened"),
            (None, Ok(_)) => tr!("Off"),
            (Some(run), _) if run.ending.is_some() || run.forced.is_some() => tr!("Shutting down…"),
            (Some(run), _) => match run.phase {
                Phase::Starting => tr!("Starting…"),
                // Translators: The state of a virtual machine
                Phase::Running => tr!("Running"),
                Phase::Paused => tr!("Paused"),
            },
        }
    }
}

/// What a new machine is made from
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Disc,
    Disk,
    Empty,
}

/// A machine that someone is about to make
struct Draft {
    kind: Kind,
    file: Option<PathBuf>,
    machine: Machine,
    /// Someone has typed a name.
    is_named: bool,
    /// In gigabytes
    disk: u32,
}

#[derive(Debug, Clone, PartialEq)]
enum Sheet {
    New,
    /// Something about the machine in this folder
    Ask(Ask, PathBuf),
    /// The window should close, but machines are running.
    Close,
}

#[derive(Debug, Clone, PartialEq)]
enum Ask {
    Snapshot,
    /// With the number and name of a snapshot
    Restore(String, String),
    Forget(String, String),
    Grow,
    Force,
    Reset,
    Trash,
}

struct App {
    out: SharedOut,
    wishes: Sender<Wish>,
    settings: Settings,
    installer: Installer,
    news: Option<Arc<dyn Fn(component::News) + Send + Sync>>,
    found: Option<Found>,
    began: Instant,
    /// Where the machines are, once it is known
    place: Option<PathBuf>,
    entries: Vec<Entry>,
    is_known: bool,
    /// So many changes aren't in their files yet. What was read before that is old.
    saving: usize,
    chosen: Option<PathBuf>,
    /// Instead of its screen
    shows_details: bool,
    is_open: bool,
    has_ended: bool,
    /// Those that run go on without us.
    is_keeping: bool,
    /// How long to wait for them otherwise
    leaves_at: Option<Instant>,
    is_gone: bool,
    width: f64,
    is_full: bool,
    /// The space for the screen, how many pixels one is there, and when that was new
    area: Option<(f64, f64, f64)>,
    resized: Option<Instant>,
    /// Whose keys go to the machine
    typing: Option<String>,
    /// The machine whose screen is shown
    shown: Option<PathBuf>,
    sheet: Option<Sheet>,
    draft: Option<Draft>,
    /// Someone wants to make one, maybe from a file, before it is known how.
    later: Option<Option<PathBuf>>,
    /// How far it is, in percent
    creating: Option<f64>,
    is_cancelled: Arc<AtomicBool>,
    problem: String,
    next_peek: Instant,
    peek: Option<Instant>,
    /// Someone else has copied text, with the clipboard that has it.
    text_here: Option<String>,
    /// Who opens pages of help
    opener: Option<String>,
    /// Text that we have copied
    copied: Copied,
    /// A machine has copied text, with our clipboard for it.
    text_there: Option<(String, PathBuf)>,
    /// Those that want it
    waiting: Vec<(u64, Instant)>,
    /// For which machine text was asked for
    pasting: HashMap<u64, PathBuf>,
    dropping: HashMap<u64, String>,
    next: u64,
    drawn: Drawn,
}

/// What is in each place of the window
#[derive(Default)]
struct Drawn {
    fixed: HashMap<&'static str, Vec<Prop>>,
    bar: Parts,
    side: Parts,
    items: Parts,
    stage: Parts,
    cover: Parts,
    sheet: Parts,
    menus: Parts,
}

fn has_files(props: &[Prop]) -> bool {
    let types = get(props, "types").unwrap_or_default();
    types.split(',').any(|t| mime::is_same(t.trim(), LIST))
}

fn local(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or_default()
}

/// What someone has given us
fn data_of(props: &[Prop], limit: u64) -> Option<String> {
    use base64::Engine as _;
    if let Some(text) = get(props, "text") {
        return Some(text.to_owned());
    }
    let data = match (get(props, "path"), get(props, "data")) {
        (Some(path), _) => byo::memory::read(path, limit).ok()?,
        (_, Some(data)) => base64::engine::general_purpose::STANDARD
            .decode(data)
            .ok()?,
        _ => return None,
    };
    Some(String::from_utf8_lossy(&data).into_owned())
}

/// Where machines are if nobody has chosen another folder
fn usual_place() -> PathBuf {
    folders::data().join("byo-os/machines")
}

impl App {
    fn new(out: SharedOut, wishes: Sender<Wish>) -> Self {
        out.batch(|em| {
            em.observe_many(&["clipboard", help::OPENER])?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        byo_kit::formats::observe(&out);
        let settings = Settings::new(
            byo_kit::here!(),
            settings::DOMAIN,
            APP,
            byo_kit::tr_later!("Virtual Machines"),
            &settings::CARDS,
        );
        settings.start(&out);
        let mut installer = Installer::new(&settings::QEMU, APP);
        installer.can_copy = true;
        let now = Instant::now();
        let app = Self {
            out,
            wishes,
            settings,
            installer,
            news: None,
            found: None,
            began: now,
            place: None,
            entries: Vec::new(),
            is_known: false,
            saving: 0,
            chosen: None,
            shows_details: false,
            is_open: false,
            has_ended: false,
            is_keeping: false,
            leaves_at: None,
            is_gone: false,
            width: 0.0,
            is_full: false,
            area: None,
            resized: None,
            typing: None,
            shown: None,
            sheet: None,
            draft: None,
            later: None,
            creating: None,
            is_cancelled: Arc::default(),
            problem: String::new(),
            next_peek: now + PEEK,
            peek: None,
            text_here: None,
            opener: None,
            copied: Copied::default(),
            text_there: None,
            waiting: Vec::new(),
            pasting: HashMap::new(),
            dropping: HashMap::new(),
            next: 0,
            drawn: Drawn::default(),
        };
        app.wish(Wish::Find);
        app
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn wish(&self, wish: Wish) {
        if self.wishes.send(wish).is_err() {
            tracing::error!("the thread for the machines has ended");
        }
    }

    fn ask(&mut self, kind: &str, target: &str, props: &[Prop]) -> u64 {
        self.next += 1;
        self.out
            .batch(|em| em.request(kind, self.next, target, props));
        self.next
    }

    /// Show a page of help. Returns whether that was wanted.
    fn open_help(&mut self, props: &[Prop]) -> bool {
        let Some((opener, wish)) = self.opener.clone().zip(help::wanted(props)) else {
            return false;
        };
        self.next += 1;
        self.out
            .batch(|em| em.request("open", self.next, &opener, &wish));
        true
    }

    fn complain(&mut self, problem: String) {
        self.problem = problem;
        self.draw();
    }

    // -- Time -----------------------------------------------------------------

    /// Do what it is time for. Returns how long there is nothing to do.
    fn tick(&mut self, now: Instant) -> Duration {
        let mut next = now + Duration::from_secs(3600);
        if self.place.is_none() {
            match now >= self.began + UNKNOWN {
                true => self.look(),
                false => next = next.min(self.began + UNKNOWN),
            }
        }
        if let Some(at) = self.resized.map(|since| since + CALM) {
            if now >= at {
                self.resized = None;
                self.ask_size();
            } else {
                next = next.min(at);
            }
        }
        if self.is_open && self.entries.iter().any(Entry::runs) {
            next = next.min(self.look_at_screens(now));
        }
        next = next.min(self.watch_endings(now));
        let is_late = |(_, since): &(u64, Instant)| now >= *since + PATIENCE;
        if self.waiting.iter().any(is_late) {
            self.answer_text(None);
        }
        if let Some((_, since)) = self.waiting.first() {
            next = next.min(*since + PATIENCE);
        }
        next = next.min(self.leave(now));
        next.saturating_duration_since(now)
    }

    /// Get new pictures for the list, for which hidden machines draw for a moment. Returns when to come back.
    fn look_at_screens(&mut self, now: Instant) -> Instant {
        match self.peek {
            None if now >= self.next_peek => {
                self.peek = Some(now + PEEK);
                self.pause_hidden();
                now + PEEK
            }
            None => self.next_peek,
            Some(at) if now < at => at,
            Some(_) => {
                self.peek = None;
                self.next_peek = now + OFTEN;
                for entry in &mut self.entries {
                    let run = entry.run.as_ref().filter(|r| r.can_be_seen());
                    let picture = run.and_then(|r| r.display.as_ref()?.small());
                    if let Some(picture) = picture {
                        let mut out = self.out.lock();
                        let old = entry.small.replace(out.upload(&picture));
                        old.into_iter().for_each(|old| out.forget(old));
                    }
                }
                self.draw();
                self.next_peek
            }
        }
    }

    /// Some don't do what they are told. Returns when to come back.
    fn watch_endings(&mut self, now: Instant) -> Instant {
        let mut next = now + Duration::from_secs(3600);
        let mut problem = None;
        let mut killed = Vec::new();
        for entry in &mut self.entries {
            let name = entry.name();
            let Some(run) = &mut entry.run else {
                continue;
            };
            if let Some(at) = run.forced.map(|since| since + FORCED) {
                if now < at {
                    next = next.min(at);
                    continue;
                }
                run.forced = Some(now);
                killed.push(entry.folder.clone());
                next = next.min(now + FORCED);
            } else if let Some(at) = run.ending.map(|since| since + ENDING) {
                if now < at {
                    next = next.min(at);
                    continue;
                }
                run.ending = None;
                // Translators: use the names of the menu and of the item in it
                problem = Some(tr!(
                    "“{name}” hasn’t shut down. If it isn’t responding, choose Machine > Force Stop.",
                    name
                ));
            }
        }
        for folder in killed {
            self.wish(Wish::Kill(folder));
        }
        if let Some(problem) = problem {
            self.complain(problem);
        }
        next
    }

    /// End if there is nothing left to do without the window. Returns when to come back.
    fn leave(&mut self, now: Instant) -> Instant {
        let later = now + Duration::from_secs(3600);
        let runs = self.entries.iter().any(Entry::runs);
        if self.is_gone {
            let at = self.leaves_at.unwrap_or(now);
            self.has_ended = !runs || self.is_keeping || now >= at;
            return at;
        }
        if self.is_open || self.creating.is_some() || self.installer.is_running() {
            return later;
        }
        if !runs || self.is_keeping {
            self.has_ended = true;
            return later;
        }
        let at = *self.leaves_at.get_or_insert(now + ENDING);
        if now >= at {
            // Someone has to decide.
            self.open();
            self.complain(tr!("Some machines haven’t shut down yet.").to_owned());
            return later;
        }
        at
    }

    // -- The window -----------------------------------------------------------

    fn open(&mut self) {
        self.is_keeping = false;
        self.leaves_at = None;
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.is_full = false;
        self.drawn = Drawn::default();
        self.page(draw::window);
        self.draw();
    }

    fn draw(&mut self) {
        if !self.is_open {
            return;
        }
        let mut page = Page::new(());
        self.show_screen(&mut page);
        draw::all(self, &mut page);
        page.send(&self.out);
        self.pause_hidden();
    }

    /// Someone wants to close the window.
    fn close(&mut self) {
        if !self.is_open {
            return;
        }
        if self.entries.iter().any(Entry::runs) {
            match self.settings.get("when-closed") {
                "keep" => self.is_keeping = true,
                "shut-down" => self.shut_down_all(),
                _ => return self.show_sheet(Sheet::Close),
            }
        }
        self.finish();
    }

    /// Remove it.
    fn finish(&mut self) {
        // What is copied now isn't of any use without someone who sees it.
        self.is_cancelled.store(true, Ordering::Relaxed);
        self.close_sheet();
        self.settings.close(&self.out);
        self.leave_machine("");
        self.is_open = false;
        let shown = self.shown.take();
        let shown = shown
            .and_then(|f| self.at(&f))
            .map(|at| self.entries[at].key.clone());
        self.page(|page| {
            page.remove("menu", "bar");
            page.remove("app-window", "w");
            if let Some(key) = shown {
                page.remove("buffer", &draw::pixels(&key));
            }
        });
        self.pause_hidden();
    }

    fn shut_down_all(&mut self) {
        let now = Instant::now();
        for run in self.entries.iter_mut().filter_map(|e| e.run.as_mut()) {
            run.send("resume", "cont", Value::Null);
            run.send("stop", "system_powerdown", Value::Null);
            run.ending = Some(now);
        }
        self.leaves_at = Some(now + ENDING);
    }

    /// The desktop has ended.
    fn gone(&mut self) {
        self.is_gone = true;
        self.is_open = false;
        self.is_cancelled.store(true, Ordering::Relaxed);
        if self.settings.get("when-closed") == "keep" {
            self.is_keeping = true;
        } else {
            self.shut_down_all();
        }
        self.leaves_at = Some(Instant::now() + HURRY);
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    // -- Machines -------------------------------------------------------------

    fn at(&self, folder: &Path) -> Option<usize> {
        self.entries.iter().position(|e| e.folder == folder)
    }

    fn entry(&self) -> Option<&Entry> {
        self.at(self.chosen.as_deref()?).map(|at| &self.entries[at])
    }

    fn entry_mut(&mut self) -> Option<&mut Entry> {
        let at = self.at(self.chosen.as_deref()?)?;
        self.entries.get_mut(at)
    }

    fn run(&self) -> Option<&Run> {
        self.entry()?.run.as_ref()
    }

    fn run_of(&mut self, folder: &Path) -> Option<&mut Run> {
        let at = self.at(folder)?;
        self.entries[at].run.as_mut()
    }

    fn program(&self, arch: Arch) -> Option<&Program> {
        self.found.as_ref()?.program(arch)
    }

    fn tool(&self) -> Option<PathBuf> {
        self.found.as_ref()?.tool.clone()
    }

    /// Machines have the names of their folders in it, as nothing else is only theirs.
    fn route(&self) -> String {
        let name = self.chosen.as_deref().and_then(Path::file_name);
        let name = name.map(|name| name.to_string_lossy());
        let parts = name.iter().flat_map(|name| ["machines", name]);
        routes::of(parts)
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn go_to(&mut self, route: &str) -> bool {
        let Some(parts) = routes::parts(route) else {
            return false;
        };
        let parts: Vec<_> = parts.iter().map(String::as_str).collect();
        let folder = match parts.as_slice() {
            [] if self.is_narrow() => None,
            [] => self.entries.first().map(|e| e.folder.clone()),
            ["machines", name] => {
                let is_it = |e: &&Entry| e.folder.file_name().is_some_and(|n| n == *name);
                let Some(entry) = self.entries.iter().find(is_it) else {
                    return false;
                };
                Some(entry.folder.clone())
            }
            _ => return false,
        };
        self.choose(folder);
        true
    }

    fn choose(&mut self, folder: Option<PathBuf>) {
        if self.chosen != folder {
            self.leave_machine("");
            self.chosen = folder;
            self.shows_details = false;
            self.resized = Some(Instant::now());
            self.look_at_disk();
        }
        self.draw();
    }

    fn look_at_disk(&mut self) {
        let (Some(folder), Some(tool)) = (self.chosen.clone(), self.tool()) else {
            return;
        };
        if self.entry().is_some_and(|e| e.machine.is_ok()) {
            self.wish(Wish::Disk(folder, None, tool));
        }
    }

    fn change_disk(&mut self, folder: PathBuf, change: Change) {
        if let (Some(tool), Some(at)) = (self.tool(), self.at(&folder)) {
            self.entries[at].is_busy = true;
            self.wish(Wish::Disk(folder, Some(change), tool));
        }
    }

    /// Change what is in the file of the chosen one.
    fn edit(&mut self, change: impl FnOnce(&mut Machine)) {
        let Some(entry) = self.entry_mut() else {
            return;
        };
        let folder = entry.folder.clone();
        let Ok(machine) = &mut entry.machine else {
            return;
        };
        let old = machine.clone();
        change(machine);
        if *machine != old {
            let machine = Box::new(machine.clone());
            self.saving += 1;
            self.wish(Wish::Save(folder, machine));
        }
        self.draw();
    }

    fn start(&mut self) {
        let Some(entry) = self.entry() else {
            return;
        };
        let Ok(machine) = entry.machine.clone() else {
            return;
        };
        let folder = entry.folder.clone();
        let Some(program) = self.program(machine.arch).cloned() else {
            let arch = machine.arch.name();
            return self.complain(tr!("Install QEMU for {arch} to run this machine.", arch));
        };
        self.problem.clear();
        self.shows_details = false;
        if let Some(entry) = self.entry_mut() {
            entry.run = Some(Run::new());
        }
        self.wish(Wish::Start(folder, Box::new(machine), Box::new(program)));
        self.draw();
    }

    /// Start it, or stop it for a moment.
    fn toggle(&mut self) {
        match self.run() {
            None => self.start(),
            Some(run) => match run.phase {
                Phase::Starting => {}
                Phase::Running => run.send("pause", "stop", Value::Null),
                Phase::Paused => run.send("resume", "cont", Value::Null),
            },
        }
    }

    fn stop(&mut self) {
        if let Some(run) = self.entry_mut().and_then(|e| e.run.as_mut()) {
            // While it is paused, it wouldn't hear about it.
            run.send("resume", "cont", Value::Null);
            run.send("stop", "system_powerdown", Value::Null);
            run.ending = Some(Instant::now());
        }
        self.draw();
    }

    fn insert(&mut self, disc: Option<PathBuf>) {
        if let Some(run) = self.run() {
            match &disc {
                Some(path) => run.send(
                    "insert",
                    "blockdev-change-medium",
                    json!({
                        "device": "cd", "filename": path.to_string_lossy(), "format": "raw",
                        "read-only-mode": "read-only", "force": true,
                    }),
                ),
                None => run.send("eject", "eject", json!({ "device": "cd", "force": true })),
            }
        }
        self.edit(|m| m.cd = disc);
    }

    fn send_keys(&mut self) {
        let Some(display) = self.run().and_then(|r| r.display.as_ref()) else {
            return;
        };
        let keys = [
            ("Control", "ControlLeft"),
            ("Alt", "AltLeft"),
            ("Delete", "Delete"),
        ];
        for (key, code) in keys {
            display.press(key, code);
        }
        for (_, code) in keys.iter().rev() {
            display.release(code);
        }
    }

    // -- What the engine says -------------------------------------------------

    fn look(&mut self) {
        let folder = self.settings.folder("folder");
        let place = folder.unwrap_or_else(usual_place);
        if self.place.as_ref() != Some(&place) {
            self.place = Some(place.clone());
            self.wish(Wish::Look(place));
        }
    }

    fn set_component(&mut self, component: &'static component::Component) {
        self.installer = Installer::new(component, APP);
        self.installer.can_copy = true;
        if let Some(news) = self.news.clone() {
            self.installer.tell(move |said| news(said));
        }
    }

    /// What is said while QEMU is being installed
    fn heard(&mut self, news: component::News) {
        if self.installer.hear(news, &self.out) == component::Heard::Installed {
            self.wish(Wish::Find);
        }
        self.draw();
    }

    fn merge(&mut self, all: engine::List) {
        let mut old = std::mem::take(&mut self.entries);
        for (folder, machine) in all {
            let entry = match old.iter().position(|e| e.folder == folder) {
                Some(at) => Entry {
                    machine,
                    ..old.swap_remove(at)
                },
                None => Entry {
                    key: engine::key(&folder),
                    folder,
                    machine,
                    run: None,
                    small: None,
                    disk: None,
                    is_busy: false,
                },
            };
            self.entries.push(entry);
        }
        // Those that run are there until they end, whatever happens to their folders.
        for entry in old {
            if entry.runs() {
                self.entries.push(entry);
            } else if let Some(image) = entry.small {
                self.out.lock().forget(image);
            }
        }
        if self.entry().is_none() {
            self.leave_machine("");
            self.chosen = None;
        }
        if self.chosen.is_none() && !self.is_known && !self.is_narrow() {
            self.chosen = self.entries.first().map(|e| e.folder.clone());
            self.look_at_disk();
        }
        self.is_known = true;
    }

    fn said(&mut self, said: Said) {
        match said {
            Said::Found(found) => {
                let has_none = found.archs().is_empty();
                if !self.installer.is_running() {
                    self.set_component(match has_none {
                        true => &settings::QEMU,
                        false => &settings::TOOLS,
                    });
                }
                self.found = Some(*found);
                self.look_at_disk();
                if let Some(file) = self.later.take() {
                    self.new_machine(file.as_deref());
                }
            }
            // They were read before something else was changed.
            Said::Machines(_) if self.saving > 0 => {}
            Said::Machines(all) => self.merge(all),
            Said::Saved(result) => {
                self.saving = self.saving.saturating_sub(1);
                if let Err(why) = result {
                    self.problem = why;
                }
            }
            Said::Progress(percent) => {
                self.creating = self.creating.map(|_| percent);
                self.tell_progress();
            }
            Said::Created(result) => self.created(result),
            Said::Started(folder, link) => self.started(folder, link),
            Said::Failed(folder, why) => {
                let Some(at) = self.at(&folder) else {
                    return;
                };
                let run = self.entries[at].run.as_ref();
                let is_new = run.is_some_and(|r| r.phase == Phase::Starting);
                self.stopped(at);
                let name = self.entries[at].name();
                self.problem = match is_new {
                    true => tr!("Couldn’t start “{name}”: {error}", name, error = why),
                    false => tr!("“{name}” stopped unexpectedly: {error}", name, error = why),
                };
            }
            Said::Heard(folder, heard) => return self.heard_of(&folder, heard),
            Said::Screen(folder, event) => return self.screen(&folder, event),
            Said::Disk(folder, info) => {
                if let Some(at) = self.at(&folder) {
                    self.entries[at].disk = Some(*info);
                    self.entries[at].is_busy = false;
                }
            }
            Said::Error(why) => self.problem = why,
        }
        self.draw();
    }

    fn started(&mut self, folder: PathBuf, link: Link) {
        // One that was found again may not be in the list yet.
        let at = self.at(&folder).unwrap_or_else(|| {
            self.entries.push(Entry {
                key: engine::key(&folder),
                machine: Machine::load(&folder),
                folder: folder.clone(),
                run: None,
                small: None,
                disk: None,
                is_busy: false,
            });
            self.entries.len() - 1
        });
        let run = self.entries[at].run.get_or_insert_with(Run::new);
        run.control = Some(link.control);
        run.display = link.display;
        run.phase = Phase::Running;
        run.send("status", "query-status", Value::Null);
        if !self.is_open && self.leaves_at.is_some() {
            run.send("stop", "system_powerdown", Value::Null);
            run.ending = Some(Instant::now());
        }
        // There is something to see soon.
        self.next_peek = self.next_peek.min(Instant::now() + PEEK * 3);
    }

    /// It doesn't run any more.
    fn stopped(&mut self, at: usize) {
        let folder = self.entries[at].folder.clone();
        if self.shown.as_ref() == Some(&folder) {
            self.typing = None;
        }
        let run = self.entries[at].run.take();
        if let Some((cursor, _)) = run.and_then(|r| r.guest.buffer) {
            self.page(|page| page.remove("buffer", &cursor));
        }
        if let Some(image) = self.entries[at].small.take() {
            self.out.lock().forget(image);
        }
        if self.text_there.as_ref().is_some_and(|(_, f)| *f == folder) {
            self.answer_text(None);
            if let Some((id, _)) = self.text_there.take() {
                self.page(|page| page.remove("clipboard", &id));
            }
        }
        if let Some(tool) = self.tool() {
            self.wish(Wish::Disk(folder, None, tool));
        }
    }

    /// What QEMU says about a machine
    fn heard_of(&mut self, folder: &Path, heard: qmp::Heard) {
        let Some(at) = self.at(folder) else {
            return;
        };
        let name = self.entries[at].name();
        let Some(run) = &mut self.entries[at].run else {
            return;
        };
        match heard {
            qmp::Heard::Closed => self.stopped(at),
            qmp::Heard::Event(event, _) => match &*event {
                "STOP" => run.phase = Phase::Paused,
                "RESUME" => run.phase = Phase::Running,
                _ => return,
            },
            qmp::Heard::Answer(id, Ok(answer)) => match &*id {
                "status" => {
                    let is_paused = answer["status"] == "paused";
                    run.phase = if is_paused {
                        Phase::Paused
                    } else {
                        Phase::Running
                    };
                }
                "snapshot" => {
                    if let Some(tool) = self.tool() {
                        self.wish(Wish::Disk(folder.to_owned(), None, tool));
                    }
                }
                _ => return,
            },
            qmp::Heard::Answer(id, Err(why)) => {
                let error = cut(&why, 300);
                // Translators: {name} is a virtual machine
                self.problem = match &*id {
                    "snapshot" => tr!(
                        "“{name}” couldn’t change the snapshots: {error}",
                        name,
                        error
                    ),
                    "insert" => tr!(
                        "“{name}” couldn’t insert the disc image: {error}",
                        name,
                        error
                    ),
                    "eject" => tr!(
                        "“{name}” couldn’t eject the disc image: {error}",
                        name,
                        error
                    ),
                    "pause" => tr!("“{name}” couldn’t pause: {error}", name, error),
                    "stop" => tr!("“{name}” couldn’t shut down: {error}", name, error),
                    _ => return tracing::warn!("{id}: {why}"),
                };
                self.entries[at].is_busy = false;
            }
        }
        self.draw();
    }

    // -- Making new ones ------------------------------------------------------

    fn can_create(&self) -> bool {
        self.tool().is_some()
            && self.creating.is_none()
            && self.found.as_ref().is_some_and(|f| !f.archs().is_empty())
    }

    fn new_machine(&mut self, file: Option<&Path>) {
        if self.found.is_none() {
            // It isn't known yet which QEMU there is.
            self.later = Some(file.map(Path::to_owned));
            return;
        }
        if self.creating.is_some() {
            return;
        }
        if !self.can_create() {
            return self.complain(tr!("Install QEMU to create a machine.").to_owned());
        }
        let arch = self.found.as_ref().and_then(|f| f.archs().first().copied());
        let machine = self.usual(System::Linux, arch.unwrap_or(Arch::X86));
        self.draft = Some(Draft {
            kind: Kind::Disc,
            file: None,
            machine,
            is_named: false,
            disk: Machine::usual_disk(System::Linux),
        });
        if let Some(file) = file {
            self.set_file(file);
        }
        self.show_sheet(Sheet::New);
    }

    /// What makes sense for a system on this computer
    fn usual(&self, system: System, arch: Arch) -> Machine {
        let mut machine = Machine::new(system, arch, system::cpus(), system::memory());
        let has_firmware = self.program(arch).is_some_and(|p| p.firmware.is_some());
        // An old BIOS comes with QEMU, and works for most.
        machine.is_uefi &= has_firmware || arch == Arch::Arm;
        machine
    }

    /// Set the defaults again, as something else will run in it.
    fn set_system(&mut self, system: System, arch: Arch) {
        let usual = self.usual(system, arch);
        if let Some(draft) = &mut self.draft {
            draft.disk = Machine::usual_disk(system);
            draft.machine = Machine {
                name: std::mem::take(&mut draft.machine.name),
                ..usual
            };
        }
    }

    /// Make a new one from this file, whose name says a lot about it.
    fn set_file(&mut self, file: &Path) {
        let archs = self.found.as_ref().map(Found::archs).unwrap_or_default();
        let Some(draft) = &mut self.draft else {
            return;
        };
        let extension = file.extension().unwrap_or_default().to_string_lossy();
        draft.kind = match &*extension.to_lowercase() {
            "iso" => Kind::Disc,
            _ => Kind::Disk,
        };
        draft.file = Some(file.to_owned());
        let (system, arch, name) = machine::guess(file);
        if !draft.is_named {
            draft.machine.name = name;
        }
        let arch = arch.filter(|a| archs.contains(a));
        let arch = arch.unwrap_or(draft.machine.arch);
        self.set_system(system, arch);
    }

    /// Whether there is enough to make it
    fn is_draft_complete(&self) -> bool {
        self.draft.as_ref().is_some_and(|d| {
            let has_file = d.kind == Kind::Empty || d.file.is_some();
            has_file && !d.machine.name.trim().is_empty()
        })
    }

    fn create(&mut self) {
        let (Some(tool), Some(place)) = (self.tool(), self.place.clone()) else {
            return;
        };
        if !self.is_draft_complete() || self.creating.is_some() {
            return;
        }
        let Some(draft) = &self.draft else {
            return;
        };
        let mut machine = draft.machine.clone();
        machine.name = cut(machine.name.trim(), 100);
        let file = draft.file.clone();
        let from = match (draft.kind, file) {
            (Kind::Disk, Some(file)) => Source::Image(file),
            (Kind::Disc, file) => {
                machine.cd = file;
                Source::Empty(draft.disk)
            }
            _ => Source::Empty(draft.disk),
        };
        self.is_cancelled = Arc::default();
        self.creating = Some(0.0);
        let new = New {
            machine,
            place,
            from,
            is_cancelled: self.is_cancelled.clone(),
        };
        self.wish(Wish::Create(Box::new(new), tool));
        self.tell_progress();
    }

    /// Copies of large disks take a while, so they are in the panel, too.
    fn tell_progress(&self) {
        let is_copy = self.draft.as_ref().is_some_and(|d| d.kind == Kind::Disk);
        let Some(percent) = self.creating.filter(|_| is_copy) else {
            return;
        };
        let task = [
            val("title", tr!("Creating Virtual Machine")),
            val("done", format!("{percent:.0}")),
            val("total", "100"),
            val("state", "running"),
            val("can", "cancel"),
            val("app-id", APP),
        ];
        self.page(|page| page.put("task", "create-task", &task));
    }

    fn created(&mut self, result: Result<PathBuf, String>) {
        self.creating = None;
        self.page(|page| page.remove("task", "create-task"));
        match result {
            Ok(folder) => {
                self.close_sheet();
                self.draft = None;
                // It is in the list a moment later.
                let machine = Machine::load(&folder);
                if self.at(&folder).is_none() {
                    self.entries.push(Entry {
                        key: engine::key(&folder),
                        folder: folder.clone(),
                        machine,
                        run: None,
                        small: None,
                        disk: None,
                        is_busy: false,
                    });
                }
                self.choose(Some(folder));
            }
            // Someone has cancelled it.
            Err(why) if why.is_empty() => self.close_sheet(),
            Err(why) => {
                self.close_sheet();
                self.problem = tr!("Couldn’t create the machine: {error}", error = why);
            }
        }
    }

    /// Files that were dropped here, or opened with this app
    fn open_file(&mut self, path: &Path) {
        const DISKS: [&str; 8] = ["qcow2", "img", "raw", "vdi", "vhd", "vhdx", "vmdk", "iso"];
        let extension = path.extension().unwrap_or_default().to_string_lossy();
        if DISKS.contains(&&*extension.to_lowercase()) {
            return self.new_machine(Some(path));
        }
        let name = machine::name_of(path);
        self.complain(tr!("“{name}” isn’t a disc or disk image.", name));
    }

    // -- Sheets ---------------------------------------------------------------

    fn show_sheet(&mut self, sheet: Sheet) {
        self.close_sheet();
        // It needs the keys now.
        self.leave_machine("");
        let is_new = sheet == Sheet::New;
        self.page(|page| match &sheet {
            Sheet::New => draw::sheet(page),
            Sheet::Close => {
                let runs = |e: &&Entry| e.runs();
                let names = self.entries.iter().filter(runs).map(Entry::name);
                draw::ask_close(&names.collect::<Vec<_>>(), page);
            }
            Sheet::Ask(ask, folder) => {
                if let Some(at) = self.at(folder) {
                    draw::ask(ask, &self.entries[at], page);
                }
            }
        });
        self.sheet = Some(sheet);
        self.draw();
        if is_new {
            self.page(|page| page.focus("sheet-body", ""));
        }
    }

    fn close_sheet(&mut self) {
        match self.sheet.take() {
            Some(Sheet::New) => {
                self.drawn.sheet.clear();
                self.page(|page| page.remove("app-window", "sheet"));
            }
            Some(_) => self.page(|page| page.remove("alert", "ask")),
            None => {}
        }
    }

    fn cancel_sheet(&mut self) {
        if self.creating.is_some() {
            // It is closed once the copy has ended.
            self.is_cancelled.store(true, Ordering::Relaxed);
        } else {
            self.close_sheet();
        }
        self.draw();
    }

    fn ask_about(&mut self, ask: Ask) {
        if let Some(folder) = self.chosen.clone() {
            self.show_sheet(Sheet::Ask(ask, folder));
        }
    }

    fn answered(&mut self, props: &[Prop]) {
        let answer = Answer::of(props);
        let sheet = self.sheet.clone();
        self.close_sheet();
        match (sheet, answer.button) {
            (_, "cancel") | (None, _) => {}
            (Some(Sheet::Close), button) => {
                if answer.is_checked {
                    let value = if button == "keep" {
                        "keep"
                    } else {
                        "shut-down"
                    };
                    self.settings.set("when-closed", value, &self.out);
                }
                match button {
                    "keep" => self.is_keeping = true,
                    _ => self.shut_down_all(),
                }
                return self.finish();
            }
            (Some(Sheet::Ask(ask, folder)), _) => self.do_it(ask, folder, answer.text.trim()),
            (Some(Sheet::New), _) => {}
        }
        self.draw();
    }

    /// What a new snapshot is called, which none of the others is
    fn snapshot_name(&self, text: &str) -> String {
        let name = match text {
            // Translators: The name of a saved state of a virtual machine; not a photo
            "" => tr!("Snapshot").to_owned(),
            text => cut(text, 60),
        };
        let info = self.entry().and_then(|e| e.disk.as_ref()?.as_ref().ok());
        let is_there =
            |name: &String| info.is_some_and(|i| i.snapshots.iter().any(|s| s.name == *name));
        let others = (2..).map(|n| format!("{name} {n}"));
        let mut all = std::iter::once(name.clone()).chain(others);
        all.find(|n| !is_there(n)).unwrap_or(name)
    }

    /// Someone has said yes.
    fn do_it(&mut self, ask: Ask, folder: PathBuf, text: &str) {
        let snapshot = self.snapshot_name(text);
        let Some(run) = self.run_of(&folder) else {
            return match ask {
                Ask::Snapshot => self.change_disk(folder, Change::Take(snapshot)),
                // `qemu-img` only knows them by name for that.
                Ask::Forget(_, name) => self.change_disk(folder, Change::Delete(name)),
                Ask::Restore(id, _) => self.change_disk(folder, Change::Restore(id)),
                Ask::Grow => self.grow(folder, text),
                Ask::Trash => self.wish(Wish::Trash(folder)),
                // It has ended in the meantime.
                Ask::Force | Ask::Reset => {}
            };
        };
        match ask {
            Ask::Snapshot => {
                let what = json!({ "device": "disk", "name": snapshot });
                run.send("snapshot", "blockdev-snapshot-internal-sync", what);
            }
            Ask::Forget(id, _) => {
                let what = json!({ "device": "disk", "id": id });
                run.send("snapshot", "blockdev-snapshot-delete-internal-sync", what);
            }
            Ask::Force => {
                run.send("force", "quit", Value::Null);
                run.forced = Some(Instant::now());
            }
            Ask::Reset => run.send("reset", "system_reset", Value::Null),
            // These need it to be off, and it has started in the meantime.
            Ask::Restore(..) | Ask::Grow | Ask::Trash => {}
        }
    }

    fn grow(&mut self, folder: PathBuf, text: &str) {
        let size = text.trim_end_matches(|c: char| !c.is_ascii_digit()).trim();
        let disk = self
            .at(&folder)
            .and_then(|at| self.entries[at].disk.as_ref());
        let old = disk.and_then(|d| Some(d.as_ref().ok()?.size)).unwrap_or(0);
        match size.parse::<u32>() {
            Ok(size) if u64::from(size) << 30 > old && size <= MOST_DISK => {
                self.change_disk(folder, Change::Grow(size));
            }
            _ => {
                self.problem = tr!("The new size must be larger than the current one.").to_owned();
            }
        }
    }

    // -- What people do -------------------------------------------------------

    /// Whether something from the menu or a button can be done now
    fn can(&self, name: &str) -> bool {
        let entry = self.entry();
        let is_fine = entry.is_some_and(|e| e.machine.is_ok());
        let run = self.run().filter(|r| r.control.is_some());
        let is_idle = is_fine && !entry.is_some_and(|e| e.is_busy);
        match name {
            "new" | "new-side" | "new-first" => self.can_create(),
            "toggle" => run.is_some() || (is_idle && self.run().is_none()),
            "stop" | "reset" | "force" => run.is_some(),
            "keys" => self.run().is_some_and(Run::can_be_seen),
            "full" => self.is_full || self.visible().is_some(),
            "details" => self.run().is_some_and(Run::can_be_seen),
            "cd" => is_fine,
            "eject" => {
                let machine = entry.and_then(|e| e.machine.as_ref().ok());
                machine.is_some_and(|m| m.cd.is_some())
            }
            "snapshot" => is_idle && self.tool().is_some(),
            "grow" => is_idle && self.tool().is_some() && self.run().is_none(),
            "show-files" => entry.is_some(),
            "trash" => entry.is_some_and(|e| !e.runs() && !e.is_busy),
            _ => true,
        }
    }

    /// Something from the menu or a button. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        if !self.can(name) {
            return false;
        }
        match name {
            "new" | "new-side" | "new-first" => self.new_machine(None),
            "toggle" => self.toggle(),
            "stop" => self.stop(),
            "reset" => self.ask_about(Ask::Reset),
            "force" => self.ask_about(Ask::Force),
            "snapshot" => self.ask_about(Ask::Snapshot),
            "grow" => self.ask_about(Ask::Grow),
            "trash" => self.ask_about(Ask::Trash),
            "keys" => self.send_keys(),
            "cd" => self.ask_for_file("open-cd", tr!("Choose Disc Image"), &draw::discs(), "w"),
            "eject" => self.insert(None),
            "full" => self.toggle_full(),
            "details" => {
                self.leave_machine(seat);
                self.shows_details = !self.shows_details;
            }
            "folder" => self.ask_for_folder(),
            "no-folder" => self.edit(|m| m.folder = None),
            "copy-mount" => self.copy(draw::MOUNT.to_owned(), seat),
            "show-files" => {
                if let Some(folder) = self.chosen.clone() {
                    let paths = [val("paths", folder.to_string_lossy())];
                    self.ask("launch", "apps:byo-explorer", &paths);
                }
            }
            "settings" => self.settings.show(seat, &self.out),
            "toolbar" => {
                let props = (!seat.is_empty()).then(|| val("seat", seat));
                self.page(|page| page.message("customize", "bar-top", props.as_slice()));
            }
            "again" => {
                self.installer.look_again();
                self.wish(Wish::Find);
            }
            "get-component" | "stop-component" | "component-info" | "show-components" => {
                self.installer.act(name, &self.out);
            }
            "copy-command" => self.copy(self.installer.command().unwrap_or_default(), seat),
            "hide-problem" => self.problem.clear(),
            "back" => self.choose(None),
            "close" => self.close(),
            _ => return self.act_on_snapshot(name),
        }
        self.draw();
        true
    }

    /// `restore-2` and `forget-2`, with the place in the list
    fn act_on_snapshot(&mut self, name: &str) -> bool {
        let Some((what, at)) = name.split_once('-') else {
            return false;
        };
        let info = self.entry().and_then(|e| e.disk.as_ref()?.as_ref().ok());
        let at = at.parse::<usize>().ok();
        let Some(one) = at.and_then(|at| info?.snapshots.get(at)) else {
            return false;
        };
        let (id, name) = (one.id.clone(), one.name.clone());
        self.ask_about(match what {
            "restore" => Ask::Restore(id, name),
            "forget" => Ask::Forget(id, name),
            _ => return false,
        });
        true
    }

    fn toggle_full(&self) {
        let is_full = self.is_full;
        self.page(|page| page.toggle_full("w", is_full));
    }

    fn ask_for_file(&mut self, id: &str, title: &str, filters: &str, parent: &str) {
        let props = [
            val("mode", "open"),
            val("title", title),
            val("filters", filters),
            val("parent", parent),
        ];
        self.page(|page| page.put("file-dialog", id, &props));
    }

    fn ask_for_folder(&mut self) {
        let props = [
            val("mode", "folder"),
            val("title", tr!("Choose Shared Folder")),
            val("parent", "w"),
        ];
        self.page(|page| page.put("file-dialog", "open-folder", &props));
    }

    fn file_chosen(&mut self, id: &str, path: &str) {
        let path = PathBuf::from(path);
        match id {
            "open-cd" => self.insert(Some(path)),
            "open-folder" => self.edit(|m| m.folder = Some(path)),
            _ => {
                self.set_file(&path);
                self.draw();
            }
        }
    }

    fn copy(&mut self, text: String, seat: &str) {
        if text.is_empty() {
            return;
        }
        let mut page = Page::new(());
        self.copied.put(&mut page, text, seat);
        page.send(&self.out);
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) {
            let is_in_field = get(props, "target").is_some_and(|t| t.starts_with("set-"));
            // It deletes text there.
            return !(is_in_field && name == "trash") && self.act(name, seat);
        }
        match get(props, "key").unwrap_or_default() {
            "Escape" if self.is_full => self.toggle_full(),
            "Escape" if self.is_narrow() && self.chosen.is_some() => self.choose(None),
            _ => return false,
        }
        true
    }

    // -- Commands -------------------------------------------------------------

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return true,
            Heard::Changed { key, .. } => {
                if key == "folder" {
                    self.look();
                }
                return true;
            }
        }
        if self.installer.event(kind, id, &self.out) {
            self.draw();
            return true;
        }
        match (id, kind) {
            (_, "ping") => {}
            ("screen", _) => return self.screen_event(kind, props, seat),
            ("main", "activate") => self.open(),
            ("main", "open") => {
                self.open();
                if let Some(path) = get(props, "paths").and_then(|p| p.lines().next()) {
                    self.open_file(Path::new(path));
                }
            }
            ("main", "action") => {
                self.open();
                match get(props, "name") {
                    Some("new") => self.new_machine(None),
                    _ => return self.act("settings", seat),
                }
            }
            ("main", "quit") => {
                // If there is a question, it has to be seen.
                if self.is_open {
                    self.page(|page| page.message("activate", "w", &[]));
                }
                self.close();
            }
            ("w", "close") => self.close(),
            ("w" | "sheet", "configure") => {
                self.page(|page| page.resize(id, props));
                let is_full = get(props, "mode") == Some("fullscreen");
                if id == "w" && self.is_full != is_full {
                    self.is_full = is_full;
                    self.draw();
                    if self.visible().is_some() {
                        self.page(|page| page.focus("screen", seat));
                    }
                }
            }
            ("w", "activate") => {
                let place = if self.visible().is_some() {
                    "screen"
                } else {
                    "list"
                };
                self.page(|page| page.focus(place, seat));
            }
            ("sheet", "close") => self.cancel_sheet(),
            ("sheet-body", "keydown") => match get(props, "key") {
                Some("Escape") => self.cancel_sheet(),
                _ => return false,
            },
            ("body", "keydown") => return self.key(props, seat),
            ("split", "navigate") => {
                return self.go_to(get(props, "route").unwrap_or_default());
            }
            ("split", "back") => return self.act("back", seat),
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("area", "resize") => {
                let size = (number(props, "width"), number(props, "height"));
                if let (Some(width), Some(height)) = size {
                    let ratio = number(props, "scale").filter(|s| *s > 0.0).unwrap_or(1.0);
                    self.area = Some((width, height, ratio));
                    self.resized = Some(Instant::now());
                    self.draw();
                }
            }
            ("body", "dragover") => return has_files(props) && self.can_create(),
            ("body", "drop") => {
                let drag = get(props, "drag").unwrap_or_default().to_owned();
                let seq = self.ask("paste", &drag, &[val("type", LIST)]);
                self.dropping.insert(seq, drag);
            }
            ("list", "select") => {
                let at = get(props, "selected").and_then(|s| s.trim().parse::<usize>().ok());
                let folder = at.and_then(|at| Some(self.entries.get(at)?.folder.clone()));
                self.choose(folder);
            }
            ("list", "open") => {
                if self.run().is_none() {
                    return self.act("toggle", seat);
                }
            }
            ("list-box", "pointerdown") => {
                if self.entry().is_none() || !context::is_wanted(props, "item-") {
                    return false;
                }
                self.page(|page| draw::context(self, props, page));
            }
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("open-cd" | "open-folder" | "open-new", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", id));
                if let Some(path) = get(props, "paths").and_then(|p| p.lines().next()) {
                    self.file_chosen(id, path);
                }
            }
            ("ask", "press") => self.answered(props),
            ("create-task", "cancel") => self.is_cancelled.store(true, Ordering::Relaxed),
            _ => return self.part_event(kind, id, props),
        }
        true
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
            ("do" | "menu" | "pop", "press" | "activate") => return self.act(name, seat),
            ("sheet", "press") => match name {
                "cancel" => self.cancel_sheet(),
                "create" => {
                    self.create();
                    self.draw();
                }
                "file" => {
                    let filters = match self.draft.as_ref().map(|d| d.kind) {
                        Some(Kind::Disk) => draw::disks(),
                        _ => draw::discs(),
                    };
                    self.ask_for_file("open-new", tr!("Choose Disc Image"), &filters, "sheet");
                }
                _ => return self.open_help(props),
            },
            ("new", "change" | "input") => self.set_draft(name, value),
            ("set", "change") if name == "ports" => {
                let ports = get(props, "values").unwrap_or_default();
                self.set_ports(ports, has(props, "wrong"));
            }
            ("set", "change") => self.set(name, value, is_on),
            (_, "press") => return self.open_help(props),
            _ => return false,
        }
        true
    }

    /// Something in the sheet for a new one
    fn set_draft(&mut self, name: &str, value: &str) {
        let Some(draft) = &mut self.draft else {
            return;
        };
        let (system, arch) = (draft.machine.system, draft.machine.arch);
        let number = value.parse::<f64>().unwrap_or(0.0).clamp(0.0, 1e6);
        match name {
            "kind" => {
                let kind = match value {
                    "disc" => Kind::Disc,
                    "disk" => Kind::Disk,
                    _ => Kind::Empty,
                };
                if draft.kind != kind {
                    draft.kind = kind;
                    draft.file = None;
                }
            }
            "name" => {
                value.clone_into(&mut draft.machine.name);
                draft.is_named = !value.is_empty();
            }
            "system" => self.set_system(System::from_name(value).unwrap_or(system), arch),
            "arch" => self.set_system(system, Arch::from_name(value).unwrap_or(arch)),
            "cpus" => draft.machine.cpus = (number as u32).max(1),
            "memory" => draft.machine.memory = ((number * 1024.0) as u32).max(256),
            "disk" => draft.disk = (number as u32).clamp(1, MOST_DISK),
            _ => return,
        }
        self.draw();
    }

    /// Something about the chosen one
    fn set(&mut self, name: &str, value: &str, is_on: bool) {
        let number = value.parse::<f64>().unwrap_or(0.0).clamp(0.0, 1e6);
        match name {
            "name" if value.trim().is_empty() => self.draw(),
            "name" => self.edit(|m| m.name = cut(value.trim(), 100)),
            "system" => self.edit(|m| m.system = System::from_name(value).unwrap_or(m.system)),
            "cpus" => self.edit(|m| m.cpus = (number as u32).max(1)),
            "memory" => self.edit(|m| m.memory = ((number * 1024.0) as u32).max(256)),
            "firmware" => self.edit(|m| m.is_uefi = value == "uefi"),
            "cd-first" => self.edit(|m| m.cd_first = is_on),
            "network" => self.edit(|m| m.has_network = is_on),
            "write" => self.edit(|m| m.can_write = is_on),
            "sound" => self.edit(|m| m.has_sound = is_on),
            "clipboard" => self.edit(|m| m.has_clipboard = is_on),
            "sharp" => {
                self.edit(|m| m.is_sharp = is_on);
                self.ask_size();
            }
            _ => {}
        }
    }

    /// A line for each. Those that are wrong are red in the field, and nothing is saved until they are right.
    fn set_ports(&mut self, lines: &str, is_wrong: bool) {
        let ports: Option<Vec<_>> = lines.lines().map(Port::parse).collect();
        match ports {
            Some(ports) if !is_wrong && is_each_once(&ports) => {
                self.problem.clear();
                self.edit(|m| m.ports = ports);
            }
            Some(_) if !is_wrong => {
                self.complain(tr!("Each port of this computer can only be used once.").to_owned());
            }
            _ => {}
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Request {
                kind, seq, targets, ..
            } => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                self.requested(kind.as_str(), seq, local(&target));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let is_handled = self.event(kind.as_str(), &id, &props);
                let mut answer = vec![val("handled", is_handled.to_string())];
                if is_handled && kind.as_str() == "dragover" {
                    answer.push(val("action", "copy"));
                }
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            Command::Response { seq, props, .. } => self.responded(seq, &props),
            Command::Message {
                kind,
                target,
                props,
                ..
            } if kind.as_str() == "release" => {
                let frame = number(&props, "frame").unwrap_or(0.0) as u64;
                self.released(local(&target), frame);
            }
            Command::Upsert { ref kind, .. } | Command::Destroy { ref kind, .. }
                if kind == help::OPENER =>
            {
                help::hear(&mut self.opener, &command);
                self.draw();
            }
            Command::Upsert { kind, id, props } if kind == "clipboard" => {
                self.someone_copied(&id, &props);
            }
            Command::Destroy { kind, id }
                if kind == "clipboard" && self.text_here.as_deref() == Some(&*id) =>
            {
                self.text_here = None;
                self.offer_text();
            }
            _ => {}
        }
    }

    fn requested(&mut self, kind: &str, seq: u64, target: &str) {
        let answer = match self.copied.answer(kind, target, &[]) {
            Some(answer) => answer,
            None if kind == "paste" && self.ask_guest(seq, target) => return,
            None => vec![val("error", "unhandled")],
        };
        self.out.batch(|em| em.response(kind, seq, &answer));
    }

    fn responded(&mut self, seq: u64, props: &[Prop]) {
        if let Some(folder) = self.pasting.remove(&seq) {
            let text = data_of(props, MOST_TEXT);
            let run = self.run_of(&folder);
            if let (Some(text), Some(display)) = (text, run.and_then(|r| r.display.as_ref())) {
                display.give_text(&text);
            }
            return;
        }
        let Some(drag) = self.dropping.remove(&seq) else {
            if let Some(error) = get(props, "error") {
                self.complain(tr!("Couldn’t show the folder: {error}", error));
            }
            return;
        };
        let paths = uri::to_paths(&data_of(props, 1 << 20).unwrap_or_default());
        let action = (!paths.is_empty()).then(|| val("action", "copy"));
        self.page(|page| page.message("dropped", &drag, action.as_slice()));
        if let Some(path) = paths.first() {
            self.open_file(path);
        }
    }
}

/// Two can't have the same port of this computer.
fn is_each_once(ports: &[Port]) -> bool {
    let mut known = HashSet::new();
    ports.iter().all(|p| known.insert((p.here, p.is_udp)))
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let (wishes, wished) = mpsc::channel();
    let says = sender.clone();
    std::thread::spawn(move || {
        engine::run(&wished, move |said| drop(says.send(Input::Said(said))));
    });
    let mut app = App::new(SharedOut::new(io::stdout()), wishes);
    let news = sender.clone();
    app.news = Some(Arc::new(move |said| {
        drop(news.send(Input::Component(said)));
    }));
    app.set_component(&settings::QEMU);
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::Gone);
    });
    app.open();
    for argument in std::env::args().skip(1) {
        match argument.as_str() {
            "--settings" => drop(app.act("settings", "")),
            "--new" => app.new_machine(None),
            address => match uri::to_paths(address).first() {
                Some(path) => app.open_file(path),
                None => app.open_file(Path::new(address)),
            },
        }
    }
    while !app.has_ended {
        let wait = app.tick(Instant::now());
        if app.has_ended {
            break;
        }
        match inputs.recv_timeout(wait) {
            Ok(Input::Commands(commands)) => {
                if byo_kit::formats::is_new(&commands) {
                    app.draw();
                }
                commands.into_iter().for_each(|c| app.command(c));
            }
            Ok(Input::Said(said)) => app.said(said),
            Ok(Input::Component(news)) => app.heard(news),
            Ok(Input::Gone) => app.gone(),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[cfg(test)]
mod tests;

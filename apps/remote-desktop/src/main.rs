//! Shows the screens of other computers, and controls them. See `REMOTE-DESKTOP.md`.

mod ask;
mod computers;
mod draw;
mod fit;
mod ours;
mod pointers;
mod settings;
mod ssh;
mod thumb;
mod viewer;
mod vnc;

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::{Command, Prop};
use byo_kit::alert::Answer;
use byo_kit::context;
use byo_kit::out::{Image, SharedOut, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, Settings};

use crate::computers::{Computer, Computers, Kind};
use crate::thumb::Thumb;
use crate::viewer::{Env, News, Viewer};

pub const APP: &str = "org.byo.RemoteDesktop";

/// More windows at once can only be a mistake.
const MOST_WINDOWS: usize = 20;

pub enum Input {
    Commands(Vec<Command>),
    /// For the window with this number, from its connection with that one
    News(u32, u32, News),
    /// The orchestrator has gone.
    Gone,
}

/// A computer that someone is adding or changing
pub struct Draft {
    /// What can't be wrong
    pub computer: Computer,
    /// What someone types
    pub name: String,
    pub address: String,
    pub port: String,
    pub problem: String,
}

pub struct App {
    env: Env,
    settings: Settings,
    folder: PathBuf,
    computers: Computers,
    images: HashMap<String, Image>,
    windows: BTreeMap<u32, Viewer>,
    /// The number of the last window
    last: u32,
    is_open: bool,
    chosen: Option<String>,
    /// Which cards can be seen
    range: (usize, usize),
    draft: Option<Draft>,
    problem: String,
    drawn: Drawn,
    is_over: bool,
}

/// What is in each place of the first window
#[derive(Default)]
struct Drawn {
    bar: Parts,
    problems: Parts,
    grid: Vec<Prop>,
    items: Parts,
    empty: Parts,
    menus: Parts,
    sheet: Parts,
}

impl App {
    fn new(env: Env, folder: PathBuf) -> Self {
        env.out.batch(|em| {
            em.observe("clipboard")?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let settings = Settings::new(settings::DOMAIN, APP, "Remote Desktop", &settings::CARDS);
        settings.start(&env.out);
        let computers = Computers::load(folder.join("computers.toml"));
        let problem = match computers.is_broken() {
            true => format!(
                "The list of computers can’t be read because of a mistake in “{}”.",
                folder.join("computers.toml").display()
            ),
            false => String::new(),
        };
        let mut app = Self {
            env,
            settings,
            folder,
            computers,
            images: HashMap::new(),
            windows: BTreeMap::new(),
            last: 0,
            is_open: false,
            chosen: None,
            range: (0, 0),
            draft: None,
            problem,
            drawn: Drawn::default(),
            is_over: false,
        };
        let ids: Vec<_> = app.computers.all.iter().map(|c| c.id.clone()).collect();
        for id in ids {
            if let Some(thumb) = Thumb::load(&thumb::path(&app.folder, &id)) {
                app.set_image(&id, &thumb);
            }
        }
        app
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.env.out);
    }

    fn computer(&self) -> Option<&Computer> {
        self.computers.get(self.chosen.as_deref()?)
    }

    /// Whether there is a window with its screen
    fn is_open_now(&self, id: &str) -> bool {
        let mut windows = self.windows.values();
        windows.any(|w| w.computer.id == id && w.is_shown())
    }

    // -- The list -------------------------------------------------------------

    fn open(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.drawn = Drawn::default();
        self.page(draw::window);
        self.draw();
    }

    fn draw(&mut self) {
        if !self.is_open {
            return;
        }
        let mut page = Page::new(());
        draw::all(self, &mut page);
        if let Some(draft) = &self.draft {
            let parts = draw::draft(draft);
            self.drawn.sheet.update("sheet-body", parts, &mut page);
        }
        page.send(&self.env.out);
    }

    fn close(&mut self) {
        if !std::mem::take(&mut self.is_open) {
            return;
        }
        self.end_draft();
        self.settings.close(&self.env.out);
        self.page(|page| {
            page.remove("menu", "menu-bar");
            page.remove("app-window", "w");
        });
        self.end_if_idle();
    }

    fn end_if_idle(&mut self) {
        self.is_over |= !self.is_open && self.windows.is_empty();
    }

    fn save(&mut self) {
        if let Err(e) = self.computers.save() {
            tracing::error!("can't save the list: {e}");
            self.problem = "The list of computers couldn’t be saved.".to_owned();
        }
        self.draw();
    }

    fn set_image(&mut self, id: &str, thumb: &Thumb) {
        let mut out = self.env.out.lock();
        let image = out.upload(&thumb.picture());
        if let Some(old) = self.images.insert(id.to_owned(), image) {
            out.forget(old);
        }
    }

    /// Someone doesn't want to have a picture of it any more.
    fn forget_image(&mut self, id: &str) {
        if let Some(old) = self.images.remove(id) {
            self.env.out.lock().forget(old);
        }
        let path = thumb::path(&self.folder, id);
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                tracing::warn!("can't remove {}: {e}", path.display());
            }
            _ => {}
        }
    }

    // -- Adding and changing --------------------------------------------------

    fn show_draft(&mut self, computer: Computer) {
        self.end_draft();
        let draft = Draft {
            name: computer.name.clone(),
            address: computer.address.clone(),
            port: computer.port.map_or(String::new(), |p| p.to_string()),
            problem: String::new(),
            computer,
        };
        self.page(|page| draw::sheet(&draft, page));
        self.draft = Some(draft);
        self.draw();
        self.page(|page| page.focus("in-address", ""));
    }

    fn end_draft(&mut self) {
        if self.draft.take().is_some() {
            self.drawn.sheet.clear();
            self.page(|page| page.remove("app-window", "sheet"));
        }
    }

    fn save_draft(&mut self) {
        let Some(draft) = &mut self.draft else {
            return;
        };
        let checked = check(draft);
        match checked {
            Ok(computer) => {
                self.end_draft();
                let id = self.computers.put(computer);
                self.chosen = Some(id);
                self.save();
            }
            Err(problem) => {
                draft.problem = problem.to_owned();
                self.draw();
            }
        }
    }

    fn remove(&mut self) {
        let Some(id) = self.chosen.take() else {
            return;
        };
        self.computers.all.retain(|c| c.id != id);
        // Its card has to go before the picture in it.
        self.save();
        self.forget_image(&id);
    }

    // -- Screens --------------------------------------------------------------

    fn connect(&mut self, computer: Computer) {
        let known = self
            .windows
            .iter()
            .find(|(_, w)| w.computer.id == computer.id);
        if let Some((n, _)) = known {
            let window = format!("w{n}");
            return self.page(|page| page.message("activate", &window, &[]));
        }
        if self.windows.len() >= MOST_WINDOWS {
            self.problem =
                "Too many screens are open. Close one to connect to another computer.".to_owned();
            return self.draw();
        }
        self.last += 1;
        let mut viewer = Viewer::new(self.last, computer, &self.env);
        self.page(|page| draw::screen(&viewer, page));
        viewer.draw(&self.env);
        // It connects once it knows how large it is.
        self.windows.insert(self.last, viewer);
    }

    fn close_screen(&mut self, n: u32) {
        let Some(mut viewer) = self.windows.remove(&n) else {
            return;
        };
        let last = viewer.finish(&self.env);
        self.page(|page| {
            page.remove("menu", &format!("menus{n}"));
            page.remove("app-window", &format!("w{n}"));
        });
        let id = viewer.computer.id.as_str();
        // It may have been removed from the list in the meantime.
        let is_wanted = self.settings.is("screens") && self.computers.get(id).is_some();
        if let Some(thumb) = last.filter(|_| is_wanted) {
            if let Err(e) = thumb.save(&thumb::path(&self.folder, id)) {
                tracing::warn!("can't save what the screen looked like: {e}");
            }
            self.set_image(id, &thumb);
        }
        self.draw();
        self.end_if_idle();
    }

    fn quit(&mut self) {
        let all: Vec<u32> = self.windows.keys().copied().collect();
        all.into_iter().for_each(|n| self.close_screen(n));
        self.close();
        self.is_over = true;
    }

    fn news(&mut self, n: u32, epoch: u32, news: News) {
        let Some(viewer) = self.windows.get_mut(&n) else {
            return;
        };
        let was_shown = viewer.is_shown();
        viewer.news(epoch, news, &self.env);
        if viewer.is_shown() != was_shown {
            self.draw();
        }
    }

    // -- What people do -------------------------------------------------------

    /// Something from the menu or a button of the first window. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        let one = self.computer().cloned();
        match (name, one) {
            ("add", _) => self.show_draft(Computer::default()),
            ("settings", _) => self.settings.show(seat, &self.env.out),
            ("close", _) => self.close(),
            ("hide-problem", _) => {
                self.problem.clear();
                self.draw();
            }
            ("open", Some(one)) => self.connect(one),
            ("edit", Some(one)) => self.show_draft(one),
            ("duplicate", Some(one)) => {
                let copy = Computer {
                    id: String::new(),
                    ..one
                };
                self.show_draft(copy);
            }
            ("remove", Some(one)) => self.page(|page| draw::remove(one.title(), page)),
            _ => return false,
        }
        true
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let mut items = draw::MENUS.iter().flat_map(|(_, items)| items.iter());
        let found =
            items.find(|(_, _, keys)| !keys.is_empty() && byo_kit::keys::is_shortcut(keys, props));
        if let Some((name, ..)) = found {
            return self.act(name, seat);
        }
        match get(props, "key") {
            Some("Delete" | "Backspace") => self.act("remove", seat),
            Some("Enter") => self.act("open", seat),
            _ => false,
        }
    }

    fn changed(&mut self, key: &str) {
        match key {
            "clipboard" => self.env.has_clipboard = self.settings.is("clipboard"),
            "screens" if !self.settings.is("screens") => {
                let all: Vec<_> = self.computers.all.iter().map(|c| c.id.clone()).collect();
                all.iter().for_each(|id| self.forget_image(id));
                self.draw();
            }
            _ => {}
        }
    }

    /// Something in the sheet. Returns whether it was handled.
    fn sheet_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let value = get(props, "value").unwrap_or_default();
        let is_on = match get(props, "checked") {
            Some(checked) => checked == "true",
            None => has(props, "checked"),
        };
        match (id, kind) {
            ("sheet", "configure") => return self.configure(id, props),
            ("sheet", "close") | ("sheet-cancel", "press") => {
                self.end_draft();
                return true;
            }
            ("sheet-save", "press") => {
                self.save_draft();
                return true;
            }
            ("sheet-body", "keydown") => {
                match get(props, "key") {
                    Some("Escape") => self.end_draft(),
                    Some("Enter") => self.save_draft(),
                    _ => return false,
                }
                return true;
            }
            _ => {}
        }
        let Some(draft) = &mut self.draft else {
            return false;
        };
        match (id, kind) {
            ("in-name", "input") => value.clone_into(&mut draft.name),
            ("in-address", "input") => value.clone_into(&mut draft.address),
            ("in-port", "input") => value.clone_into(&mut draft.port),
            ("in-kind", "change") => {
                draft.computer.kind = Kind::from_name(value);
                // It is another one now.
                draft.port.clear();
                self.draw();
            }
            ("in-ssh", "change") => draft.computer.ssh = is_on,
            ("in-view-only", "change") => draft.computer.view_only = is_on,
            _ => return false,
        }
        true
    }

    fn configure(&self, id: &str, props: &[Prop]) -> bool {
        if let (Some(width), Some(height)) = (get(props, "width"), get(props, "height")) {
            let size = [val("width", width), val("height", height)];
            self.page(|page| page.patch("app-window", id, &size));
        }
        true
    }

    // -- Commands -------------------------------------------------------------

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        match self.settings.event(kind, id, props, &self.env.out) {
            Heard::Nothing => {}
            Heard::Window => return true,
            Heard::Changed { key, .. } => {
                self.changed(key);
                return true;
            }
        }
        match (id, kind) {
            (_, "ping") => {}
            ("main", "activate") => self.open(),
            ("main", "action") => {
                self.open();
                return self.act("settings", seat);
            }
            ("main", "quit") => self.quit(),
            ("w", "close") => self.close(),
            ("w", "configure") => return self.configure(id, props),
            ("w", "activate") => self.page(|page| page.focus("grid", seat)),
            ("body", "keydown") => return self.key(props, seat),
            ("grid", "range") => {
                let at = |name| number(props, name).unwrap_or(0.0) as usize;
                self.range = (at("first"), at("last") + 1);
                self.draw();
            }
            ("grid", "select") => {
                let at = get(props, "selected").and_then(|s| s.trim().parse::<usize>().ok());
                self.chosen = at.and_then(|i| Some(self.computers.all.get(i)?.id.clone()));
                self.draw();
            }
            ("grid", "open") => return self.act("open", seat),
            ("around", "pointerdown") => {
                if self.computer().is_none() || !context::is_wanted(props, "item-") {
                    return false;
                }
                let items = [
                    ("open", "Connect", true),
                    ("-", "", true),
                    ("edit", "Edit…", true),
                    ("duplicate", "Duplicate", true),
                    ("-", "", true),
                    ("remove", "Remove…", true),
                ];
                self.page(|page| context::open("popup", props, &items, page));
            }
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("empty-add", "press") => return self.act("add", seat),
            ("remove", "press") => {
                self.page(|page| page.remove("alert", "remove"));
                if Answer::of(props).button == "remove" {
                    self.remove();
                }
            }
            _ => return self.other_event(kind, id, props),
        }
        true
    }

    fn other_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        if id.starts_with("sheet") || id.starts_with("in-") {
            return self.sheet_event(kind, id, props);
        }
        let Some((start, n, name)) = split(id) else {
            let name = ["do-", "menu-", "pop-"]
                .iter()
                .find_map(|s| id.strip_prefix(s));
            return match name {
                Some(name) if matches!(kind, "press" | "activate") => self.act(name, seat),
                _ => false,
            };
        };
        let does_something = matches!(kind, "press" | "activate");
        if matches!((start, kind), ("w", "close")) || (does_something && name == "close") {
            self.close_screen(n);
            return true;
        }
        let Some(viewer) = self.windows.get_mut(&n) else {
            return false;
        };
        let was_shown = viewer.is_shown();
        let is_handled = match name {
            "" => viewer.event(kind, start, props, &self.env),
            name if does_something => viewer.act(name, seat, &self.env),
            _ => false,
        };
        if viewer.is_shown() != was_shown {
            self.draw();
        }
        is_handled
    }

    fn command(&mut self, command: &Command) {
        let mut is_ours = false;
        for viewer in self.windows.values_mut() {
            is_ours |= viewer.command(command, &self.env);
        }
        match command {
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let is_handled = self.event(kind.as_str(), id, props);
                let answer = [val("handled", is_handled.to_string())];
                self.env
                    .out
                    .batch(|em| em.ack(kind.as_str(), *seq, &answer));
            }
            Command::Request { kind, seq, .. } if !is_ours => {
                let answer = [val("error", "unhandled")];
                self.env
                    .out
                    .batch(|em| em.response(kind.as_str(), *seq, &answer));
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if kind.as_str() == "release" => {
                let id = target.rsplit(':').next().unwrap_or_default();
                if let Some(("pixels", n, number)) = split(id)
                    && let (Some(viewer), Ok(number)) = (self.windows.get_mut(&n), number.parse())
                {
                    viewer.released(number, props, &self.env);
                }
            }
            _ => {}
        }
    }

    /// When there is something to do next
    fn wait(&self, now: Instant) -> Duration {
        let next = self.windows.values().filter_map(Viewer::wait).min();
        next.map_or(Duration::from_secs(3600), |t| {
            t.saturating_duration_since(now)
        })
    }

    fn tick(&mut self) {
        let now = Instant::now();
        for viewer in self.windows.values_mut() {
            viewer.tick(now, &self.env);
        }
    }

    fn input(&mut self, input: Input) {
        match input {
            Input::Commands(commands) => commands.iter().for_each(|c| self.command(c)),
            Input::News(n, epoch, news) => self.news(n, epoch, news),
            Input::Gone => self.quit(),
        }
    }
}

/// The parts of names such as `screen3` and `do3-fit`, with the number of the window
fn split(id: &str) -> Option<(&str, u32, &str)> {
    let start = id.find(|c: char| c.is_ascii_digit())?;
    let (name, rest) = id.split_at(start);
    let (n, rest) = rest.split_once('-').unwrap_or((rest, ""));
    Some((name, n.parse().ok()?, rest))
}

/// What someone has entered, if it makes sense
fn check(draft: &Draft) -> Result<Computer, &'static str> {
    let address = draft.address.trim();
    if address.is_empty() {
        return Err("Enter the address of the computer");
    }
    if !computers::is_address(address) {
        return Err("The address can’t contain spaces or special characters");
    }
    Ok(Computer {
        name: byo_kit::out::clean(draft.name.trim(), 100),
        address: address.to_owned(),
        port: computers::port(&draft.port)?,
        ..draft.computer.clone()
    })
}

/// What this computer is called
fn own_name() -> String {
    let command = std::process::Command::new("hostname").output();
    let name = command.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned());
    let name = name.unwrap_or_default();
    let name = name.trim_end_matches(".local");
    let person = std::env::var("USER").unwrap_or_default();
    match (person.as_str(), name) {
        ("", "") => String::new(),
        ("", name) => name.to_owned(),
        (person, "") => person.to_owned(),
        (person, name) => format!("{person} on {name}"),
    }
}

fn run() -> io::Result<()> {
    let (sender, inputs) = mpsc::channel();
    let env = Env {
        out: SharedOut::new(io::stdout()),
        sender: sender.clone(),
        folder: ask::folder()?,
        client: std::env::var("BYO_CLIENT").unwrap_or_else(|_| "remote-desktop".to_owned()),
        name: own_name(),
        has_clipboard: true,
    };
    let folder = env.folder.clone();
    read(sender);
    let mut app = App::new(env, computers::folder());
    app.open();
    if std::env::args().nth(1).as_deref() == Some("--settings") {
        app.act("settings", "");
    }
    while !app.is_over {
        match inputs.recv_timeout(app.wait(Instant::now())) {
            Ok(input) => app.input(input),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        app.tick();
    }
    std::fs::remove_dir_all(folder)
}

fn read(sender: Sender<Input>) {
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::Gone);
    });
}

fn main() -> ExitCode {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    // `ssh` has started us, as it has a question.
    if let Some(door) = std::env::var_os(ask::DOOR) {
        let text = std::env::args().nth(1).unwrap_or_default();
        return ask::run(Path::new(&door), &text);
    }
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("{e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests;

//! Opens apps of other computers, and shows how the connections to those are.
//!
//! `byo-remote` does all of it, see `services/remote/REMOTE.md`. This only shows its objects, and asks it for things.

mod draw;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::io;
use std::sync::mpsc;

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer};
use byo_kit::linked::{self, Device};
use byo_kit::objects::{is, text};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::{get, number};
use byo_kit::routes;
use byo_kit::tr;

const APP: &str = "org.byo.RemoteApps";
const SERVICE: &str = linked::COMPUTERS;
/// What we look at of others
const TYPES: [&str; 4] = ["remote", linked::COMPUTER, "remote-app", linked::DEVICE];

/// A computer, as `byo-remote` describes it
#[derive(Debug, Clone, Default, PartialEq)]
struct Computer {
    object: String,
    id: String,
    name: String,
    address: String,
    /// The linked device that it is, which has no address
    device: String,
    state: String,
    note: String,
    helper: String,
    /// How far it is with the helper, if that is on its way
    installing: String,
    home: String,
    latency: Option<u32>,
    /// How many apps there are there that need a screen of their own
    others: usize,
    is_added: bool,
    is_trying: bool,
    /// Nothing has come from it for a while.
    is_silent: bool,
    has_files: bool,
}

/// An app that could be opened
#[derive(Debug, Clone, PartialEq)]
struct Entry {
    id: String,
    name: String,
    comment: String,
    icon: String,
    is_kept: bool,
}

/// One that is open
#[derive(Debug, Clone, PartialEq)]
struct Running {
    object: String,
    computer: String,
    app: String,
    state: String,
    can_wait: bool,
}

/// What was asked for
enum Asked {
    /// The apps of the computer with this ID
    Apps(String),
    Added,
    /// Something of which one only hears if it fails
    Other(&'static str),
    /// The same, but the list is another one after it.
    Kept(String),
    Installed(String),
}

/// What an `alert` is about, with the ID of the computer
#[derive(Debug, Clone, PartialEq)]
enum Question {
    Remove(String),
    Install(String),
    Command(String),
    /// The helper couldn't be installed. What was written about it
    Failed(String),
    /// Whether `ssh` in a terminal should know linked devices
    Terminals,
    Note,
}

struct App {
    out: SharedOut,
    is_open: bool,
    is_full: bool,
    width: f64,
    /// The computers are shown, if there isn't space for both.
    is_choosing: bool,
    tree: ObjectTree,
    is_there: bool,
    /// There are linked devices, and terminals know them.
    is_linked: bool,
    has_terminals: bool,
    computers: Vec<Computer>,
    /// Those of others that let one sign in, and can be added
    devices: Vec<Device>,
    running: Vec<Running>,
    /// The ID of the one that is shown
    shown: Option<String>,
    /// The device that this was opened for, until it is among the computers
    wanted: Option<String>,
    apps: HashMap<String, Vec<Entry>>,
    /// The IDs of those where the helper is just being copied
    installing: Vec<String>,
    question: Option<Question>,
    /// The sheet for adding a computer is there, with what went wrong.
    adding: Option<String>,
    /// The sheet that says more about an installation is there.
    has_log: bool,
    fields: HashMap<&'static str, String>,
    opener: Option<String>,
    asked: HashMap<u64, Asked>,
    next: u64,
    drawn: draw::Drawn,
}

fn index_of(id: &str, start: &str) -> Option<usize> {
    id.strip_prefix(start)?.parse().ok()
}

fn read_apps(props: &[Prop]) -> Vec<Entry> {
    let decode = byo_kit::uri::decode;
    let one = |line: &str| {
        let [kept, id, name, comment, icon] = line.split('\t').collect::<Vec<_>>()[..] else {
            return None;
        };
        Some(Entry {
            id: decode(id),
            name: decode(name),
            comment: decode(comment),
            icon: decode(icon),
            is_kept: kept == "kept",
        })
    };
    let all = get(props, "apps").unwrap_or_default();
    let mut all: Vec<Entry> = all.lines().filter_map(one).collect();
    all.sort_by_key(|a| a.name.to_lowercase());
    all
}

impl App {
    fn new(out: SharedOut) -> Self {
        byo_kit::formats::observe(&out);
        out.batch(|em| {
            em.observe_many(&TYPES)?;
            em.observe("opener")?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        Self {
            out,
            is_open: false,
            is_full: false,
            width: 0.0,
            is_choosing: false,
            tree: ObjectTree::new(),
            is_there: false,
            is_linked: false,
            has_terminals: false,
            computers: Vec::new(),
            devices: Vec::new(),
            running: Vec::new(),
            shown: None,
            wanted: None,
            apps: HashMap::new(),
            installing: Vec::new(),
            question: None,
            adding: None,
            has_log: false,
            fields: HashMap::new(),
            opener: None,
            asked: HashMap::new(),
            next: 0,
            drawn: draw::Drawn::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn show(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.page(draw::window);
        self.draw();
    }

    /// Show the apps of a device, for another program.
    fn open_address(&mut self, url: &str) {
        self.wanted = linked::of_address(url).map(str::to_owned);
        self.show_wanted();
        self.draw();
    }

    fn route(&self) -> String {
        let computer = self.shown.iter().flat_map(|id| ["computers", id]);
        routes::of(computer)
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn go_to(&mut self, route: &str) -> bool {
        let Some(parts) = routes::parts(route) else {
            return false;
        };
        let parts: Vec<_> = parts.iter().map(String::as_str).collect();
        let computer = match parts.as_slice() {
            [] => self.computers.first(),
            ["computers", id] => self.computers.iter().find(|c| c.id == *id),
            _ => None,
        };
        let shown = computer.map(|c| c.id.clone());
        if shown.is_none() && !parts.is_empty() {
            return false;
        }
        self.shown = shown;
        self.is_choosing = false;
        self.draw();
        true
    }

    fn show_wanted(&mut self) {
        let Some(device) = &self.wanted else {
            return;
        };
        if let Some(computer) = self.computers.iter().find(|c| c.device == *device) {
            self.shown = Some(computer.id.clone());
            self.is_choosing = false;
            self.wanted = None;
        }
    }

    fn close(&mut self) {
        self.is_open = false;
        self.end_question();
        self.end_adding();
        self.end_log();
        self.drawn = draw::Drawn::default();
        self.page(|page| {
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
    }

    fn draw(&mut self) {
        if !self.is_open {
            return;
        }
        let mut page = Page::new(());
        // It is only away while someone looks at the rest.
        let mut drawn = std::mem::take(&mut self.drawn);
        drawn.update(self, &mut page);
        self.drawn = drawn;
        page.send(&self.out);
    }

    // -- What there is ------------------------------------------------------------------

    fn at(&self) -> Option<usize> {
        let id = self.shown.as_ref()?;
        self.computers.iter().position(|c| c.id == *id)
    }

    fn computer(&self) -> Option<&Computer> {
        self.computers.get(self.at()?)
    }

    fn with_id(&self, id: &str) -> Option<&Computer> {
        self.computers.iter().find(|c| c.id == id)
    }

    fn entries(&self) -> &[Entry] {
        let all = self.shown.as_ref().and_then(|id| self.apps.get(id));
        all.map_or(&[], |all| all)
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    /// Look at what `byo-remote` says.
    fn learn(&mut self) {
        let remote = self.tree.objects_of_type("remote").first().copied();
        self.is_there = remote.is_some();
        self.is_linked = remote.is_some_and(|r| is(r, "linked"));
        self.has_terminals = remote.is_some_and(|r| is(r, "ssh-config"));
        let computers = self.tree.objects_of_type("remote-computer").into_iter();
        let computers = computers.map(|c| Computer {
            object: c.id.clone(),
            id: text(c, "computer").to_owned(),
            name: text(c, "name").to_owned(),
            address: text(c, "address").to_owned(),
            device: text(c, "device").to_owned(),
            state: text(c, "state").to_owned(),
            note: text(c, "note").to_owned(),
            helper: text(c, "helper").to_owned(),
            installing: text(c, "installing").to_owned(),
            home: text(c, "home").to_owned(),
            latency: text(c, "latency").parse().ok(),
            others: text(c, "others").parse().unwrap_or(0),
            is_added: is(c, "added"),
            is_trying: is(c, "trying"),
            is_silent: is(c, "silent"),
            has_files: is(c, "files"),
        });
        let old = std::mem::take(&mut self.computers);
        self.computers = computers.collect();
        self.computers.sort_by_key(|c| c.name.to_lowercase());
        self.devices = linked::read(&self.tree);
        self.devices.retain(|d| {
            let is_here = self.computers.iter().any(|c| c.device == d.id);
            !d.is_own && !d.is_this && !is_here && d.offers(linked::SHELL)
        });
        let running = self.tree.objects_of_type("remote-app").into_iter();
        let running = running.map(|r| Running {
            object: r.id.clone(),
            computer: text(r, "computer").to_owned(),
            app: text(r, "app-id").to_owned(),
            state: text(r, "state").to_owned(),
            can_wait: is(r, "can-wait"),
        });
        self.running = running.collect();
        self.running.sort_by(|a, b| a.object.cmp(&b.object));
        self.show_wanted();
        if self.at().is_none() {
            self.shown = self.computers.first().map(|c| c.id.clone());
        }
        // Another state can mean that there are other apps.
        let is_new = |c: &&Computer| {
            let before = old.iter().find(|o| o.id == c.id);
            before.is_none_or(|b| (&b.helper, &b.state) != (&c.helper, &c.state))
        };
        let new: Vec<String> = self
            .computers
            .iter()
            .filter(is_new)
            .map(|c| c.id.clone())
            .collect();
        for id in new {
            self.load(&id);
        }
        self.draw();
    }

    fn ask(&mut self, target: &str, kind: &str, props: &[Prop], asked: Asked) {
        self.next += 1;
        self.asked.insert(self.next, asked);
        let seq = self.next;
        self.out.batch(|em| em.request(kind, seq, target, props));
    }

    /// Ask something of a computer.
    fn ask_of(&mut self, id: &str, kind: &str, props: &[Prop], asked: Asked) {
        if let Some(object) = self.with_id(id).map(|c| c.object.clone()) {
            self.ask(&object, kind, props, asked);
        }
    }

    fn load(&mut self, id: &str) {
        self.ask_of(id, "apps", &[], Asked::Apps(id.to_owned()));
    }

    fn answer(&mut self, asked: Asked, props: &[Prop]) {
        let error = get(props, "error").map(|error| match get(props, "message") {
            Some(message) => message.to_owned(),
            None => match error {
                "offline" => tr!("There is no connection to this computer.").to_owned(),
                "gone" => tr!("It no longer exists.").to_owned(),
                "no-app" => tr!("No app can open this item.").to_owned(),
                _ => tr!("The remote apps service isn’t responding.").to_owned(),
            },
        });
        match (asked, error) {
            (Asked::Apps(id), None) => {
                self.apps.insert(id, read_apps(props));
            }
            // There is another try when something changes.
            (Asked::Apps(_), Some(_)) => {}
            (Asked::Added, None) => {
                self.end_adding();
                self.shown = get(props, "computer")
                    .map(str::to_owned)
                    .or(self.shown.take());
                self.is_choosing = false;
            }
            (Asked::Added, Some(error)) => {
                if self.adding.is_some() {
                    self.adding = Some(error);
                    self.page(|page| draw::adding_note(self, page));
                }
            }
            (Asked::Kept(id), error) => {
                self.load(&id);
                if let Some(error) = error {
                    self.tell(tr!("Can’t change the launcher"), &error);
                }
            }
            (Asked::Installed(id), error) => {
                self.installing.retain(|i| *i != id);
                // Whoever has stopped it knows that.
                let error = error.filter(|_| get(props, "error") != Some("cancelled"));
                if let Some(error) = error {
                    let name = self.with_id(&id).map_or("", |c| &c.name).to_owned();
                    let title = tr!("Can’t install the helper on “{name}”", name);
                    match get(props, "details") {
                        Some(details) => {
                            let alert = Alert::new(&title).text(&error);
                            let alert = alert
                                .button("ok", tr!("OK"))
                                .button("more", tr!("More Info"));
                            let question = Question::Failed(details.to_owned());
                            self.question(question, alert.with("cancel", "ok"));
                        }
                        None => self.tell(&title, &error),
                    }
                }
            }
            (Asked::Other(title), Some(error)) => self.tell(title, &error),
            (Asked::Other(_), None) => {}
        }
        self.draw();
    }

    // -- Questions -------------------------------------------------------------------------

    fn question(&mut self, question: Question, alert: Alert) {
        self.end_question();
        self.question = Some(question);
        self.page(|page| alert.parent("w").with("app-id", APP).put("ask", page));
    }

    fn end_question(&mut self) {
        if self.question.take().is_some() {
            self.page(|page| page.remove("alert", "ask"));
        }
    }

    fn tell(&mut self, title: &str, text: &str) {
        self.question(Question::Note, Alert::new(title).text(text));
    }

    fn answered(&mut self, answer: Answer) {
        let question = self.question.take();
        self.page(|page| page.remove("alert", "ask"));
        match (question, answer.button) {
            (Some(Question::Remove(id)), "remove") => {
                self.ask_of(
                    &id,
                    "remove",
                    &[],
                    Asked::Other(tr!("Can’t remove this computer")),
                );
            }
            (Some(Question::Install(id)), "install") => {
                self.ask_of(&id, "install", &[], Asked::Installed(id.clone()));
                self.installing.push(id);
                self.draw();
            }
            (Some(Question::Terminals), "on") => self.set_terminals("on"),
            (Some(Question::Failed(details)), "more") => {
                self.end_log();
                self.has_log = true;
                self.page(|page| {
                    draw::log(&details, page);
                    page.focus("log-body", "");
                });
            }
            (Some(Question::Command(id)), "run") if !answer.text.trim().is_empty() => {
                let command = [val("command", answer.text.trim())];
                self.ask_of(
                    &id,
                    "launch",
                    &command,
                    Asked::Other(tr!("Can’t run the command")),
                );
            }
            _ => {}
        }
    }

    fn set_terminals(&mut self, to: &str) {
        let asked = Asked::Other(tr!("Can’t change your SSH configuration"));
        self.ask(SERVICE, "ssh-config", &[val("to", to)], asked);
    }

    fn end_log(&mut self) {
        if std::mem::take(&mut self.has_log) {
            self.page(|page| page.remove("app-window", "log"));
        }
    }

    // -- Adding a computer --------------------------------------------------------------------

    fn start_adding(&mut self, seat: &str) {
        if self.adding.is_none() {
            self.adding = Some(String::new());
            self.fields.clear();
            let devices = self.devices.clone();
            self.page(|page| draw::adding(&devices, page));
        }
        self.page(|page| page.focus("add-address", seat));
    }

    fn end_adding(&mut self) {
        if self.adding.take().is_some() {
            self.page(|page| page.remove("app-window", "add"));
        }
    }

    fn add(&mut self) {
        let props = ["address", "name", "port"].map(|name| {
            let value = self.fields.get(name).map_or("", |v| v.trim());
            val(name, value)
        });
        self.ask(SERVICE, "add", &props, Asked::Added);
    }

    // -- What people do ---------------------------------------------------------------------------

    fn act(&mut self, name: &str, seat: &str) -> bool {
        if !draw::can(self, name) {
            return false;
        }
        let computer = self.computer().cloned().unwrap_or_default();
        let id = computer.id.clone();
        match name {
            "add" => self.start_adding(seat),
            "close" => self.close(),
            "connect" => self.ask_of(&id, "connect", &[], Asked::Other(tr!("Can’t connect"))),
            "disconnect" => self.ask_of(
                &id,
                "disconnect",
                &[],
                Asked::Other(tr!("Can’t disconnect")),
            ),
            "refresh" => self.ask_of(
                &id,
                "refresh",
                &[],
                Asked::Other(tr!("Can’t refresh the list")),
            ),
            "files" => {
                let Some(opener) = self.opener.clone() else {
                    return false;
                };
                let props = [val("paths", computer.home), val("type", "inode/directory")];
                self.ask(
                    &opener,
                    "open",
                    &props,
                    Asked::Other(tr!("Can’t show the files")),
                );
            }
            "run" => {
                let alert = Alert::new(&tr!("Run a command on “{name}”", name = computer.name));
                let text = tr!(
                    "The command has to be an app that works with BYO/OS. It quits when the connection is lost."
                );
                let alert = alert
                    .text(text)
                    .field("", "byo-notes")
                    // Translators: A button that starts a program
                    .button("run", tr!("Run"))
                    .cancel();
                self.question(Question::Command(id), alert);
            }
            "remove" => {
                let alert = Alert::new(&tr!("Remove “{name}”?", name = computer.name));
                let text = tr!(
                    "Its apps are also removed from the launcher and the dock of this computer. Nothing changes on \
                            the other computer."
                );
                let alert = alert.text(text).danger("remove", tr!("Remove")).cancel();
                self.question(Question::Remove(id), alert);
            }
            "install" => {
                let alert = Alert::new(&tr!(
                    "Install the helper on “{name}”?",
                    name = computer.name
                ));
                let text = tr!(
                    "byo-remote-helper is copied to ~/.local/bin on that computer. It lists the apps there, and keeps \
                            them running while the connection is lost. If there is none for its system yet, it is built first."
                );
                let alert = alert.text(text).button("install", tr!("Install")).cancel();
                self.question(Question::Install(id), alert);
            }
            "terminals" if self.has_terminals => self.set_terminals("off"),
            "terminals" => {
                let text = tr!(
                    "One line is added to ~/.ssh/config, so that commands such as “ssh laptop” work in any terminal. \
                            Devices are included once you’ve connected to them here."
                );
                let alert = Alert::new(tr!("Use linked devices in terminals?")).text(text);
                self.question(Question::Terminals, alert.button("on", tr!("Add")).cancel());
            }
            "stop-install" => {
                self.ask_of(&id, "stop-install", &[], Asked::Other(tr!("Can’t stop it")));
            }
            "toolbar" => {
                self.page(|page| page.message("customize", "bar-top", &[val("seat", seat)]));
            }
            "full" => {
                let is_full = self.is_full;
                self.page(|page| page.toggle_full("w", is_full));
            }
            _ => return false,
        }
        true
    }

    /// A button next to an app
    fn act_on_app(&mut self, name: &str, at: usize) -> bool {
        let Some((entry, id)) = self.entries().get(at).cloned().zip(self.shown.clone()) else {
            return false;
        };
        let app = val("app", &*entry.id);
        match name {
            "open" => self.ask_of(
                &id,
                "launch",
                &[app],
                Asked::Other(tr!("Can’t open the app")),
            ),
            "keep" => {
                let to = val("to", if entry.is_kept { "off" } else { "on" });
                self.ask_of(&id, "keep", &[app, to], Asked::Kept(id.clone()));
            }
            _ => return false,
        }
        true
    }

    fn act_on_running(&mut self, message: &str, at: usize) -> bool {
        let Some(running) = self.running_here().nth(at) else {
            return false;
        };
        let object = running.object.clone();
        self.page(|page| page.message(message, &object, &[]));
        true
    }

    /// The apps of the computer that is shown
    fn running_here(&self) -> impl Iterator<Item = &Running> {
        let shown = self.shown.as_ref();
        self.running
            .iter()
            .filter(move |r| Some(&r.computer) == shown)
    }

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        match (id, kind) {
            ("main", "activate") => self.show(),
            ("main", "open") => {
                self.show();
                if let Some(url) = get(props, "url") {
                    self.open_address(url);
                }
            }
            ("main", "action") => {
                self.show();
                return self.act(get(props, "name").unwrap_or_default(), seat);
            }
            ("main", "quit") | ("w", "close") => self.close(),
            ("w", "configure") => {
                self.is_full = get(props, "mode") == Some("fullscreen");
                self.page(|page| page.resize("w", props));
            }
            ("w", "activate") => self.page(|page| page.focus("computers", seat)),
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("body", "keydown") => return self.key(props, seat),
            ("nav", "navigate") => {
                return self.go_to(get(props, "route").unwrap_or_default());
            }
            ("nav", "back") => {
                self.is_choosing = true;
                self.draw();
            }
            ("computers", "select") => {
                let at = get(props, "selected").and_then(|s| s.parse::<usize>().ok());
                if let Some(computer) = at.and_then(|at| self.computers.get(at)) {
                    self.shown = Some(computer.id.clone());
                    self.wanted = None;
                    self.is_choosing = false;
                }
                self.draw();
            }
            ("ask", "press") => self.answered(Answer::of(props)),
            ("log", "close") | ("log-done", "press") => self.end_log(),
            ("log-body", "keydown") => match get(props, "key") {
                Some("Escape" | "Enter") => self.end_log(),
                _ => return false,
            },
            ("add", "close") | ("add-no", "press") => self.end_adding(),
            ("add-yes", "press") => self.add(),
            ("add-body", "keydown") => match get(props, "key") {
                Some("Escape") => self.end_adding(),
                Some("Enter") => self.add(),
                _ => return false,
            },
            ("add-address" | "add-name" | "add-port", "input" | "change") => {
                let name = match id {
                    "add-address" => "address",
                    "add-name" => "name",
                    _ => "port",
                };
                let value = get(props, "value").unwrap_or_default();
                self.fields.insert(name, value.to_owned());
            }
            (_, "press" | "activate") => {
                if let Some(at) = index_of(id, "open-") {
                    return self.act_on_app("open", at);
                }
                if let Some(at) = index_of(id, "keep-") {
                    return self.act_on_app("keep", at);
                }
                if let Some(at) = index_of(id, "quit-") {
                    return self.act_on_running("end", at);
                }
                if let Some(at) = index_of(id, "add-device-") {
                    let Some(device) = self.devices.get(at) else {
                        return false;
                    };
                    let props = linked::add(&device.id);
                    self.ask(SERVICE, "add", &props, Asked::Added);
                    return true;
                }
                if let Some(at) = index_of(id, "again-") {
                    return self.act_on_running("reopen", at);
                }
                return match id.split_once('-') {
                    Some(("do" | "page" | "menu", name)) => self.act(name, seat),
                    _ => false,
                };
            }
            _ => return false,
        }
        true
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) {
            return self.act(name, seat);
        }
        if get(props, "key") == Some("Escape") && self.is_narrow() && !self.is_choosing {
            self.is_choosing = true;
            self.draw();
            return true;
        }
        false
    }

    /// Returns whether to go on.
    fn command(&mut self, command: Command) -> bool {
        match command {
            Command::Upsert { kind, id, .. } if kind == "opener" => {
                self.opener = Some(id.to_string());
                self.draw();
            }
            Command::Destroy { kind, .. } if kind == "opener" => self.opener = None,
            Command::Response { seq, props, .. } => {
                if let Some(asked) = self.asked.remove(&seq) {
                    self.answer(asked, &props);
                }
            }
            Command::Request { kind, seq, .. } => {
                let answer = [val("error", "unhandled")];
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let id = id.rsplit(':').next().unwrap_or_default();
                let handled = self.event(kind.as_str(), id, &props);
                let answer = [val("handled", handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
                return self.is_open;
            }
            _ => {}
        }
        true
    }

    /// Returns whether to go on.
    fn commands(&mut self, commands: Vec<Command>) -> bool {
        let is_theirs = |c: &Command| match c {
            Command::Upsert { kind, .. }
            | Command::Patch { kind, .. }
            | Command::Destroy { kind, .. } => TYPES.iter().any(|t| *kind == **t),
            _ => false,
        };
        if byo_kit::formats::is_new(&commands) {
            self.draw();
        }
        let theirs: Vec<_> = commands.iter().filter(|c| is_theirs(c)).cloned().collect();
        if !theirs.is_empty() {
            self.tree.apply(&theirs, str::to_owned, |_, _| ());
            self.learn();
        }
        commands.into_iter().all(|c| self.command(c))
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let mut app = App::new(SharedOut::new(io::stdout()));
    std::thread::spawn(move || byo_kit::input::read(|commands| drop(sender.send(commands))));
    app.show();
    match std::env::args().nth(1).as_deref() {
        Some("--add") => drop(app.act("add", "")),
        Some(url) => app.open_address(url),
        None => {}
    }
    for commands in inputs {
        if !app.commands(commands) {
            break;
        }
    }
}

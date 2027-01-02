//! What software, fonts and data are made of, and under which licenses. See `LICENSES.md`.
//!
//! `byo-licenses-collect` finds that out for what we ship, and `byo-licenses` shows it, with what is installed.
//!
//! What it shows is here and in `draw.rs`. That is also what an app is, for the item “About” in its menu, with
//! `about:<app-id>`.

pub mod alpine;
pub mod brew;
pub mod cargo;
pub mod catalog;
pub mod collect;
pub mod components;
pub mod data;
pub mod debian;
mod draw;
pub mod flow;
pub mod holders;
pub mod installed;
pub mod pacman;
mod rows;
pub mod spdx;
pub mod texts;

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Stdio};
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use crate::catalog::{Catalog, Counts, Filter, License, Origin, Package, Place, Source, Text};
use crate::data::Shipped;
use crate::rows::{Row, What};
use byo::pipes::Io;
use byo::{Command, Prop};
use byo_kit::component::list;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::routes;
use byo_kit::{tr, tr_later, tr_now};

const APP: &str = "org.byo.Licenses";
const NAME: &str = tr_later!("Licenses");
const FILES: &str = "org.byo.Explorer";
const PLAIN: &str = "text/plain;charset=utf-8";

/// What can be seen if there isn't enough space for everything
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pane {
    Side,
    List,
    Details,
}

/// Whether we know what BYO/OS is made of
#[derive(Debug, Clone, PartialEq)]
enum Own {
    /// Nobody has looked yet.
    Unknown,
    Reading,
    There,
    Missing,
    Making,
    Failed(String),
}

/// What an `application` object says
#[derive(Debug, Clone, Default, PartialEq)]
struct Info {
    name: String,
    comment: String,
    app_id: String,
}

/// The text that is shown
#[derive(Debug, Clone, PartialEq)]
struct Body {
    /// The number of its field, so that each text begins at its start
    number: usize,
    shown: String,
    is_mono: bool,
    /// It was too long to show all of it.
    is_cut: bool,
}

/// Which package is shown. Its place changes when there are more.
type Chosen = (Source, String, String);

struct Copied {
    id: String,
    seat: String,
    text: String,
}

enum Message {
    Commands(Vec<Command>),
    /// What we ship, or nothing if there is no file for it
    Shipped(Option<Box<Catalog>>),
    Installed(Vec<Package>),
    /// There is no more.
    Looked,
    Made(Result<(), String>),
    End,
}

struct App {
    out: SharedOut,
    sender: Sender<Message>,
    is_open: bool,
    /// The app that the small window is about
    about: Option<String>,
    width: f64,
    opener: Option<String>,
    /// `application` objects by their IDs
    apps: HashMap<String, Info>,
    catalog: Catalog,
    own: Own,
    /// Whether what is installed is looked for, or was
    is_looking: bool,
    has_looked: bool,
    filter: Filter,
    /// Someone wants to see what an app has in it, and we don't know yet.
    waiting: Option<String>,
    /// Places in the catalog
    shown: Vec<usize>,
    counts: Counts,
    rows: Vec<Row>,
    has_all_holders: bool,
    /// See `draw::selected`.
    is_odd: bool,
    chosen: Option<Chosen>,
    /// Which of its texts
    which: usize,
    body: Option<Body>,
    /// How many texts were shown
    bodies: usize,
    pane: Pane,
    side_range: (usize, usize),
    range: (usize, usize),
    /// The number of the field to search in. An empty one is a new one.
    find: usize,
    copied: Option<Copied>,
    next: u64,
    asked: u64,
    parts: draw::Places,
}

/// The app in `about:org.byo.Viewer`. Others have other meanings for this scheme, such as `about:blank`.
fn about(url: &str) -> Option<&str> {
    let id = url.strip_prefix("about:")?.trim_start_matches('/');
    let is_fine = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
    (id.contains('.') && id.len() < 200 && id.chars().all(is_fine)).then_some(id)
}

/// Where our programs are from
const HOME: &str = "https://github.com/byo-os/byo-os";

/// The last part of the name of an app, as words: `Task Manager` for `org.byo.TaskManager`
fn words(app_id: &str) -> String {
    let mut words = String::new();
    for c in app_id.rsplit('.').next().unwrap_or(app_id).chars() {
        if c.is_uppercase() && words.ends_with(char::is_lowercase) {
            words.push(' ');
        }
        words.push(c);
    }
    words
}

/// Read what we ship, in a thread. That takes a moment.
fn read_shipped(sender: Sender<Message>) {
    std::thread::spawn(move || {
        let all = data::find().and_then(|path| match Shipped::read(&path) {
            Ok(mut shipped) => {
                let folder = data::user_folder();
                let there = list::all().iter();
                let there: Vec<_> = there
                    .filter(|e| e.is_for(std::env::consts::OS) && e.is_there())
                    .collect();
                components::add(&mut shipped, &there, &list::own_folder());
                let mut all = Catalog::default();
                all.add_shipped(shipped, |file| {
                    let path = folder.join(file);
                    path.is_file().then_some(path)
                });
                Some(Box::new(all))
            }
            Err(e) => {
                tracing::warn!("can't read {}: {e}", path.display());
                None
            }
        });
        // Nobody is there any more if this fails.
        let _ = sender.send(Message::Shipped(all));
    });
}

fn look_around(sender: Sender<Message>) {
    std::thread::spawn(move || {
        installed::look(Path::new("/"), &mut |part| {
            sender.send(Message::Installed(part)).is_ok()
        });
        let _ = sender.send(Message::Looked);
    });
}

/// Run the program that makes the list of what we ship.
fn make(root: &Path) -> Result<(), String> {
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let program = program.with_file_name("byo-licenses-collect");
    let output = Process::new(&program)
        .arg("--root")
        .arg(root)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            tr!(
                "Couldn’t start {program}: {error}",
                program = program.display(),
                error = e
            )
        })?;
    match output.status.success() {
        true => Ok(()),
        false => {
            let error = String::from_utf8_lossy(&output.stderr);
            let last = error.lines().rfind(|l| !l.trim().is_empty());
            Err(last
                .unwrap_or(tr!("No reason was given."))
                .trim()
                .to_owned())
        }
    }
}

impl App {
    fn new(out: SharedOut, sender: Sender<Message>) -> Self {
        byo_kit::formats::observe(&out);
        out.batch(|em| {
            em.observe_many(&["opener", "application", "clipboard"])?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        Self {
            out,
            sender,
            is_open: false,
            about: None,
            width: 0.0,
            opener: None,
            apps: HashMap::new(),
            catalog: Catalog::default(),
            own: Own::Unknown,
            is_looking: false,
            has_looked: false,
            filter: Filter::default(),
            waiting: None,
            shown: Vec::new(),
            counts: Counts::default(),
            rows: Vec::new(),
            has_all_holders: false,
            is_odd: false,
            chosen: None,
            which: 0,
            body: None,
            bodies: 0,
            pane: Pane::List,
            side_range: (0, 0),
            range: (0, 0),
            find: 0,
            copied: None,
            next: 0,
            asked: 0,
            parts: draw::Places::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    /// Start to read what isn't known yet. The window about an app only needs what we ship.
    fn load(&mut self, is_all: bool) {
        if self.own == Own::Unknown {
            self.own = Own::Reading;
            read_shipped(self.sender.clone());
        }
        if is_all && !self.is_looking {
            self.is_looking = true;
            look_around(self.sender.clone());
        }
    }

    fn open(&mut self, seat: &str) {
        self.load(true);
        if self.is_open {
            let seat = (!seat.is_empty()).then(|| val("seat", seat));
            return self.page(|page| page.message("activate", "w", seat.as_slice()));
        }
        self.is_open = true;
        self.page(draw::window);
        self.refresh();
    }

    fn open_about(&mut self, app_id: &str, seat: &str) {
        self.load(false);
        let is_new = self.about.is_none();
        self.about = Some(app_id.to_owned());
        if is_new {
            self.page(draw::about_window);
        }
        self.draw();
        if !is_new {
            let seat = (!seat.is_empty()).then(|| val("seat", seat));
            self.page(|page| page.message("activate", "about", seat.as_slice()));
        }
    }

    /// Something that someone wants to see. Returns whether it was understood.
    fn open_url(&mut self, url: &str, seat: &str) -> bool {
        let app = about(url);
        if let Some(app) = app {
            self.open_about(app, seat);
        }
        app.is_some()
    }

    fn draw(&mut self) {
        let mut page = Page::new(());
        if self.is_open {
            draw::all(self, &mut page);
        }
        if self.about.is_some() {
            draw::about(self, &mut page);
        }
        page.send(&self.out);
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    /// Whether the details are next to the others
    fn is_wide(&self) -> bool {
        self.width <= 0.0 || self.width >= draw::WIDE
    }

    fn is_seen(&self, pane: Pane) -> bool {
        match pane {
            _ if self.is_wide() => true,
            Pane::Side if !self.is_narrow() => true,
            // There always is something.
            Pane::List if !self.is_narrow() => self.pane != Pane::Details,
            _ => self.pane == pane,
        }
    }

    fn package(&self) -> Option<&Package> {
        self.catalog.get(self.at()?)
    }

    fn at(&self) -> Option<usize> {
        let (source, name, version) = self.chosen.as_ref()?;
        self.catalog.place_of(*source, name, version)
    }

    fn text(&self) -> Option<&Text> {
        self.package()?.texts.get(self.which)
    }

    fn read(&self, text: &Text) -> Option<String> {
        match &text.from {
            Origin::Shipped(at) => Some(self.catalog.shipped_text(*at).to_owned()),
            Origin::Usual(name) => texts::standard(name).map(str::to_owned),
            Origin::File(path) => installed::read(path).map(|t| texts::tidy(&t)),
        }
    }

    /// Work out what is shown, after the filter or what there is has changed, and show it.
    fn refresh(&mut self) {
        if let Place::Program(at) = self.filter.place
            && at >= self.catalog.programs.len()
        {
            self.filter.place = Place::Everything;
        }
        self.shown = self.catalog.find(&self.filter);
        self.counts = self.catalog.counts(&self.filter);
        self.rows = rows::rows(
            &self.catalog,
            &self.counts,
            &self.filter,
            self.has_all_holders,
        );
        if self.is_open {
            self.draw();
        }
    }

    /// The same after someone has changed the filter
    fn filtered(&mut self) {
        self.refresh();
        // What was chosen may not be there any more. The overview is more useful then.
        if self.at().is_some_and(|at| !self.shown.contains(&at)) {
            self.choose(None);
        }
        if self.is_open && !self.shown.is_empty() {
            self.page(|page| page.message("reveal", "list", &[val("index", "0")]));
        }
    }

    fn choose(&mut self, chosen: Option<Chosen>) {
        if self.chosen != chosen {
            self.chosen = chosen;
            self.which = 0;
            self.show_text();
        }
        self.draw();
    }

    /// Prepare the text that is chosen.
    fn show_text(&mut self) {
        let Some(text) = self.text() else {
            self.body = None;
            return;
        };
        let whole = self.read(text);
        self.body = whole.map(|whole| {
            let (mut shown, is_mono) = flow::flow(&whole);
            let is_cut = shown.len() > draw::LONGEST;
            if is_cut {
                let end = (0..=draw::LONGEST)
                    .rev()
                    .find(|i| shown.is_char_boundary(*i));
                shown.truncate(end.unwrap_or(0));
                let end = shown.rfind('\n').unwrap_or(shown.len());
                shown.truncate(end);
            }
            self.bodies += 1;
            Body {
                number: self.bodies,
                shown,
                is_mono,
                is_cut,
            }
        });
    }

    fn clear_search(&mut self) {
        if !self.filter.text.is_empty() {
            self.filter.text.clear();
            self.find += 1;
        }
    }

    fn field(&self) -> String {
        format!("find-{}", self.find)
    }

    /// Choose something at the side. What was chosen before is let go.
    /// What is chosen, or else what the list is of. Licenses and names only filter that.
    fn route(&self) -> String {
        if let Some((source, name, version)) = &self.chosen {
            return routes::of(["packages", source.key(), name, version]);
        }
        match self.filter.place {
            Place::Everything => "/".to_owned(),
            Place::Shipped => routes::of(["shipped"]),
            Place::Computer => routes::of(["computer"]),
            Place::Source(source) => routes::of(["from", source.key()]),
            Place::Program(at) => {
                let program = self.catalog.programs.get(at);
                routes::of(program.map(|p| ["programs", &p.name]).into_iter().flatten())
            }
        }
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn go_to(&mut self, route: &str) -> bool {
        let source = |key: &str| Source::ALL.into_iter().find(|s| s.key() == key);
        let program = |name: &str| self.catalog.programs.iter().position(|p| p.name == name);
        let Some(parts) = routes::parts(route) else {
            return false;
        };
        let parts: Vec<_> = parts.iter().map(String::as_str).collect();
        let mut chosen = None;
        let place = match parts.as_slice() {
            [] => Some(Place::Everything),
            ["shipped"] => Some(Place::Shipped),
            ["computer"] => Some(Place::Computer),
            ["from", key] => source(key).map(Place::Source),
            ["programs", name] => program(name).map(Place::Program),
            // Not everything has a version.
            ["packages", key, name, version @ ..] if version.len() < 2 => {
                let version = version.first().copied().unwrap_or_default();
                let found = source(key).filter(|s| {
                    let at = self.catalog.place_of(*s, name, version);
                    at.is_some()
                });
                chosen = found.map(|s| (s, (*name).to_owned(), version.to_owned()));
                chosen.is_some().then_some(self.filter.place)
            }
            _ => None,
        };
        let Some(place) = place else {
            return false;
        };
        let is_shown = chosen.as_ref().is_some_and(|(source, name, version)| {
            let at = self.catalog.place_of(*source, name, version);
            at.is_some_and(|at| self.shown.contains(&at))
        });
        if !is_shown {
            self.filter = Filter {
                place: if chosen.is_some() {
                    Place::Everything
                } else {
                    place
                },
                ..Filter::default()
            };
            self.find += 1;
            self.is_odd = !self.is_odd;
            self.filtered();
        }
        self.pane = if chosen.is_some() {
            Pane::Details
        } else {
            Pane::List
        };
        self.choose(chosen);
        true
    }

    fn toggle(&mut self, what: &What) {
        match what {
            What::Place(place) => {
                self.filter.place = match self.filter.place == *place {
                    true => Place::Everything,
                    false => *place,
                };
            }
            What::License(license) => {
                let is_chosen = self.filter.license.as_ref() == Some(license);
                self.filter.license = (!is_chosen).then(|| license.clone());
            }
            What::Holder(key) => {
                let is_chosen = self.filter.holder.as_ref() == Some(key);
                self.filter.holder = (!is_chosen).then(|| key.clone());
            }
            What::AllHolders => self.has_all_holders = true,
            What::Heading => {}
        }
        // The list has selected what was pressed, which may be a heading.
        self.is_odd = !self.is_odd;
        self.filtered();
    }

    fn note(&self, title: &str, body: &str) {
        let note = [
            val("app", tr_now!(NAME)),
            val("app-id", APP),
            val("summary", title),
            val("body", body),
            flag("transient"),
        ];
        self.page(|page| page.put("notification", "note", &note));
    }

    fn request(&mut self, kind: &str, target: &str, props: &[Prop]) {
        self.asked += 1;
        let seq = self.asked;
        self.out.batch(|em| em.request(kind, seq, target, props));
    }

    fn open_website(&mut self) {
        let link = self.package().map(|p| p.homepage.clone());
        // It comes from packages, so it could be anything.
        let link = link.filter(|l| l.starts_with("https://") || l.starts_with("http://"));
        if let Some(link) = link {
            self.open_link(&link);
        }
    }

    fn open_link(&mut self, link: &str) {
        match self.opener.clone() {
            Some(opener) => self.request("open", &opener, &[val("url", link)]),
            None => self.note(tr!("No app can open this website"), link),
        }
    }

    /// The file that the text is from
    fn file(&self) -> Option<&PathBuf> {
        match &self.text()?.from {
            Origin::File(path) => Some(path),
            _ => None,
        }
    }

    fn show_file(&mut self) {
        let Some(file) = self.file().cloned() else {
            return;
        };
        let explorer = self.apps.iter().find(|(_, a)| a.app_id == FILES);
        let explorer = explorer.map(|(id, _)| id.clone());
        match (explorer, self.opener.clone()) {
            (Some(app), _) => {
                self.request("launch", &app, &[val("paths", file.to_string_lossy())]);
            }
            (None, Some(opener)) => {
                let folder = file.parent().unwrap_or(Path::new("/"));
                let folder = [val("paths", folder.to_string_lossy())];
                self.request("open", &opener, &folder);
            }
            _ => self.note(
                tr!("Couldn’t show the file"),
                tr!("No app can open folders."),
            ),
        }
    }

    fn copy(&mut self, seat: &str) {
        let Some(text) = self.text().and_then(|t| self.read(t)) else {
            return;
        };
        self.uncopy();
        self.next += 1;
        let id = format!("copied-{}", self.next);
        let props = [val("seat", seat), val("types", PLAIN)];
        self.page(|page| page.put("clipboard", &id, &props));
        self.copied = Some(Copied {
            id,
            seat: seat.to_owned(),
            text,
        });
        self.draw();
    }

    fn uncopy(&mut self) {
        if let Some(old) = self.copied.take() {
            self.page(|page| page.remove("clipboard", &old.id));
        }
    }

    /// The answer to `?paste`
    fn paste(&self, id: &str, props: &[Prop]) -> Vec<Prop> {
        let error = |error: &str| vec![val("error", error)];
        let is_it = |c: &&Copied| id.rsplit(':').next() == Some(&*c.id);
        let Some(copied) = self.copied.as_ref().filter(is_it) else {
            return error("failed");
        };
        let wanted = get(props, "type").unwrap_or("*/*");
        if byo::mime::choose(&[PLAIN], wanted).is_none() {
            return error("no-such-type");
        }
        if copied.text.len() < 32 << 10 || has(props, "inline") {
            return vec![val("type", PLAIN), val("text", &*copied.text)];
        }
        let file = byo::memory::anonymous().and_then(|mut file| {
            file.write_all(copied.text.as_bytes())?;
            Ok(file)
        });
        let Ok(file) = file else {
            return error("failed");
        };
        let path = byo::memory::path_of(&file);
        // They open it at once.
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(5));
            drop(file);
        });
        vec![val("type", PLAIN), val("path", path)]
    }

    fn make(&mut self) {
        let Some(root) = data::checkout() else {
            return;
        };
        self.own = Own::Making;
        let task = [
            val("title", tr!("Creating the license list")),
            val("app-id", APP),
            val("icon", "sf:checkmark.seal fd:text-x-copying"),
        ];
        self.page(|page| page.put("task", "making", &task));
        let sender = self.sender.clone();
        std::thread::spawn(move || drop(sender.send(Message::Made(make(&root)))));
        self.draw();
    }

    /// Show what one of our apps has in it.
    fn show_credits(&mut self, app_id: &str, seat: &str) {
        self.waiting = None;
        match self.catalog.program(app_id) {
            Some(at) => {
                self.filter = Filter {
                    place: Place::Program(at),
                    ..Filter::default()
                };
                self.find += 1;
                self.is_odd = !self.is_odd;
                self.chosen = None;
                self.body = None;
                self.pane = Pane::List;
            }
            None if matches!(self.own, Own::Unknown | Own::Reading | Own::Making) => {
                self.waiting = Some(app_id.to_owned());
            }
            None => {}
        }
        if self.is_open {
            self.filtered();
        }
        self.open(seat);
    }

    /// Whether something can be done now, for menus and buttons
    fn can(&self, name: &str) -> bool {
        match name {
            "website" => self
                .package()
                .is_some_and(|p| p.homepage.starts_with("http")),
            "copy" | "select-all" => self.body.is_some() && self.is_seen(Pane::Details),
            "copy-text" => self.body.is_some(),
            "file" => self.file().is_some(),
            "clear" => !self.filter.is_empty(),
            "overview" => self.chosen.is_some() || !self.is_seen(Pane::Details),
            "make" => self.own != Own::Making,
            "back" => match self.pane {
                Pane::Details => !self.is_wide(),
                Pane::List => self.is_narrow(),
                Pane::Side => false,
            },
            _ => true,
        }
    }

    /// Something from the menu or a button. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        if !self.can(name) {
            return false;
        }
        match name {
            "website" => self.open_website(),
            "file" => self.show_file(),
            "copy-text" => self.copy(seat),
            "copy" | "select-all" => {
                let Some(field) = self.body.as_ref().map(draw::text_field) else {
                    return false;
                };
                let seat: Vec<_> = (!seat.is_empty())
                    .then(|| val("seat", seat))
                    .into_iter()
                    .collect();
                self.page(|page| match name {
                    "copy" => page.message("copy", &field, &seat),
                    _ => {
                        page.message("focus", &field, &seat);
                        let props: Vec<_> = [val("by", "all")].into_iter().chain(seat).collect();
                        page.message("select", &field, &props);
                    }
                });
            }
            "find" => {
                if !self.is_seen(Pane::Side) {
                    self.pane = Pane::Side;
                    self.draw();
                }
                self.page(|page| page.focus(&self.field(), seat));
            }
            "clear" => {
                self.filter = Filter {
                    text: std::mem::take(&mut self.filter.text),
                    ..Filter::default()
                };
                self.is_odd = !self.is_odd;
                self.filtered();
            }
            "overview" => {
                self.pane = Pane::Details;
                self.choose(None);
            }
            "results" => {
                self.pane = Pane::List;
                self.draw();
            }
            "back" => {
                self.pane = match self.pane {
                    Pane::Details => Pane::List,
                    _ => Pane::Side,
                };
                self.draw();
            }
            "make" => self.make(),
            "toolbar" => {
                let props = [val("seat", seat)];
                self.page(|page| page.message("customize", "bar-top", &props));
            }
            "close" => self.close(),
            _ => return false,
        }
        true
    }

    fn close(&mut self) {
        self.is_open = false;
        self.page(|page| {
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
        self.parts.forget_window();
    }

    fn close_about(&mut self) {
        if self.about.take().is_some() {
            self.page(|page| page.remove("app-window", "about"));
            self.parts.forget_about();
        }
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        let at = |name| number(props, name).unwrap_or(0.0) as usize;
        let range = (at("first"), at("last") + 1);
        let current = || {
            let one = get(props, "current").or(get(props, "selected"));
            one.and_then(|s| s.parse::<usize>().ok())
        };
        match (id, kind) {
            ("main", "open") => {
                let url = get(props, "url").unwrap_or_default();
                if !self.open_url(url, seat) {
                    self.open(seat);
                }
            }
            ("main", "activate") => self.open(seat),
            ("note", "close") => self.page(|page| page.remove("notification", "note")),
            ("w", "close") => self.close(),
            ("about", "close") => self.close_about(),
            ("w", "configure") => {
                self.page(|page| page.resize("w", props));
            }
            ("w", "activate") => {
                let place = match self.shown.is_empty() || !self.is_seen(Pane::List) {
                    true => "body",
                    false => "list",
                };
                self.page(|page| page.focus(place, seat));
            }
            ("about", "activate") => self.page(|page| page.focus("about-body", seat)),
            ("about-body", "keydown") => {
                let is_close = byo_kit::keys::is_shortcut("Ctrl+W", props);
                if !is_close && !matches!(get(props, "key"), Some("Escape" | "Enter")) {
                    return false;
                }
                self.close_about();
            }
            ("about-close", "press") => self.close_about(),
            ("about-source", "press") => self.open_link(HOME),
            ("about-credits", "press") => {
                if let Some(app) = self.about.clone() {
                    self.show_credits(&app, seat);
                }
            }
            ("body", "keydown") => return self.key(props, seat),
            ("split", "navigate") => return self.go_to(get(props, "route").unwrap_or_default()),
            ("split" | "pages", "back") => return self.act("back", seat),
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("rows", "range") => {
                self.side_range = range;
                self.draw();
            }
            ("rows", "select") => {
                let what = current()
                    .and_then(|i| self.rows.get(i))
                    .map(|r| r.what.clone());
                if let Some(what) = what {
                    self.toggle(&what);
                }
            }
            ("rows", "open") => return self.act("results", seat),
            ("list", "range") => {
                self.range = range;
                self.draw();
            }
            ("list", "select") => {
                let chosen = current().and_then(|i| self.shown.get(i));
                let chosen = chosen.and_then(|at| self.catalog.get(*at));
                let chosen = chosen.map(|p| (p.source, p.name.clone(), p.version.clone()));
                // In a window without space for both, one click is enough, as in the list at the side.
                if chosen.is_some() {
                    self.pane = Pane::Details;
                }
                self.choose(chosen);
            }
            ("list", "open") => {
                self.pane = Pane::Details;
                self.draw();
            }
            ("which", "change") => {
                self.which = value.parse().unwrap_or(0);
                self.show_text();
                self.draw();
            }
            ("text-area", "pointerdown") => {
                if get(props, "button") != Some("2") {
                    return false;
                }
                self.page(|page| draw::popup(self, props, page));
            }
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("chip-place", "press") => self.toggle(&What::Place(self.filter.place)),
            ("chip-license", "press") => {
                if let Some(license) = self.filter.license.clone() {
                    self.toggle(&What::License(license));
                }
            }
            ("chip-holder", "press") => {
                if let Some(holder) = self.filter.holder.clone() {
                    self.toggle(&What::Holder(holder));
                }
            }
            _ => match (id.split_once('-'), kind) {
                (Some(("do" | "page" | "tb" | "menu" | "pop", name)), "press" | "activate") => {
                    return self.act(name, seat);
                }
                (Some(("find", _)), "input" | "change") if id == self.field() => {
                    if value != self.filter.text {
                        value.clone_into(&mut self.filter.text);
                        self.filtered();
                    }
                    if has(props, "entered") {
                        self.pane = Pane::List;
                        self.draw();
                        self.page(|page| page.focus("list", seat));
                    }
                }
                (Some(("over", "bar")), "change") => {
                    // Nothing, if the chosen one was pressed again
                    let kind = spdx::Kind::from_key(value).or(match &self.filter.license {
                        Some(License::Kind(kind)) => Some(*kind),
                        _ => None,
                    });
                    if let Some(kind) = kind {
                        self.toggle(&What::License(License::Kind(kind)));
                    }
                }
                (Some(("kind", key)), "pointerdown") => {
                    if let Some(kind) = spdx::Kind::from_key(key) {
                        self.toggle(&What::License(License::Kind(kind)));
                    }
                }
                (Some(("top", i)), "pointerdown") => {
                    let holder = i
                        .parse()
                        .ok()
                        .and_then(|i: usize| self.counts.holders.get(i));
                    if let Some(key) = holder.map(|(key, _)| key.clone()) {
                        self.toggle(&What::Holder(key));
                    }
                }
                (Some(("by", i)), "press") => {
                    let package = self.package();
                    let holder = i.parse().ok().and_then(|i: usize| package?.holders.get(i));
                    if let Some(key) = holder.map(|name| holders::key(name)) {
                        self.toggle(&What::Holder(key));
                    }
                }
                _ => return false,
            },
        }
        true
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) {
            return self.act(name, seat);
        }
        match get(props, "key").unwrap_or_default() {
            "Escape" if !self.filter.text.is_empty() => {
                self.clear_search();
                self.filtered();
            }
            "Escape" => return self.act("back", seat) || self.act("clear", seat),
            _ => return false,
        }
        true
    }

    /// What an `application` object says. A patch only has what is new.
    fn learn(&mut self, id: &str, props: &[Prop]) {
        let info = self.apps.entry(id.to_owned()).or_default();
        let old = info.clone();
        for (name, field) in [
            ("name", &mut info.name),
            ("comment", &mut info.comment),
            ("app-id", &mut info.app_id),
        ] {
            if let Some(value) = get(props, name) {
                value.clone_into(field);
            }
        }
        let is_shown = self.about.is_some() && self.about.as_ref() == Some(&info.app_id);
        if is_shown && *info != old {
            self.draw();
        }
    }

    /// Returns whether to go on.
    fn command(&mut self, command: Command) -> bool {
        if byo_kit::formats::is_new(std::slice::from_ref(&command)) {
            self.draw();
        }
        match command {
            Command::Response { props, .. } => {
                if let Some(error) = get(&props, "error") {
                    self.note(tr!("Couldn’t open the item"), error);
                }
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let id = targets.first().map(|t| t.to_string()).unwrap_or_default();
                let answer = match kind.as_str() {
                    "paste" => self.paste(&id, &props),
                    _ => vec![val("error", "unhandled")],
                };
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let handled = self.event(kind.as_str(), &id, &props);
                let handled = [val("handled", handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
                let is_quit = kind.as_str() == "quit" && id == "main";
                return !is_quit && (self.is_open || self.about.is_some());
            }
            Command::Upsert { kind, id, props } => match &*kind {
                "opener" => {
                    self.opener = Some(id.to_string());
                    self.draw();
                }
                "application" => self.learn(&id, &props),
                "clipboard" => {
                    let is_other = |c: &Copied| {
                        id.rsplit(':').next() != Some(&*c.id)
                            && get(&props, "seat") == Some(&*c.seat)
                            && !has(&props, "primary")
                    };
                    if self.copied.as_ref().is_some_and(is_other) {
                        self.uncopy();
                        self.draw();
                    }
                }
                _ => {}
            },
            Command::Patch { kind, id, props } if kind == "application" => {
                self.learn(&id, &props);
            }
            Command::Destroy { kind, .. } if kind == "opener" => {
                self.opener = None;
                self.draw();
            }
            Command::Destroy { kind, id } if kind == "application" => {
                self.apps.remove(&*id);
            }
            _ => {}
        }
        true
    }

    /// Returns whether to go on.
    fn message(&mut self, message: Message) -> bool {
        match message {
            Message::Commands(commands) => return commands.into_iter().all(|c| self.command(c)),
            Message::Shipped(None) => {
                self.own = Own::Missing;
                self.draw();
            }
            Message::Shipped(Some(all)) => {
                self.own = Own::There;
                self.catalog.replace_shipped(*all);
                self.refresh();
                self.show_text();
                self.draw();
                if let Some(app) = self.waiting.take() {
                    self.show_credits(&app, "");
                }
            }
            Message::Installed(packages) => {
                self.catalog.add(packages);
                self.refresh();
            }
            Message::Looked => {
                self.has_looked = true;
                self.draw();
            }
            Message::Made(result) => {
                self.page(|page| page.remove("task", "making"));
                match result {
                    Ok(()) => {
                        self.own = Own::Reading;
                        read_shipped(self.sender.clone());
                    }
                    Err(error) => self.own = Own::Failed(error),
                }
                self.draw();
            }
            Message::End => return false,
        }
        true
    }
}

/// Until its window is closed
pub fn run(io: Io, args: Vec<String>) -> i32 {
    let (sender, messages) = mpsc::channel();
    let mut app = App::new(SharedOut::new(io.output), sender.clone());
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Message::Commands(commands)))
        });
        drop(sender.send(Message::End));
    });
    let url = args.first().cloned().unwrap_or_default();
    if !app.open_url(&url, "") {
        app.open("");
    }
    while let Ok(message) = messages.recv() {
        if !app.message(message) {
            break;
        }
    }
    0
}

#[cfg(test)]
mod tests;

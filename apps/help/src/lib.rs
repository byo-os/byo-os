//! Help: our own pages about apps and how things work here, and the manual pages of the system. See `HELP-APP.md`.
//!
//! `pages` reads ours, which are Markdown. `manual` asks `man`, and `man` (the module) makes a page of what that writes. Both
//! become the same `content`, which `web` writes as HTML for the engine of the browser. Without one, `draw` shows it with
//! our own views.

mod content;
mod draw;
mod man;
mod manual;
mod pages;
mod place;
mod search;
mod web;

use std::collections::HashMap;
use std::sync::mpsc::{self, Sender};

use byo::pipes::Io;
use byo::{Command, Prop};
use byo_kit::component::{self, Installer};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::routes;
use byo_kit::{formats, tr, tr_later, tr_now, trc_later, trn};

use content::{Found, Piece};
use draw::Look;
use manual::{Index, Name, PARTS, Source};
use pages::Topic;
use place::{Address, History, Place};
use search::Row;
use web::Paint;

const APP: &str = "org.byo.Help";

/// The `web-view` with the page
const WEB: &str = "web";

const TEXT: &str = "text/plain;charset=utf-8";

/// The page that one sees first
const WELCOME: &str = "welcome";

/// How many pieces of a page are there at first, and how many more each time someone gets close to the end. Some
/// pages have thousands.
const FIRST: usize = 120;
const MORE: usize = 200;

/// The least height of a piece in pixels, to know how many there have to be for a place further down
const LEAST: f64 = 16.0;

/// Those that a list has at first, before it has said what it wants
const RANGE: (usize, usize) = (0, 40);

/// A page that is shown
pub struct Document {
    pub title: String,
    pub note: String,
    /// Empty for the pages of the manual
    pub icon: String,
    pub pieces: Vec<Piece>,
}

/// Elsewhere, the service isn't there, so nobody would say that there is no engine. See `without` in `platforms`.
const HAS_WEB_VIEW: bool = cfg!(any(target_os = "linux", target_os = "macos"));

pub enum Stage {
    Page(Document),
    List(Vec<Row>),
    Loading,
    /// A title, and a sentence
    Nothing(String, String),
    /// `man` has to be installed.
    Install,
}

/// A row in the sidebar
pub enum Side {
    Heading(&'static str),
    /// One of our pages, by its index
    Topic(usize),
    /// A part of the manual, and how many pages it has
    Part(char, usize),
    NoManual,
}

/// Finding something in the page
#[derive(Default)]
pub struct Finder {
    pub text: String,
    /// Where that is, if we have looked for it ourselves
    pub all: Vec<Found>,
    pub at: Option<usize>,
    pub total: usize,
}

/// What an answer is for
enum Asked {
    /// Which character was clicked
    Link,
    /// Where the page starts, or a heading in it, to scroll there. The number is that of the page.
    Start(u64),
    Heading(u64),
    Nothing,
}

/// Something to do in other threads
pub enum Ask {
    /// Which manual pages there are
    Index,
    Read(u64, Source),
}

pub enum News {
    Index(Index),
    About(Vec<(Name, String)>),
    Read(u64, Result<Vec<Piece>, String>),
}

pub struct App {
    out: SharedOut,
    asks: Sender<Ask>,
    opener: Option<String>,
    is_open: bool,
    has_quit: bool,
    width: f64,
    pub topics: Vec<Topic>,
    pub index: Index,
    has_man: bool,
    /// We know which manual pages there are.
    pub is_ready: bool,
    pub installer: Installer,
    pub history: History,
    shown_stage: Stage,
    /// It goes up with each page, so that nothing of one is taken for that of another.
    pub number: u64,
    /// How many pieces of the page are there
    pub shown: usize,
    /// Where to go once the page is there
    heading: String,
    /// The two places that are needed for that: of the page, and the heading in it
    start: Option<f64>,
    target: Option<f64>,
    /// How high the view of the page is, and how high all that is in it so far
    heights: (f64, f64),
    /// A manual page that someone wants before we know which there are
    wanted: Option<String>,
    /// What to search for, and what was found
    pub text: String,
    pub is_searching: bool,
    results: Stage,
    pub finder: Option<Finder>,
    pub range: (usize, usize),
    /// Whether that is all there is space for
    pub is_in_page: bool,
    asked: HashMap<u64, Asked>,
    seq: u64,
    copied: String,
    /// Whether pages are shown by the engine of the browser, as long as nothing says that there is none, see [`HAS_WEB_VIEW`]
    pub has_engine: bool,
    /// The page as it is shown there, which one that is, and whether it was scrolled when it was written again
    pub html: String,
    html_of: u64,
    goes_back: bool,
    pub paint: Paint,
    look: Look,
}

impl App {
    fn new(out: SharedOut, asks: Sender<Ask>, topics: Vec<Topic>, has_man: bool) -> Self {
        formats::observe(&out);
        out.batch(|em| {
            em.observe_many(&["opener", "skin", "theme"])?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let mut installer = Installer::new(&manual::COMPONENT, APP);
        installer.can_copy = true;
        Self {
            out,
            asks,
            opener: None,
            is_open: false,
            has_quit: false,
            // As large as the window is at first
            width: 940.0,
            topics,
            index: Index::default(),
            has_man,
            is_ready: false,
            installer,
            history: History::default(),
            shown_stage: Stage::Loading,
            number: 1,
            shown: FIRST,
            heading: String::new(),
            start: None,
            target: None,
            heights: (0.0, f64::MAX),
            wanted: None,
            text: String::new(),
            is_searching: false,
            results: Stage::Loading,
            finder: None,
            range: RANGE,
            is_in_page: false,
            asked: HashMap::new(),
            seq: 0,
            copied: String::new(),
            has_engine: HAS_WEB_VIEW,
            html: String::new(),
            html_of: 0,
            goes_back: false,
            paint: Paint::default(),
            look: Look::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn ask(&mut self, kind: &str, target: &str, props: &[Prop], what: Asked) {
        self.seq += 1;
        let seq = self.seq;
        self.asked.insert(seq, what);
        self.out.batch(|em| em.request(kind, seq, target, props));
    }

    fn open(&mut self) {
        self.is_open = true;
        self.look = Look::default();
        self.page(draw::window);
        self.draw();
    }

    /// Begin with an address, or else with the first page.
    fn start(&mut self, address: &str) {
        self.open();
        if !self.open_address(address, "") {
            self.open_address("help:welcome", "");
            // People choose first, if there is only space for one of the two.
            self.is_in_page = false;
            self.draw();
        }
    }

    fn close(&mut self) {
        self.is_open = false;
        self.page(|page| {
            page.remove("menu", "menus");
            page.remove("app-window", "w");
        });
    }

    /// Whether to go on. What is being installed doesn't need a window.
    fn is_needed(&self) -> bool {
        !self.has_quit && (self.is_open || self.installer.is_running())
    }

    fn draw(&mut self) {
        if !self.is_open {
            return;
        }
        self.write_page();
        let mut look = std::mem::take(&mut self.look);
        self.page(|page| draw::all(&mut look, self, page));
        self.look = look;
        if std::mem::take(&mut self.goes_back) && self.document().is_some() {
            self.scroll(self.history.here().map_or(0.0, |v| v.at));
            self.find_in_engine();
        }
    }

    /// Write the page for the engine again, if it is another one or looks different. It begins at its top then, so it has to
    /// go back to where someone was.
    fn write_page(&mut self) {
        let Stage::Page(document) = &self.shown_stage else {
            return self.html.clear();
        };
        if !self.has_engine {
            return;
        }
        let html = web::write(self, document);
        if html != self.html {
            let is_same = std::mem::replace(&mut self.html_of, self.number) == self.number;
            self.html = html;
            self.goes_back = is_same;
        }
    }

    // -- What there is ------------------------------------------------------------

    pub fn is_narrow(&self) -> bool {
        self.width < draw::NARROW
    }

    pub fn stage(&self) -> &Stage {
        match self.is_searching {
            true => &self.results,
            false => &self.shown_stage,
        }
    }

    pub fn document(&self) -> Option<&Document> {
        match self.stage() {
            Stage::Page(document) => Some(document),
            _ => None,
        }
    }

    /// The list for what is shown. It is another one if that is something else.
    pub fn list(&self) -> String {
        match self.is_searching {
            true => "rows-found".to_owned(),
            false => format!("rows-{}", self.number),
        }
    }

    fn rows(&self) -> &[Row] {
        match self.stage() {
            Stage::List(rows) => rows,
            _ => &[],
        }
    }

    pub fn can_retry(&self) -> bool {
        let here = self.history.here().map(|v| &v.place);
        matches!(here, Some(Place::Page(_) | Place::File(_)))
    }

    /// What is in the toolbar: a title, and something smaller below it
    pub fn title(&self) -> (String, String) {
        if self.is_searching {
            let note = trn!("{count} result", "{count} results", self.rows().len());
            return (tr!("Search Results").to_owned(), note);
        }
        match self.history.here().map(|v| &v.place) {
            Some(Place::Topic(name)) => {
                let topic = self.topic(name);
                let title = topic.map_or(tr!("Help"), |t| t.title.as_str());
                (title.to_owned(), String::new())
            }
            Some(Place::Part(part)) => {
                let part = PARTS.iter().find(|(p, ..)| p == part);
                let title = part.map_or(tr!("Manual Pages"), |(_, title, _)| tr_now!(title));
                (
                    title.to_owned(),
                    trn!("{count} page", "{count} pages", self.rows().len()),
                )
            }
            Some(Place::Page(name)) => {
                let part = PARTS.iter().find(|(p, ..)| name.section.starts_with(*p));
                let note = part.map_or("", |(_, title, _)| tr_now!(title));
                (name.show(), note.to_owned())
            }
            Some(Place::File(path)) => {
                let name = path.file_name().unwrap_or_default();
                (name.to_string_lossy().into_owned(), String::new())
            }
            Some(Place::NoManual) => (tr!("Manual Pages").to_owned(), String::new()),
            Some(Place::Nothing) | None => (tr!("Help").to_owned(), String::new()),
        }
    }

    pub fn side(&self) -> Vec<Side> {
        let mut rows = Vec::new();
        let topics = |is_app: bool| {
            let topics = self.topics.iter().enumerate();
            let topics = topics.filter(move |(_, t)| t.app.is_empty() != is_app);
            topics.map(|(i, _)| Side::Topic(i))
        };
        for (heading, is_app) in [(tr_later!("Basics"), false), (tr_later!("Apps"), true)] {
            let mut topics = topics(is_app).peekable();
            if topics.peek().is_some() {
                rows.push(Side::Heading(heading));
                rows.extend(topics);
            }
        }
        let parts = PARTS
            .iter()
            .map(|(part, ..)| (*part, self.index.part(*part).count()));
        let parts: Vec<_> = parts.filter(|(_, count)| *count > 0).collect();
        if !self.has_man {
            rows.extend([Side::Heading(trc_later!("book", "Manual")), Side::NoManual]);
        } else if !parts.is_empty() {
            rows.push(Side::Heading(trc_later!("book", "Manual")));
            rows.extend(
                parts
                    .into_iter()
                    .map(|(part, count)| Side::Part(part, count)),
            );
        }
        rows
    }

    /// One of our pages, by its name or that of the app
    fn topic(&self, name: &str) -> Option<&Topic> {
        let by_name = self
            .topics
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(name));
        by_name.or_else(|| {
            let mut topics = self.topics.iter();
            topics.find(|t| !t.app.is_empty() && t.app.eq_ignore_ascii_case(name))
        })
    }

    /// Whether something would happen if someone clicks a link. Until we know which manual pages there are, those aren't
    /// links yet.
    pub fn can_open(&self, address: &str) -> bool {
        match place::address(address) {
            Some(Address::Help(name, _)) => self.topic(&name).is_some(),
            Some(Address::Manual(name)) => self.index.find(&name).is_some(),
            Some(Address::Other(_)) => true,
            // Pages have no reason to show other files.
            Some(Address::File(_)) | None => false,
        }
    }

    // -- Going somewhere ----------------------------------------------------------

    fn go(&mut self, place: Place, heading: &str) {
        self.wanted = None;
        self.is_searching = false;
        self.is_in_page = true;
        // It may only be another heading of the same page.
        let is_here = self.history.here().is_some_and(|v| v.place == place);
        if is_here && matches!(self.shown_stage, Stage::Page(_)) {
            heading.clone_into(&mut self.heading);
            self.draw();
            if heading.is_empty() {
                self.scroll(0.0);
            } else {
                self.go_to_heading();
            }
            return;
        }
        if !is_here {
            self.history.go(place);
        }
        self.load(heading);
    }

    /// Show the page that someone is at now.
    fn load(&mut self, heading: &str) {
        self.number += 1;
        self.shown = FIRST;
        self.heights = (0.0, f64::MAX);
        self.range = RANGE;
        self.finder = None;
        heading.clone_into(&mut self.heading);
        let Some(visit) = self.history.here().cloned() else {
            return self.draw();
        };
        self.shown_stage = match visit.place {
            Place::Topic(name) => match self.topic(&name) {
                Some(topic) => Stage::Page(Document {
                    title: topic.title.clone(),
                    note: String::new(),
                    icon: topic.icon.clone(),
                    pieces: topic.pieces.clone(),
                }),
                None => nothing(),
            },
            Place::Nothing => nothing(),
            Place::NoManual => Stage::Install,
            Place::Part(part) => Stage::List(search::part(&self.index, part)),
            Place::Page(name) => self.read(Source::Page(name)),
            Place::File(path) => self.read(Source::File(path)),
        };
        self.arrive();
    }

    fn read(&self, source: Source) -> Stage {
        let _ = self.asks.send(Ask::Read(self.number, source));
        Stage::Loading
    }

    /// Show what is there now, at the place where it should be.
    fn arrive(&mut self) {
        let at = self.history.here().map_or(0.0, |v| v.at);
        if at > 0.0 {
            self.shown = self.shown.max(FIRST + (at / LEAST) as usize);
        }
        self.draw();
        if self.document().is_none() {
            return;
        }
        if !self.heading.is_empty() {
            self.go_to_heading();
        } else if at > 0.0 {
            self.scroll(at);
        }
    }

    fn scroll(&self, to: f64) {
        let place = match self.has_engine {
            true => WEB.to_owned(),
            false => format!("page-{}-scroll", self.number),
        };
        self.page(|page| page.message("scroll-to", &place, &[val("y", format!("{to:.0}"))]));
    }

    /// Scroll to what `heading` says: the index of a piece, or an address as in `#new-folder`.
    fn go_to_heading(&mut self) {
        let wanted = std::mem::take(&mut self.heading);
        let Some(document) = self.document() else {
            return;
        };
        let index = wanted.parse::<usize>().ok();
        let mut pieces = document.pieces.iter();
        let is_it = |p: &Piece| {
            let heading = p.heading();
            heading.is_some_and(|(_, text)| content::anchor(text) == content::anchor(&wanted))
        };
        let index = index.or_else(|| pieces.position(is_it));
        let Some(index) = index else {
            return;
        };
        if self.has_engine {
            let to = [val("to", web::id(index))];
            return self.page(|page| page.message("scroll-to", WEB, &to));
        }
        self.show_until(index);
        (self.start, self.target) = (None, None);
        let number = self.number;
        let start = format!("page-{number}-width");
        self.ask("measure", &start, &[], Asked::Start(number));
        let target = format!("piece-{number}-{index}");
        self.ask("measure", &target, &[], Asked::Heading(number));
    }

    /// Have at least the pieces up to this one, and a few more, so that it can be at the top.
    fn show_until(&mut self, index: usize) {
        let count = self.document().map_or(0, |d| d.pieces.len());
        let wanted = (index + FIRST).min(count);
        if self.shown < wanted {
            self.shown = wanted;
            self.draw();
        }
    }

    /// What someone has opened by its path isn't in it, as that is only a place on this computer.
    fn route(&self) -> String {
        match self.history.here().map(|v| &v.place) {
            Some(Place::Topic(name)) if name != WELCOME => routes::of(["topics", name]),
            Some(Place::Part(part)) => routes::of(["manual", &part.to_string()]),
            Some(Place::Page(name)) => routes::of(["manual", &name.section, &name.name]),
            _ => "/".to_owned(),
        }
    }

    /// Go to a route that anyone can have written, maybe with a heading. Returns whether there is such a place.
    fn go_to(&mut self, route: &str) -> bool {
        let (path, heading) = route.split_once('#').unwrap_or((route, ""));
        let Some(parts) = routes::parts(path) else {
            return false;
        };
        let parts: Vec<_> = parts.iter().map(String::as_str).collect();
        let topic = |name: &str| Some(Place::Topic(self.topic(name)?.name.clone()));
        let place = match parts.as_slice() {
            [] => topic(WELCOME),
            ["topics", name] => topic(name),
            ["manual", ..] if !self.has_man => None,
            ["manual", part] => {
                let part = PARTS.iter().find(|(p, ..)| part.chars().eq([*p]));
                part.map(|(part, ..)| Place::Part(*part))
            }
            ["manual", section, name] if !self.is_ready => {
                self.wanted = Some(Name::new(name, section).show());
                return true;
            }
            ["manual", section, name] => {
                let wanted = Name::new(name, section);
                let is_there = self.index.iter().any(|(page, _)| *page == wanted);
                is_there.then_some(Place::Page(wanted))
            }
            _ => None,
        };
        if let Some(place) = place {
            self.go(place, &byo_kit::uri::decode(heading));
            return true;
        }
        false
    }

    fn step(&mut self, step: isize) {
        // Results aren't in the history, but one can go back from them.
        if self.is_searching {
            self.is_searching = false;
            return self.arrive();
        }
        if self.history.can_go(step) {
            self.history.step(step);
            self.is_in_page = true;
            self.load("");
        }
    }

    /// Go to an address, or have others open it. Returns whether we know what it is.
    fn open_address(&mut self, text: &str, seat: &str) -> bool {
        let Some(address) = place::address(text) else {
            return false;
        };
        match address {
            Address::Help(name, heading) => {
                let name = if name.is_empty() {
                    WELCOME
                } else {
                    name.as_str()
                };
                let place = self.topic(name).map(|t| Place::Topic(t.name.clone()));
                self.go(place.unwrap_or(Place::Nothing), &heading);
            }
            Address::Manual(_) if !self.has_man => self.go(Place::NoManual, ""),
            Address::Manual(name) if !self.is_ready => self.wanted = Some(name),
            Address::Manual(name) => {
                let place = self.index.find(&name).map(Place::Page);
                self.go(place.unwrap_or(Place::Nothing), "");
            }
            Address::File(path) => self.go(Place::File(path), ""),
            Address::Other(url) => {
                if let Some(opener) = self.opener.clone() {
                    let props = [val("url", url), val("seat", seat)];
                    self.ask("open", &opener, &props, Asked::Nothing);
                }
            }
        }
        true
    }

    fn search(&mut self) {
        self.is_searching = !self.text.trim().is_empty();
        self.range = RANGE;
        if self.is_searching {
            let rows = search::search(&self.topics, &self.index, &self.text);
            self.results = Stage::List(rows);
            self.finder = None;
            self.draw();
            // It is the same list, with other things in it.
            if !self.rows().is_empty() {
                self.page(|page| {
                    page.message("select", "rows-found", &[val("selected", "")]);
                    page.message("reveal", "rows-found", &[val("index", "0")]);
                });
            }
        } else {
            self.arrive();
        }
    }

    // -- In the page --------------------------------------------------------------

    fn find(&mut self) {
        let Stage::Page(document) = &self.shown_stage else {
            return;
        };
        let Some(finder) = &mut self.finder else {
            return;
        };
        if self.has_engine {
            (finder.at, finder.total) = (None, 0);
            self.find_in_engine();
            return self.draw();
        }
        finder.all = content::find(&document.pieces, &finder.text);
        finder.total = finder.all.len();
        finder.at = (!finder.all.is_empty()).then_some(0);
        self.reveal();
    }

    /// The engine says how often there is such a text with `!found`.
    fn find_in_engine(&self) {
        let Some(finder) = self.finder.as_ref().filter(|_| self.has_engine) else {
            return;
        };
        self.page(|page| match finder.text.trim() {
            "" => page.message("find-end", WEB, &[]),
            _ => page.message("find", WEB, &[val("text", &*finder.text)]),
        });
    }

    /// Go to the next place where it was found, or the one before.
    fn find_by(&mut self, step: isize) {
        if self.has_engine {
            let is_there = self.finder.as_ref().is_some_and(|f| f.total > 0);
            let way = if step > 0 { "next" } else { "previous" };
            if is_there {
                self.page(|page| page.message(way, WEB, &[]));
            }
            return;
        }
        if let Some(finder) = &mut self.finder
            && let Some(at) = finder.at
        {
            let count = finder.all.len() as isize;
            finder.at = Some((at as isize + step).rem_euclid(count) as usize);
        }
        self.reveal();
    }

    fn reveal(&mut self) {
        let found = self.finder.as_ref().and_then(|f| f.all.get(f.at?).cloned());
        if let Some(found) = &found {
            self.show_until(found.piece);
        }
        self.draw();
        if let Some(found) = found {
            let text = format!("text-{}-{}-{}", self.number, found.piece, found.text);
            let index = [val("index", found.range.start.to_string())];
            self.page(|page| page.message("reveal", &text, &index));
        }
    }

    fn copy(&mut self, seat: &str) {
        let Some(document) = self.document() else {
            return;
        };
        self.copied = format!("{}\n\n{}", document.title, content::plain(&document.pieces));
        self.put_copied(seat);
    }

    fn put_copied(&self, seat: &str) {
        let props = [
            val("seat", seat),
            val("types", format!("{TEXT},text/plain")),
        ];
        self.page(|page| page.put("clipboard", "copied", &props));
    }

    fn paste(&self, seq: u64, kinds: &str) {
        let answer = match byo::mime::choose(&[TEXT, "text/plain"], kinds) {
            Some(kind) => vec![val("type", kind), val("text", &*self.copied)],
            None => vec![val("error", "no-such-type")],
        };
        self.out.batch(|em| em.response("paste", seq, &answer));
    }

    // -- What happens -------------------------------------------------------------

    /// Something from the menu, the toolbar or a key. Returns whether there is such a thing.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        match name {
            "close" => self.close(),
            "previous" => self.step(-1),
            "next" => self.step(1),
            "home" => drop(self.open_address("help:welcome", seat)),
            "topics" => {
                self.is_in_page = false;
                self.draw();
                self.page(|page| page.focus("topics", seat));
            }
            "search" => {
                self.is_in_page = false;
                self.draw();
                self.page(|page| page.focus("search", seat));
            }
            // Without a page, it is about finding one.
            "find" if self.document().is_none() => return self.act("search", seat),
            "find" => {
                self.finder.get_or_insert_default();
                self.draw();
                self.page(|page| page.focus("find", seat));
            }
            "find-next" => self.find_by(1),
            "find-previous" => self.find_by(-1),
            "find-end" => {
                self.finder = None;
                self.draw();
                if self.has_engine && self.document().is_some() {
                    self.page(|page| page.message("find-end", WEB, &[]));
                }
                self.page(|page| page.focus(self.reading(), seat));
            }
            "copy-page" => self.copy(seat),
            "toolbar" => {
                let props = [val("seat", seat)];
                self.page(|page| page.message("customize", "bar", &props));
            }
            "again" if matches!(self.stage(), Stage::Install) => {
                self.installer.look_again();
                self.look_for_man();
            }
            "again" => self.load(""),
            "copy-command" => {
                self.copied = self.installer.command().unwrap_or_default();
                self.put_copied(seat);
            }
            name if self.installer.act(name, &self.out) => self.draw(),
            _ => return false,
        }
        true
    }

    /// What has the focus while someone reads, so that keys scroll
    fn reading(&self) -> &'static str {
        match self.has_engine && self.document().is_some() {
            true => WEB,
            false => "body",
        }
    }

    /// The engine says something about the page.
    fn web_event(&mut self, kind: &str, props: &[Prop], seat: &str) -> bool {
        match kind {
            // We can show it ourselves, without selecting.
            "state" if get(props, "error").is_some() && self.has_engine => {
                let had_finder = self.finder.is_some();
                self.has_engine = false;
                self.arrive();
                if had_finder {
                    self.find();
                }
            }
            "state" => {}
            "scroll" => {
                if let Some(at) = number(props, "scroll-y") {
                    self.history.note(at);
                }
            }
            "link" => {
                let url = get(props, "url").unwrap_or_default().to_owned();
                if self.can_open(&url) {
                    self.open_address(&url, seat);
                }
            }
            "found" => {
                if let Some(finder) = &mut self.finder {
                    let count = |name| number(props, name).map(|n| n.max(0.0) as usize);
                    finder.total = count("total").unwrap_or(0);
                    finder.at = count("at").filter(|at| *at < finder.total);
                    self.draw();
                }
            }
            "key" => return self.key(props, seat),
            _ => return false,
        }
        true
    }

    /// Someone has installed `man`, or says so.
    fn look_for_man(&mut self) {
        self.has_man = manual::is_there();
        if self.has_man {
            let _ = self.asks.send(Ask::Index);
        }
        self.draw();
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) {
            return self.act(name, seat);
        }
        if get(props, "key") != Some("Escape") {
            return false;
        }
        if self.finder.is_some() {
            return self.act("find-end", seat);
        }
        if self.is_searching {
            self.text.clear();
            self.search();
            return true;
        }
        self.is_narrow() && self.is_in_page && self.act("topics", seat)
    }

    fn open_row(&mut self, index: usize) {
        if let Some(row) = self.rows().get(index) {
            let place = row.place.clone();
            self.go(place, "");
        }
    }

    /// Someone chose a row in the sidebar.
    fn choose(&mut self, index: usize) {
        let place = match self.side().get(index) {
            Some(Side::Topic(at)) => Place::Topic(self.topics[*at].name.clone()),
            Some(Side::Part(part, _)) => Place::Part(*part),
            Some(Side::NoManual) => Place::NoManual,
            Some(Side::Heading(_)) | None => return,
        };
        self.go(place, "");
    }

    /// How far the page is scrolled, and how much there is of it
    fn scrolled(&mut self, kind: &str, id: &str, props: &[Prop]) {
        if id != format!("page-{}-scroll", self.number) {
            return;
        }
        let side = |name| number(props, name);
        if kind == "scroll" {
            self.history.note(side("scroll-y").unwrap_or(0.0));
        }
        if let (Some(height), Some(all)) = (side("height"), side("content-height")) {
            self.heights = (height, all);
        }
        let at = self.history.here().map_or(0.0, |v| v.at);
        let (height, all) = self.heights;
        let count = self.document().map_or(0, |d| d.pieces.len());
        if self.shown < count && at + 3.0 * height > all {
            self.shown = (self.shown + MORE).min(count);
            self.draw();
        }
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        let side = |name| number(props, name).unwrap_or(0.0);
        if self.installer.event(kind, id, &self.out) {
            self.draw();
            return true;
        }
        match (id, kind) {
            ("main", "open") => {
                let path = get(props, "paths").and_then(|p| p.lines().next());
                let address = path.or(get(props, "url")).unwrap_or_default();
                if !self.is_open {
                    self.open();
                }
                self.open_address(address, seat);
                let seat = [val("seat", seat)];
                self.page(|page| page.message("activate", "w", &seat));
            }
            ("main", "quit") => self.has_quit = true,
            ("main", "activate") if !self.is_open => self.open(),
            ("main", _) => return false,
            ("w", "close") => self.close(),
            ("w", "configure") => {
                byo_kit::device::configured("w", props);
                self.page(|page| page.resize("w", props));
            }
            ("w", "activate") => {
                let place = match self.is_narrow() && self.is_in_page {
                    true => self.reading(),
                    // On a phone, that would bring up the keyboard, and hide half of the topics.
                    false if byo_kit::device::is_phone("w") => "topics",
                    false => "search",
                };
                self.page(|page| page.focus(place, seat));
            }
            (WEB, _) => return self.web_event(kind, props, seat),
            ("body", "keydown") => return self.key(props, seat),
            ("split", "navigate") => return self.go_to(get(props, "route").unwrap_or_default()),
            ("split", "back") => return self.act("topics", seat),
            ("body", "resize") => {
                self.width = side("width");
                self.draw();
            }
            ("search", "input") => {
                value.clone_into(&mut self.text);
                self.search();
            }
            // The results again, after one of them was opened
            ("search", "change") if has(props, "entered") => {
                self.is_in_page = true;
                self.search();
                if !self.rows().is_empty() {
                    self.page(|page| page.focus("rows-found", seat));
                }
            }
            ("find", "input") => {
                if let Some(finder) = &mut self.finder {
                    value.clone_into(&mut finder.text);
                }
                self.find();
            }
            ("find", "change") if has(props, "entered") => self.find_by(1),
            ("contents", "change") => {
                value.clone_into(&mut self.heading);
                self.page(|page| page.patch("select", "contents", &[val("value", "")]));
                self.go_to_heading();
            }
            ("topics", "select" | "open") => {
                if let Some(at) = number(props, "current").or_else(|| number(props, "index")) {
                    self.choose(at as usize);
                }
            }
            ("topics" | "search" | "find", _) => {}
            (_, "scroll" | "resize") => self.scrolled(kind, id, props),
            _ => match (id.split_once('-'), kind) {
                (Some(("do" | "menu", name)), "press" | "activate") => {
                    return self.act(name, seat);
                }
                (Some(("open", index)), "click") => {
                    self.open_row(index.parse().unwrap_or(usize::MAX));
                }
                (Some(("prose", _)), "click") => {
                    let point = ["client-x", "client-y"];
                    let point = point.map(|n| val(n, get(props, n).unwrap_or("0")));
                    self.ask("text-hit", id, &point, Asked::Link);
                }
                // It may be about one that is gone.
                (Some(("rows", _)), _) if id != self.list() => {}
                (Some(("rows", _)), "range") => {
                    self.range = (side("first") as usize, side("last") as usize + 1);
                    self.draw();
                }
                (Some(("rows", _)), "open") => self.open_row(side("index") as usize),
                (Some(("rows", _)), "select") => {}
                _ => return false,
            },
        }
        true
    }

    /// The address at a character of a text such as `text-3-12-0`
    fn link_at(&self, text: &str, index: f64) -> Option<String> {
        let text = text.rsplit(':').next()?;
        let mut parts = text.strip_prefix("text-")?.split('-');
        let mut next = || parts.next()?.parse::<usize>().ok();
        let (page, piece, text) = (next()?, next()?, next()?);
        if page as u64 != self.number {
            return None;
        }
        let piece = self.document()?.pieces.get(piece)?;
        let texts = piece.texts();
        let mut links = texts.get(text)?.links.iter();
        let found = links.find(|(r, _)| index >= r.start as f64 && index <= r.end as f64);
        found.map(|(_, address)| address.clone())
    }

    fn responded(&mut self, seq: u64, props: &[Prop]) {
        let page = match self.asked.remove(&seq) {
            Some(Asked::Link) => {
                let target = get(props, "target").unwrap_or_default();
                let link = self.link_at(target, number(props, "index").unwrap_or(-1.0));
                if let Some(address) = link.filter(|a| self.can_open(a)) {
                    self.open_address(&address, "");
                }
                return;
            }
            Some(Asked::Start(page)) => {
                self.start = number(props, "y");
                page
            }
            Some(Asked::Heading(page)) => {
                self.target = number(props, "y");
                page
            }
            Some(Asked::Nothing) | None => return,
        };
        if page == self.number
            && let (Some(start), Some(target)) = (self.start, self.target)
        {
            (self.start, self.target) = (None, None);
            self.scroll(target - start);
        }
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Request {
                kind, seq, props, ..
            } if kind.as_str() == "paste" => {
                self.paste(seq, get(&props, "type").unwrap_or("*/*"));
            }
            Command::Request { kind, seq, .. } => {
                let error = [val("error", "unhandled")];
                self.out.batch(|em| em.response(kind.as_str(), seq, &error));
            }
            Command::Response { seq, props, .. } => self.responded(seq, &props),
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let handled = self.event(kind.as_str(), &id, &props);
                let handled = [val("handled", handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
            }
            Command::Upsert { kind, id, .. } if kind == "opener" => {
                self.opener = Some(id.to_string());
            }
            Command::Destroy { kind, .. } if kind == "opener" => self.opener = None,
            Command::Upsert { kind, props, .. } if matches!(&*kind, "skin" | "theme") => {
                if self.paint.learn(&kind, &props) {
                    self.draw();
                }
            }
            Command::Upsert { kind, .. } | Command::Patch { kind, .. }
                if kind == formats::OBSERVED =>
            {
                self.draw();
            }
            _ => {}
        }
    }

    fn learn(&mut self, news: News) {
        match news {
            News::Index(index) => {
                self.index = index;
                self.is_ready = true;
                if let Some(name) = self.wanted.take() {
                    self.open_address(
                        &format!("man:{}", byo_kit::uri::encode(name.as_bytes())),
                        "",
                    );
                } else if let Some(Place::NoManual) = self.history.here().map(|v| &v.place) {
                    self.go(Place::Part('1'), "");
                } else {
                    self.refresh();
                }
            }
            News::About(all) => {
                if self.index.describe(all) {
                    self.refresh();
                }
            }
            News::Read(number, _) if number != self.number => {}
            News::Read(_, Ok(pieces)) => {
                let (title, note) = match self.history.here().map(|v| &v.place) {
                    Some(Place::Page(name)) => (name.show(), self.index.about(name).to_owned()),
                    _ => (self.title().0, String::new()),
                };
                self.shown_stage = Stage::Page(Document {
                    title,
                    note,
                    icon: String::new(),
                    pieces,
                });
                self.arrive();
            }
            News::Read(_, Err(error)) => {
                tracing::warn!("can't read a page: {error}");
                let title = tr!("“{name}” couldn’t be opened", name = self.title().0);
                self.shown_stage =
                    Stage::Nothing(title, tr!("The page may be missing or damaged.").into());
                self.draw();
            }
        }
    }

    /// We know more about the manual now, which the lists may show.
    fn refresh(&mut self) {
        if let Some(Place::Part(part)) = self.history.here().map(|v| &v.place) {
            self.shown_stage = Stage::List(search::part(&self.index, *part));
        }
        if self.is_searching {
            let rows = search::search(&self.topics, &self.index, &self.text);
            self.results = Stage::List(rows);
        }
        self.draw();
    }

    fn heard(&mut self, news: component::News) {
        match self.installer.hear(news, &self.out) {
            component::Heard::Nothing => {}
            component::Heard::Changed => self.draw(),
            component::Heard::Installed => self.look_for_man(),
        }
    }
}

fn nothing() -> Stage {
    let note = tr!("Choose a topic from the sidebar, or search for one.");
    Stage::Nothing(tr!("No Help for This Topic").to_owned(), note.to_owned())
}

enum Input {
    Commands(Vec<Command>),
    News(News),
    Component(component::News),
    End,
}

/// Do what takes a while. Each page is read in a thread of its own, so that one doesn't wait for another.
fn work(ask: Ask, tell: &Sender<Input>) {
    let tell = tell.clone();
    let say = move |news| drop(tell.send(Input::News(news)));
    std::thread::spawn(move || match ask {
        Ask::Index => {
            say(News::Index(manual::list(&manual::folders())));
            say(News::About(manual::about()));
        }
        Ask::Read(number, source) => {
            say(News::Read(
                number,
                manual::read(&source).map(|text| man::read(&text)),
            ));
        }
    });
}

/// Until its window is closed
pub fn run(io: Io, args: Vec<String>) -> i32 {
    let (sender, inputs) = mpsc::channel();
    let (asks, asked) = mpsc::channel();
    let tell = sender.clone();
    std::thread::spawn(move || {
        for ask in asked {
            work(ask, &tell);
        }
    });
    let has_man = manual::is_there();
    if has_man {
        let _ = asks.send(Ask::Index);
    }
    let mut app = App::new(SharedOut::new(io.output), asks, pages::all(), has_man);
    let news = sender.clone();
    app.installer
        .tell(move |said| drop(news.send(Input::Component(said))));
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Input::Commands(commands)))
        });
        let _ = sender.send(Input::End);
    });
    let address = args.first().cloned().unwrap_or_default();
    app.start(&address);
    while let Ok(input) = inputs.recv() {
        match input {
            Input::Commands(commands) => commands.into_iter().for_each(|c| app.command(c)),
            Input::News(news) => app.learn(news),
            Input::Component(news) => app.heard(news),
            Input::End => break,
        }
        if !app.is_needed() {
            break;
        }
    }
    0
}

#[cfg(test)]
mod tests;

//! What this computer has inside, and what runs on it.
//!
//! `gather` asks the computer in a thread, with `linux` or `mac`. Both only read what is given to
//! them, and make sections of labels and values (`model`). This is the window with these.

mod draw;
mod edid;
mod gather;
mod ids;
mod linux;
mod live;
mod mac;
mod model;
mod objects;

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::formats::{self, Since};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::ranges;
use byo_kit::routes;
use byo_kit::share;
use byo_kit::task::Task;
use byo_kit::tr;

use draw::{FIRST, Look};
use gather::{Ask, Machine, News};
use model::{Group, LIVE, Line, SECTIONS, Shown, place_of};
use objects::Screen;

const APP: &str = "org.byo.DeviceInfo";

const TEXT: &str = "text/plain;charset=utf-8";

/// How often what changes is looked at
const PERIOD: Duration = Duration::from_secs(3);

/// How long looking at everything takes before the panel shows it
const SOON: Duration = Duration::from_millis(700);

/// A report that someone wants
struct Report {
    path: PathBuf,
    is_json: bool,
    with_private: bool,
}

pub struct App {
    out: SharedOut,
    asks: Sender<Ask>,
    /// Tells the thread not to ask for the rest.
    stop: Arc<AtomicBool>,
    is_open: bool,
    is_minimized: bool,
    width: f64,
    /// Of what is next to the sidebar, once that is known
    rest: f64,
    /// What the computer has said, by the place of the section
    found: BTreeMap<usize, Vec<Group>>,
    /// What others have said
    tree: ObjectTree,
    screen: Option<Screen>,
    section: &'static str,
    /// Whether that is all there is space for
    is_in_page: bool,
    /// What to search for
    text: String,
    /// The lines that are selected
    selected: String,
    /// Those that the list wants
    range: (usize, usize),
    /// Everything is being asked.
    loading: Option<Task>,
    /// Someone wants it before everything is known.
    report: Option<Report>,
    /// When to look at what changes again, unless that is being done
    next: Option<Instant>,
    copied: String,
    look: Look,
    /// The language that all of it is in
    written: Since,
    /// Some of what was found is in another language.
    is_stale: bool,
}

fn file_name() -> String {
    format!("{}.txt", tr!("Device Info"))
}

impl App {
    fn new(out: SharedOut, asks: Sender<Ask>, stop: Arc<AtomicBool>) -> Self {
        out.batch(|em| {
            em.observe_many(&objects::KINDS)?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        formats::observe(&out);
        Self {
            out,
            written: Since::now(),
            is_stale: false,
            asks,
            stop,
            is_open: false,
            is_minimized: false,
            // As large as the window is at first
            width: 860.0,
            rest: 0.0,
            found: BTreeMap::new(),
            tree: ObjectTree::new(),
            screen: None,
            section: SECTIONS[0].0,
            is_in_page: false,
            text: String::new(),
            selected: String::new(),
            range: FIRST,
            loading: None,
            report: None,
            next: None,
            copied: String::new(),
            look: Look::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn open(&mut self) {
        self.is_open = true;
        self.page(draw::window);
        self.load();
        self.draw();
    }

    fn close(&mut self) {
        self.is_open = false;
        self.stop.store(true, Ordering::Relaxed);
        self.page(|page| {
            page.remove("menu", "menus");
            page.remove("app-window", "w");
        });
    }

    /// Ask for everything.
    fn load(&mut self) {
        if self.loading.is_some() {
            return;
        }
        self.stop.store(false, Ordering::Relaxed);
        self.is_stale = false;
        let props = [
            val("title", tr!("Gathering information about this computer")),
            val("unit", "sections"),
            val("icon", "fd:computer"),
            val("app-id", "byo-device-info"),
            val("can", "cancel"),
        ];
        self.loading = Some(Task::new("loading").with(props).after(SOON));
        let _ = self.asks.send(Ask::Everything);
    }

    fn is_narrow(&self) -> bool {
        self.width < draw::NARROW
    }

    fn is_searching(&self) -> bool {
        !self.text.trim().is_empty()
    }

    /// The list for what is shown. It is another one if that is something else.
    fn list(&self) -> String {
        match self.is_searching() {
            true => "rows-found".to_owned(),
            false => format!("rows-{}", self.section),
        }
    }

    /// Those that have something in them
    fn sections(&self) -> Vec<(&'static str, Vec<Group>)> {
        let sections = SECTIONS.iter().enumerate().map(|(i, (name, ..))| {
            let found = self.found.get(&i).map_or(&[][..], Vec::as_slice);
            let groups = objects::complete(name, &self.tree, self.screen, found);
            (*name, groups)
        });
        sections.filter(|(_, groups)| !groups.is_empty()).collect()
    }

    fn shown(&self, sections: &[(&'static str, Vec<Group>)]) -> Vec<Shown> {
        if self.is_searching() {
            return model::search(sections, &self.text);
        }
        let section = sections.iter().find(|(name, _)| *name == self.section);
        section.map_or(Vec::new(), |(name, groups)| model::show(name, groups))
    }

    fn lines(&self, shown: &[Shown]) -> Vec<Line> {
        model::lines(
            shown,
            draw::fitting(self.width, self.rest, self.is_narrow()),
        )
    }

    fn draw(&mut self) {
        if !self.is_open {
            return;
        }
        let sections = self.sections();
        let shown = self.shown(&sections);
        let lines = self.lines(&shown);
        let mut look = std::mem::take(&mut self.look);
        self.page(|page| draw::all(&mut look, self, &sections, &shown, &lines, page));
        self.look = look;
    }

    /// Something else is shown now.
    fn turn(&mut self) {
        self.selected.clear();
        self.range = FIRST;
        self.next = Some(Instant::now());
    }

    fn route(&self) -> String {
        routes::of([self.section])
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn go_to(&mut self, route: &str) -> bool {
        let section = match routes::parts(route).as_deref() {
            Some([]) => SECTIONS[0].0.to_owned(),
            Some([section]) if place_of(section).is_some() => section.clone(),
            _ => return false,
        };
        self.go(&section);
        true
    }

    fn go(&mut self, section: &str) {
        let Some(at) = place_of(section) else {
            return;
        };
        let before = self.list();
        self.section = SECTIONS[at].0;
        self.text.clear();
        self.is_in_page = true;
        if self.list() != before {
            self.turn();
        }
        self.draw();
    }

    /// The next section, or the one before
    fn go_by(&mut self, step: isize) {
        let sections = self.sections();
        let at = sections.iter().position(|(name, _)| *name == self.section);
        let at = at.unwrap_or(0).saturating_add_signed(step);
        if let Some((name, _)) = sections.get(at) {
            self.go(name);
        }
    }

    /// Go to where a value that was found is.
    fn reveal(&mut self, index: usize, seat: &str) {
        let shown = self.shown(&self.sections());
        let lines = self.lines(&shown);
        let Some(line) = lines.get(index) else {
            return;
        };
        let group = &shown[line.at];
        let row = line.row.map(|i| group.rows[i].0);
        let (section, group) = (group.section, group.group);
        self.go(section);
        let lines = self.lines(&self.shown(&self.sections()));
        let at = lines.iter().position(|l| l.at == group && l.row == row);
        self.selected = at.map_or(String::new(), |i| i.to_string());
        let list = self.list();
        self.page(|page| {
            let at = [val("selected", &*self.selected)];
            page.message("select", &list, &at);
            page.focus(&list, seat);
        });
    }

    fn copy(&mut self, is_all: bool, seat: &str) {
        let shown = self.shown(&self.sections());
        let lines = self.lines(&shown);
        let chosen = match is_all {
            true => Vec::new(),
            false => ranges::read(&self.selected, lines.len()),
        };
        // Without a selection, it is all that is shown.
        let chosen = match chosen.is_empty() {
            true => (0..lines.len()).collect(),
            false => chosen,
        };
        let text = model::copy(&shown, &lines, &chosen);
        if text.is_empty() {
            return;
        }
        self.copied = text;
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

    /// Ask where to put a report.
    fn ask(&self, with_private: bool) {
        let id = if with_private { "ask-all" } else { "ask" };
        let props = [
            val("parent", "w"),
            val("mode", "save"),
            val("title", tr!("Save Report")),
            val("name", file_name()),
            val("filters", format!("{}:*.txt;JSON:*.json", tr!("Text"))),
            val("accept", tr!("Save")),
        ];
        self.page(|page| page.put("file-dialog", id, &props));
    }

    /// The report, without what only concerns the person here
    fn share(&self, seat: &str) {
        let when = jiff::Zoned::now().strftime("%Y-%m-%d %H:%M").to_string();
        let what = vec![
            val("text", model::report_text(&self.sections(), &when, false)),
            val("name", file_name()),
        ];
        self.page(|page| share::ask("share", "w", what, seat, page));
    }

    fn save(&mut self) {
        // It should have everything in it.
        if self.loading.is_some() {
            return;
        }
        let Some(report) = self.report.take() else {
            return;
        };
        let when = jiff::Zoned::now().strftime("%Y-%m-%d %H:%M").to_string();
        let sections = self.sections();
        let text = match report.is_json {
            true => model::report_json(&sections, &when, report.with_private),
            false => model::report_text(&sections, &when, report.with_private),
        };
        if let Err(e) = byo_kit::files::write(&report.path, &text) {
            tracing::error!("can't write {}: {e}", report.path.display());
            let props = [
                val("app", tr!("Device Info")),
                val("app-id", APP),
                val("summary", tr!("Couldn’t save the report")),
                val("body", e.to_string()),
            ];
            self.page(|page| page.put("notification", "not-saved", &props));
        }
    }

    /// Something from the menu, the toolbar or a key. Returns whether there is such a thing.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        match name {
            "save" => self.ask(false),
            "save-all" => self.ask(true),
            "close" => self.close(),
            "share" if self.loading.is_some() => return false,
            "share" => self.share(seat),
            "copy" => self.copy(false, seat),
            "copy-section" => self.copy(true, seat),
            "find" => {
                self.is_in_page = false;
                self.draw();
                self.page(|page| page.focus("find", seat));
            }
            "refresh" => {
                self.load();
                self.draw();
            }
            "toolbar" => {
                let props = [val("seat", seat)];
                self.page(|page| page.message("customize", "bar", &props));
            }
            "previous" => self.go_by(-1),
            "next" => self.go_by(1),
            "back" => {
                self.is_in_page = false;
                self.draw();
                self.page(|page| page.focus("sections", seat));
            }
            _ => return false,
        }
        true
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) {
            return self.act(name, seat);
        }
        if get(props, "key") != Some("Escape") {
            return false;
        }
        if self.is_searching() {
            self.text.clear();
            self.turn();
            self.draw();
        } else if self.is_narrow() && self.is_in_page {
            return self.act("back", seat);
        } else {
            return false;
        }
        true
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let side = |name| number(props, name).unwrap_or(0.0);
        match (id, kind) {
            ("main", "action") => {
                let section = get(props, "name").unwrap_or_default().to_owned();
                self.go(&section);
                let seat = [val("seat", seat)];
                self.page(|page| page.message("activate", "w", &seat));
            }
            ("main", _) => return false,
            ("note", "close") => self.page(|page| page.remove("notification", "note")),
            ("loading", "cancel") => self.stop.store(true, Ordering::Relaxed),
            ("w", "close") => self.close(),
            ("w", "configure") => {
                // Rows have another height there.
                if byo_kit::device::configured("w", props) {
                    self.draw();
                }
                self.is_minimized = has(props, "minimized");
                self.page(|page| page.resize("w", props));
            }
            ("w", "activate") => {
                let list = self.list();
                let place = match self.is_narrow() && self.is_in_page {
                    true => &*list,
                    false => "sections",
                };
                self.page(|page| page.focus(place, seat));
            }
            ("body", "keydown") => return self.key(props, seat),
            ("split", "navigate") => {
                return self.go_to(get(props, "route").unwrap_or_default());
            }
            ("split", "back") => return self.act("back", seat),
            ("body", "resize") => {
                self.width = side("width");
                self.draw();
            }
            ("right", "resize") => {
                self.rest = side("width");
                self.draw();
            }
            ("screen", "resize") => {
                self.screen = Some(Screen {
                    width: side("width"),
                    height: side("height"),
                    scale: number(props, "scale").unwrap_or(1.0),
                });
                self.draw();
            }
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            ("ask" | "ask-all", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", id));
                let path = get(props, "paths").unwrap_or_default().lines().next();
                if let Some(path) = path.map(PathBuf::from) {
                    let kind = path.extension().map(|e| e.to_ascii_lowercase());
                    self.report = Some(Report {
                        is_json: match kind {
                            Some(kind) => kind == "json",
                            None => get(props, "filter") == Some("JSON"),
                        },
                        path,
                        with_private: id == "ask-all",
                    });
                    self.save();
                }
            }
            ("find", "input") => {
                let was_searching = self.is_searching();
                self.text = get(props, "value").unwrap_or_default().to_owned();
                self.selected.clear();
                self.range = FIRST;
                self.draw();
                if was_searching && self.is_searching() {
                    // It is the same list, with other things in it.
                    self.page(|page| {
                        page.message("select", "rows-found", &[val("selected", "")]);
                        page.message("reveal", "rows-found", &[val("index", "0")]);
                    });
                }
            }
            ("find", "change") if has(props, "entered") && self.is_searching() => {
                self.is_in_page = true;
                self.draw();
                self.page(|page| page.focus("rows-found", seat));
            }
            ("sections", "select" | "open") => {
                let at = number(props, "current").or_else(|| number(props, "index"));
                let sections = self.sections();
                let section = at.and_then(|i| sections.get(i as usize));
                if let Some((name, _)) = section {
                    self.go(name);
                }
            }
            ("sections" | "find", _) => {}
            _ => match (id.split_once('-'), kind) {
                (Some(("do" | "menu", name)), "press" | "activate") => {
                    return self.act(name, seat);
                }
                // It may be about one that is gone.
                (Some(("rows", _)), _) if id != self.list() => {}
                (Some(("rows", _)), "range") => {
                    self.range = (side("first") as usize, side("last") as usize + 1);
                    self.draw();
                }
                (Some(("rows", _)), "select") => {
                    self.selected = get(props, "selected").unwrap_or_default().to_owned();
                }
                (Some(("rows", _)), "open") if self.is_searching() => {
                    self.reveal(side("index") as usize, seat);
                }
                _ => return false,
            },
        }
        true
    }

    /// Returns whether to go on.
    fn command(&mut self, command: Command) -> bool {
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
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let handled = self.event(kind.as_str(), &id, &props);
                let handled = [val("handled", handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
                return self.is_open && !(kind.as_str() == "quit" && id == "main");
            }
            _ => {}
        }
        true
    }

    /// Returns whether to go on.
    fn commands(&mut self, commands: Vec<Command>) -> bool {
        let is_known = |c: &&Command| match c {
            Command::Upsert { kind, .. }
            | Command::Patch { kind, .. }
            | Command::Destroy { kind, .. } => objects::KINDS.contains(&&**kind),
            _ => false,
        };
        let objects: Vec<_> = commands.iter().filter(is_known).cloned().collect();
        if !objects.is_empty() {
            self.tree.apply(&objects, str::to_owned, |_, _| ());
            self.draw();
        }
        if self.written.has_changed() && self.is_open {
            self.translate();
        }
        commands.into_iter().all(|c| self.command(c))
    }

    /// Write all of it again. The values are words, too, so they are asked for again.
    fn translate(&mut self) {
        self.is_stale = true;
        self.look = Look::default();
        self.page(draw::window);
        self.load();
        self.draw();
    }

    /// The computer has said something.
    fn learn(&mut self, news: News) {
        match news {
            News::Found(section, groups) => {
                let Some(at) = place_of(section) else {
                    return;
                };
                if self.loading.is_none() {
                    self.next = Some(Instant::now() + PERIOD);
                }
                if self.found.get(&at) != Some(&groups) {
                    self.found.insert(at, groups);
                    self.draw();
                }
            }
            News::At(done, total) => {
                if let Some(loading) = &mut self.loading {
                    self.out
                        .page(|page| loading.at(done as u64, total as u64, page));
                }
            }
            News::Done => {
                if let Some(mut loading) = self.loading.take() {
                    self.page(|page| loading.end(page));
                }
                if self.is_open {
                    self.stop.store(false, Ordering::Relaxed);
                }
                self.next = Some(Instant::now() + PERIOD);
                self.draw();
                self.save();
                if self.is_stale {
                    self.load();
                }
            }
        }
    }

    /// Look at what changes, if someone can see it. Returns when to come back.
    fn tick(&mut self, now: Instant) -> Duration {
        const LATER: Duration = Duration::from_secs(3600);
        let is_seen = self.is_open
            && !self.is_minimized
            && !self.is_searching()
            && (self.is_in_page || !self.is_narrow());
        if !is_seen || self.loading.is_some() || !LIVE.contains(&self.section) {
            return LATER;
        }
        // Without a time, an answer is on its way.
        let Some(next) = self.next else {
            return LATER;
        };
        if next > now {
            return next - now;
        }
        self.next = None;
        let _ = self.asks.send(Ask::Section(self.section));
        LATER
    }
}

enum Input {
    Commands(Vec<Command>),
    News(News),
    End,
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let (asks, asked) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let (tell, is_stopped) = (sender.clone(), stop.clone());
    std::thread::spawn(move || {
        let tell = |news| drop(tell.send(Input::News(news)));
        Machine::new().run(&asked, &is_stopped, tell);
    });
    std::thread::spawn(move || {
        byo_kit::input::read(|commands| drop(sender.send(Input::Commands(commands))));
        let _ = sender.send(Input::End);
    });
    let mut app = App::new(SharedOut::new(io::stdout()), asks, stop);
    if let Some(section) = std::env::args().nth(1) {
        app.go(&section);
    }
    app.open();
    loop {
        match inputs.recv_timeout(app.tick(Instant::now())) {
            Ok(Input::Commands(commands)) => {
                if !app.commands(commands) {
                    break;
                }
            }
            Ok(Input::News(news)) => app.learn(news),
            Err(RecvTimeoutError::Timeout) => {}
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

#[cfg(test)]
mod tests;

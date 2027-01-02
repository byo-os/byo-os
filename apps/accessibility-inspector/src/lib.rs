//! What a screen reader has of each window: what there is, in which order, what is said about it, and what is missing.
//!
//! `byo-accessibility` looks at the windows, see “The inspector” in `ACCESSIBILITY.md`. This only says which one it is about, and
//! shows what it hears.

mod draw;
mod model;

use std::fmt::Write;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use byo::pipes::Io;
use byo::{Command, Prop};
use byo_kit::copied::Copied;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has, number};
use byo_kit::{device, tr, trn};

use model::{Filter, Node, Window};

const APP: &str = "org.byo.AccessibilityInspector";
const KIND: &str = "accessibility-inspector";
/// The object that hears about the windows
const LOOK: &str = "look";
/// If nobody has said anything by then, `byo-accessibility` doesn't run.
const PATIENCE: Duration = Duration::from_secs(5);

struct Inspector {
    out: SharedOut,
    is_open: bool,
    width: f64,
    windows: Vec<Window>,
    /// The ID of the one that is looked at
    window: String,
    nodes: Vec<Node>,
    /// Whether there was an answer at all, and whether there was one about this window
    has_heard: bool,
    has_nodes: bool,
    /// Nobody answers.
    is_alone: bool,
    filter: Filter,
    /// The ID of what is selected
    chosen: String,
    /// Someone chooses something on the screen
    is_picking: bool,
    has_info: bool,
    /// If there is no space for both, whether it is the list of windows that is shown
    has_side: bool,
    /// Which rows the list wants
    range: (usize, usize),
    /// What the object was told last
    told: Vec<Prop>,
    copied: Copied,
    bar: Parts,
    side: Parts,
    main: Parts,
    rows: Parts,
    info: Parts,
    titles: Parts,
}

impl Inspector {
    fn new(out: SharedOut) -> Self {
        byo_kit::formats::observe(&out);
        out.batch(|em| em.upsert("app", "main", &[val("app-id", APP)]));
        Self {
            out,
            is_open: false,
            width: 0.0,
            windows: Vec::new(),
            window: String::new(),
            nodes: Vec::new(),
            has_heard: false,
            has_nodes: false,
            is_alone: false,
            filter: Filter::All,
            chosen: String::new(),
            is_picking: false,
            has_info: true,
            has_side: false,
            range: (0, 80),
            told: Vec::new(),
            copied: Copied::default(),
            bar: Parts::default(),
            side: Parts::default(),
            main: Parts::default(),
            rows: Parts::default(),
            info: Parts::default(),
            titles: Parts::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn open(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.page(draw::window);
        self.tell();
        self.draw();
    }

    /// Say what this is about now.
    fn tell(&mut self) {
        let mut props = vec![val("window", &*self.window)];
        // What is selected has a frame on the screen.
        props.extend((!self.chosen.is_empty()).then(|| val("shown", &*self.chosen)));
        props.extend(self.is_picking.then(|| flag("picking")));
        if self.told != props {
            self.page(|page| page.put(KIND, LOOK, &props));
            self.told = props;
        }
    }

    fn draw(&mut self) {
        if self.is_open {
            let mut page = Page::new(());
            draw::all(self, &mut page);
            page.send(&self.out);
        }
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    fn now(&self) -> Option<&Window> {
        self.windows.iter().find(|w| w.id == self.window)
    }

    fn node(&self) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == self.chosen)
    }

    /// Those that are in the list
    fn shown(&self) -> Vec<&Node> {
        self.nodes.iter().filter(|n| self.filter.has(n)).collect()
    }

    fn row(&self) -> Option<usize> {
        self.shown().iter().position(|n| n.id == self.chosen)
    }

    fn problems(&self) -> usize {
        self.nodes.iter().map(|n| n.problems.len()).sum()
    }

    // -- What is heard ------------------------------------------------------------

    fn heard(&mut self, props: &[Prop]) {
        (self.has_heard, self.is_alone) = (true, false);
        self.windows = model::windows(get(props, "windows").unwrap_or_default());
        if self.now().is_none() {
            // The one in front is the first.
            let first = self.windows.first().map(|w| w.id.clone());
            self.look_at(first.unwrap_or_default());
        } else if get(props, "window") == Some(&*self.window) {
            self.nodes = model::nodes(get(props, "nodes").unwrap_or_default());
            self.has_nodes = true;
        }
        self.tell();
        self.draw();
    }

    fn look_at(&mut self, window: String) {
        if self.window != window {
            self.window = window;
            self.nodes.clear();
            self.chosen.clear();
            self.has_nodes = false;
        }
    }

    /// The pointer is on something, or has chosen it.
    fn pointed(&mut self, props: &[Prop]) {
        if !self.is_picking {
            return;
        }
        let is_final = has(props, "final");
        if let (Some(window), Some(id)) = (get(props, "window"), get(props, "id")) {
            self.look_at(window.to_owned());
            // On a website, only the page is known.
            let is_it = |n: &&Node| n.id == id || n.id.starts_with(&format!("{id}#"));
            let found = self.nodes.iter().find(is_it).map(|n| n.id.clone());
            if is_final {
                self.chosen = found.unwrap_or_else(|| id.to_owned());
                if self.row().is_none() {
                    self.filter = Filter::All;
                }
                self.has_side = false;
            }
        }
        if is_final {
            self.is_picking = false;
            self.page(|page| page.message("activate", "w", &[]));
        }
        self.tell();
        self.draw();
        if is_final {
            self.reveal();
        }
    }

    fn reveal(&self) {
        if let Some(row) = self.row() {
            let props = [val("index", row.to_string())];
            self.page(|page| page.message("reveal", "nodes", &props));
        }
    }

    // -- What people do -------------------------------------------------------------

    /// Text for an issue or a message, with all problems in the window
    fn report(&self) -> Option<String> {
        let window = self.now()?;
        let mut text = format!("# {}\n\n", window.title);
        let _ = writeln!(text, "{}\n", draw::count_of(self.problems()));
        for node in self.nodes.iter().filter(|n| !n.problems.is_empty()) {
            let _ = writeln!(text, "- `{}`: {}", node.id.replace('`', ""), node.said);
            for (title, help) in node.problems.iter().filter_map(|p| model::problem(p)) {
                let _ = writeln!(text, "  - {title}. {help}");
            }
        }
        Some(text)
    }

    fn copy(&mut self, text: Option<String>, seat: &str) -> bool {
        let Some(text) = text else {
            return false;
        };
        let mut page = Page::new(());
        self.copied.put(&mut page, text, seat);
        page.send(&self.out);
        true
    }

    fn act(&mut self, name: &str, seat: &str) -> bool {
        match name {
            "close" => self.is_open = false,
            "copy" => {
                let id = self.node().map(|n| n.id.clone());
                return self.copy(id, seat);
            }
            "report" => {
                let report = self.report();
                return self.copy(report, seat);
            }
            "pick" => {
                self.is_picking = !self.is_picking;
                self.tell();
                self.draw();
            }
            "info" => {
                self.has_info = !self.has_info;
                self.draw();
            }
            "side" => {
                self.has_side = !self.has_side;
                self.draw();
            }
            "toolbar" => {
                self.page(|page| page.message("customize", "bar-top", &[val("seat", seat)]))
            }
            "next" | "previous" => self.go_to_problem(name == "previous"),
            name => match Filter::named(name) {
                Some(filter) => {
                    self.filter = filter;
                    self.draw();
                    self.reveal();
                }
                None => return false,
            },
        }
        true
    }

    fn go_to_problem(&mut self, is_back: bool) {
        let at = self.nodes.iter().position(|n| n.id == self.chosen);
        let is_wrong = |i: &usize| !self.nodes[*i].problems.is_empty();
        let next = match is_back {
            true => (0..at.unwrap_or(self.nodes.len())).rev().find(is_wrong),
            false => (at.map_or(0, |at| at + 1)..self.nodes.len()).find(is_wrong),
        };
        let Some(next) = next else {
            return;
        };
        self.chosen = self.nodes[next].id.clone();
        if self.row().is_none() {
            self.filter = Filter::Problems;
        }
        self.tell();
        self.draw();
        self.reveal();
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let at = |name| Some(number(props, name)? as usize);
        match (id, kind) {
            (LOOK, "outline") => self.heard(props),
            (LOOK, "pick") => self.pointed(props),
            ("main", "open" | "activate") => self.open(),
            ("main", "quit") | ("w", "close") => self.is_open = false,
            ("w", "configure") => {
                if device::configured("w", props) {
                    self.draw();
                }
                self.page(|page| page.resize(id, props));
            }
            ("w", "activate") => self.page(|page| page.focus("nodes", seat)),
            ("split", "back") => {
                self.has_side = true;
                self.draw();
            }
            ("body", "resize") => {
                self.width = number(props, "width").unwrap_or(0.0);
                self.draw();
            }
            ("body", "keydown") if get(props, "key") == Some("Escape") => {
                if !std::mem::take(&mut self.is_picking) && !std::mem::take(&mut self.has_side) {
                    return false;
                }
                self.tell();
                self.draw();
            }
            ("body", "keydown") => {
                let found = byo_kit::menus::pressed(&draw::MENUS, props);
                return found.is_some_and(|name| self.act(name, seat));
            }
            ("windows", "select" | "open") => {
                let row = at("index").or_else(|| get(props, "selected")?.parse().ok());
                let window = row
                    .and_then(|row| self.windows.get(row))
                    .map(|w| w.id.clone());
                if let Some(window) = window {
                    self.look_at(window);
                    self.has_side = false;
                    self.tell();
                    self.draw();
                }
            }
            ("nodes", "range") => {
                let last = at("last").map_or(0, |l| l.saturating_add(1));
                self.range = (at("first").unwrap_or(0), last);
                self.draw();
            }
            ("nodes", "select") => {
                let row = get(props, "selected").and_then(|s| s.parse::<usize>().ok());
                let shown = self.shown();
                let id = row.and_then(|row| shown.get(row)).map(|n| n.id.clone());
                self.chosen = id.unwrap_or_default();
                self.tell();
                self.draw();
            }
            ("filter", "change") => {
                return self.act(get(props, "value").unwrap_or_default(), seat);
            }
            _ => match (id.split_once('-'), kind) {
                (Some(("do" | "menu", name)), "press" | "activate") => return self.act(name, seat),
                // What this does for a window that is gone, or whether it still runs
                _ => return kind == "ping",
            },
        }
        true
    }

    /// Returns whether to go on.
    fn update(&mut self, command: Command) -> bool {
        match command {
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let is_handled = self.event(kind.as_str(), &id, &props);
                let answer = [val("handled", is_handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
                return self.is_open;
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map_or("", |t| t);
                let answer = self.copied.answer(kind.as_str(), target, &props);
                let answer = answer.unwrap_or_else(|| vec![val("error", "unhandled")]);
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            _ => {}
        }
        true
    }

    fn translate(&mut self) {
        let title = [val("title", tr!("Accessibility Inspector"))];
        self.page(|page| page.patch("app-window", "w", &title));
        self.draw();
    }
}

/// Until its window is closed
pub fn run(io: Io, _: Vec<String>) -> i32 {
    let (sender, inputs) = mpsc::channel();
    let mut app = Inspector::new(SharedOut::new(io.output));
    app.open();
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| drop(sender.send(commands)))
    });
    loop {
        let commands = match app.has_heard || app.is_alone {
            true => inputs.recv().map_err(|_| RecvTimeoutError::Disconnected),
            false => inputs.recv_timeout(PATIENCE),
        };
        match commands {
            Ok(commands) => {
                if byo_kit::formats::is_new(&commands) {
                    app.translate();
                }
                if !commands.into_iter().all(|c| app.update(c)) {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                app.is_alone = true;
                app.draw();
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    0
}

/// “3 problems”
fn problems(count: usize) -> String {
    match count {
        0 => tr!("No problems found").to_owned(),
        count => trn!("{count} problem", "{count} problems", count),
    }
}

#[cfg(test)]
mod tests;

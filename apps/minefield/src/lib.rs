//! Finding mines without stepping on one.
//!
//! The rules are in `board.rs`, which knows nothing of windows. This is about what is pressed and typed.

mod art;
mod board;
mod dark;
mod draw;
mod layout;
// It is shared with Solitaire, which needs more of it.
#[allow(dead_code)]
mod saved;
mod settings;

use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use board::{Board, Level, Size, State};
use byo::pipes::Io;
use byo::{Command, Prop};
use byo_kit::alert::Answer;
use byo_kit::controllers::{self, Steps};
use byo_kit::device;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, Parts};
use byo_kit::pieces::{Files, Look, Pieces};
use byo_kit::props::{get, has, number, toolbar_height};
use byo_kit::settings::{Heard, Settings};
use byo_kit::tr;
use layout::Layout;
use saved::{Best, Saved};

const APP: &str = "org.byo.Minefield";

const SECOND: Duration = Duration::from_secs(1);

/// Pictures are drawn in their new size once the window has kept it for so long.
const SETTLED: Duration = Duration::from_millis(200);

/// How long a finger stays on a cell to put a flag there
const HOLD: Duration = Duration::from_millis(450);

/// A double click on a cell that the first click has uncovered isn't meant for its number.
const DOUBLE: Duration = Duration::from_millis(700);

/// What happens on release
#[derive(Debug, Clone, Copy, PartialEq)]
enum Action {
    Open,
    /// Uncover all around a number
    Chord,
    /// It has already happened.
    Nothing,
}

#[derive(Debug, Clone, Copy)]
struct Press {
    action: Action,
    at: Option<usize>,
    is_touch: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Sheet {
    Custom,
    /// Whose time that was
    Name(Level),
    Best,
    Help,
}

#[derive(Default)]
struct Drawn {
    field: Vec<Prop>,
    head: Parts,
    frame: Parts,
    marks: Parts,
    bar: Parts,
    menus: Parts,
    sizes: Parts,
}

struct App {
    out: SharedOut,
    settings: Settings,
    pieces: Pieces,
    /// How large the pictures of cells are, in pixels
    piece: u32,
    board: Board,
    saved: Saved,
    /// Where to keep things, if they are kept
    path: Option<PathBuf>,
    stored: String,
    has_questions: bool,
    has_color: bool,
    /// Of the controls of the theme, if cells should have it
    tint: Option<[u8; 3]>,

    /// Of what is around the field
    space: (f64, f64),
    /// How high the toolbar is, which themes can change
    bar: f64,
    scale: f64,
    /// The window has said these.
    is_placed: bool,
    /// How large it can be
    most: Option<(f64, f64)>,
    is_floating: bool,
    is_minimized: bool,

    press: Option<Press>,
    is_face_down: bool,
    /// What a click has just uncovered
    opened: Option<(usize, Instant)>,
    /// What the keyboard is at, once someone uses it
    cursor: Option<usize>,
    /// The cross or stick of a controller
    steps: Steps,
    sheet: Option<Sheet>,
    /// What is chosen in the sheet about a field of one's own
    draft: Size,

    now: Instant,
    next_second: Option<Instant>,
    /// When to draw all pictures again
    settles: Option<Instant>,
    /// When a finger has been there for long enough
    holds: Option<Instant>,

    /// What was last sent about each cell
    shown: Vec<Vec<Prop>>,
    parts: Drawn,
}

impl App {
    fn new(out: SharedOut, files: Files, path: Option<PathBuf>, seed: u64) -> Self {
        let stored = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
        let stored = stored.unwrap_or_default();
        let mut saved = Saved::read(&stored);
        let size = saved.level.size().unwrap_or(saved.custom);
        let board = saved.board.take().filter(|b| b.size == size);
        let board = board.unwrap_or_else(|| Board::new(size, seed));
        byo_kit::formats::observe(&out);
        out.batch(|em| {
            em.observe("appearance")?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let settings = Settings::new(
            byo_kit::here!(),
            settings::DOMAIN,
            APP,
            byo_kit::tr_later!("Minefield"),
            &settings::CARDS,
        );
        settings.start(&out);
        let mut pieces = Pieces::new(files, art::draw)
            .with_dark(dark::draw)
            .with_tint(dark::tinted);
        pieces.set_look(Look {
            is_dark: true,
            ..Look::default()
        });
        let (width, height) = draw::window_size(size, layout::CELL, draw::BAR);
        let mut app = Self {
            out,
            settings,
            pieces,
            piece: 0,
            board,
            draft: saved.custom,
            saved,
            path,
            stored,
            has_questions: true,
            has_color: true,
            tint: None,
            space: (width, height - draw::BAR - draw::HEAD),
            bar: draw::BAR,
            // Until the window says how it is
            scale: 1.0,
            is_placed: false,
            most: None,
            is_floating: true,
            is_minimized: false,
            press: None,
            is_face_down: false,
            opened: None,
            cursor: None,
            steps: Steps::default(),
            sheet: None,
            now: Instant::now(),
            next_second: None,
            settles: None,
            holds: None,
            shown: Vec::new(),
            parts: Drawn::default(),
        };
        app.piece = app.wanted_piece();
        app.page(|page| draw::window(&app, page));
        app.draw();
        app.schedule();
        app
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn draw(&mut self) {
        let mut page = Page::new(());
        draw::all(self, &mut page);
        page.send(&self.out);
        self.pieces.clean(&self.out);
        self.store();
    }

    /// Everything in another language
    fn translate(&mut self) {
        let title = [val("title", tr!("Minefield"))];
        self.page(|page| page.patch("app-window", "w", &title));
        self.draw();
    }

    fn text(&self) -> String {
        let saved = Saved {
            board: Some(self.board.clone()),
            ..self.saved.clone()
        };
        saved.write()
    }

    /// After something has happened. The clock alone isn't worth writing a file each second.
    fn store(&mut self) {
        let without_clock = |text: &str| -> String {
            let lines = text.lines().filter(|l| !l.starts_with("seconds "));
            lines.collect::<Vec<_>>().join("\n")
        };
        if self.path.is_none() {
            return;
        }
        let has_changed = without_clock(&self.text()) != without_clock(&self.stored);
        if has_changed || self.board.seconds.is_multiple_of(10) {
            self.store_now();
        }
    }

    fn store_now(&mut self) {
        let Some(path) = &self.path else {
            return;
        };
        let text = self.text();
        if text == self.stored {
            return;
        }
        if let Err(e) = byo_kit::files::store(path, &text) {
            tracing::warn!("can't write to {}: {e}", path.display());
        }
        self.stored = text;
    }

    fn layout(&self) -> Layout {
        let least = match device::is_phone("w") {
            true => layout::FINGER,
            false => layout::LEAST,
        };
        Layout::new(self.board.size, self.space, least)
    }

    fn wanted_piece(&self) -> u32 {
        (self.layout().cell * self.scale).round().clamp(4.0, 1024.0) as u32
    }

    /// The cells that look pressed
    fn pressed(&self) -> Vec<usize> {
        let Some(Press {
            action,
            at: Some(at),
            ..
        }) = self.press
        else {
            return Vec::new();
        };
        match action {
            Action::Open => vec![at],
            Action::Chord => self.board.around(at).chain([at]).collect(),
            Action::Nothing => Vec::new(),
        }
    }

    // The game

    fn start(&mut self, level: Level) {
        self.close_sheet("");
        let size = level.size().unwrap_or(self.saved.custom);
        let has_changed = size != self.board.size;
        let cell = self.layout().cell;
        self.saved.level = level;
        self.board = Board::new(size, board::new_seed());
        self.press = None;
        self.holds = None;
        self.opened = None;
        self.next_second = None;
        if has_changed {
            self.cursor = None;
            self.fit(cell);
            self.settle();
        }
        self.draw();
    }

    /// Make the window as large as the field needs, with cells as they were.
    fn fit(&mut self, cell: f64) {
        let mut props = draw::limit_props(self.board.size, self.bar).to_vec();
        if self.is_floating {
            let cell = cell.clamp(16.0, 48.0);
            let (width, height) = draw::window_size(self.board.size, cell, self.bar);
            let most = self.most.unwrap_or((f64::MAX, f64::MAX));
            let size = (width.min(most.0), height.min(most.1));
            props.extend(draw::size_props(size));
            self.space = (size.0, size.1 - self.bar - draw::HEAD);
        }
        self.page(|page| page.patch("app-window", "w", &props));
    }

    /// Show what has changed, and what that means.
    fn after(&mut self, has_changed: bool) {
        self.draw();
        if !has_changed || self.board.state != State::Won {
            return;
        }
        let level = self.saved.level;
        let best = Level::TIMED.iter().position(|l| *l == level);
        if best.is_some_and(|i| self.board.seconds < self.saved.best[i].seconds) {
            // Nobody has to answer, so it is kept already.
            let name = self.saved.name.clone();
            self.keep_best(level, name);
            self.open(Sheet::Name(level));
        }
    }

    fn mark(&mut self, at: usize) {
        let has_changed = self.board.mark(at, self.has_questions);
        self.after(has_changed);
    }

    // Sheets

    fn open(&mut self, sheet: Sheet) {
        self.close_sheet("");
        self.press = None;
        self.holds = None;
        self.draft = self.saved.custom;
        self.sheet = Some(sheet);
        // All at once, as the window is as high as what is in it.
        let mut page = Page::new(());
        draw::open(self, sheet, &mut page);
        if sheet == Sheet::Custom {
            draw::custom(self, &mut page);
        }
        page.send(&self.out);
        self.draw();
    }

    fn close_sheet(&mut self, seat: &str) {
        let (kind, id) = match self.sheet.take() {
            Some(Sheet::Name(_)) => ("alert", "name"),
            Some(_) => ("app-window", "sheet"),
            None => return,
        };
        self.parts.sizes.clear();
        self.page(|page| {
            page.remove(kind, id);
            page.focus("body", seat);
        });
    }

    fn draw_sizes(&mut self) {
        if self.sheet == Some(Sheet::Custom) {
            let mut page = Page::new(());
            draw::custom(self, &mut page);
            page.send(&self.out);
        }
    }

    fn confirm(&mut self, seat: &str) {
        let sheet = self.sheet;
        self.close_sheet(seat);
        if sheet == Some(Sheet::Custom) {
            self.saved.custom = self.draft;
            self.start(Level::Custom);
        }
    }

    /// Someone has said who was that fast. It is worth keeping even without a name.
    fn remember(&mut self, typed: &str, seat: &str) {
        let Some(Sheet::Name(level)) = self.sheet else {
            return;
        };
        self.close_sheet(seat);
        let name = saved::clean_name(typed);
        self.saved.name.clone_from(&name);
        self.keep_best(level, name);
        self.open(Sheet::Best);
    }

    fn keep_best(&mut self, level: Level, name: String) {
        let name = if name.is_empty() {
            saved::NOBODY.into()
        } else {
            name
        };
        let seconds = self.board.seconds;
        let all = Level::TIMED.iter().zip(&mut self.saved.best);
        for (_, best) in all.filter(|(l, _)| **l == level) {
            *best = Best {
                seconds,
                name: name.clone(),
            };
        }
    }

    fn learn(&mut self, key: &str) {
        let is_on = self.settings.is(key);
        match key {
            "marks" => {
                self.has_questions = is_on;
                if !is_on {
                    self.board.clear_questions();
                }
            }
            "color" => {
                self.has_color = is_on;
                self.set_look(self.pieces.look().is_dark);
            }
            _ => {}
        }
        self.draw();
    }

    fn set_look(&mut self, is_dark: bool) {
        self.pieces.set_look(Look {
            is_dark,
            is_gray: !self.has_color,
            tint: self.tint,
        });
    }

    /// Something from the menu, the toolbar or a shortcut. Returns whether there is such a thing.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        if name == "custom" {
            self.open(Sheet::Custom);
            return true;
        }
        if let Some(level) = Level::by_name(name) {
            self.start(level);
            return true;
        }
        match name {
            "new" => self.start(self.saved.level),
            "best" => self.open(Sheet::Best),
            "help" => self.open(Sheet::Help),
            "marks" | "color" => {
                let key = if name == "marks" { "marks" } else { "color" };
                let value = (!self.settings.is(key)).to_string();
                self.settings.set(key, &value, &self.out);
                self.learn(key);
            }
            "settings" => self.settings.show(seat, &self.out),
            "toolbar" => {
                let seat = [val("seat", seat)];
                self.page(|page| page.message("customize", "bar", &seat));
            }
            _ => return false,
        }
        true
    }

    // The keyboard

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let found = byo_kit::menus::pressed(&draw::MENUS, props);
        match found {
            Some("close") => {
                self.store_now();
                byo::pipes::exit(0);
            }
            Some(name) => return self.act(name, seat),
            None => {}
        }
        if ["mod-ctrl", "mod-meta", "mod-alt"]
            .iter()
            .any(|m| has(props, m))
        {
            return false;
        }
        let key = get(props, "key").unwrap_or_default();
        if key == "F2" {
            return self.act("new", seat);
        }
        let Size { width, height, .. } = self.board.size;
        let middle = height / 2 * width + width / 2;
        let at = self.cursor.unwrap_or(middle);
        let is_there = self.cursor.is_some();
        match key.to_lowercase().as_str() {
            "escape" => {
                self.cursor = None;
                self.press = None;
                self.holds = None;
                self.draw();
            }
            " " | "enter" | "f" | "m" if !is_there => {
                self.cursor = Some(at);
                self.draw();
            }
            " " | "enter" => {
                let has_changed = match self.board.cells[at].is_open {
                    true => self.board.chord(at),
                    false => self.board.open(at),
                };
                self.after(has_changed);
            }
            "f" | "m" => self.mark(at),
            _ => {
                let Some(next) = self.layout().go(at, key) else {
                    return false;
                };
                // The first arrow shows where it is.
                self.cursor = Some(if is_there { next } else { at });
                self.draw();
            }
        }
        true
    }

    // A controller

    fn step(&mut self, way: (i32, i32)) {
        let key = match way {
            (1.., _) => "ArrowRight",
            (..=-1, _) => "ArrowLeft",
            (_, 1..) => "ArrowDown",
            _ => "ArrowUp",
        };
        self.key(&[val("key", key)], "");
    }

    fn controller(&mut self, props: &[Prop]) {
        for (name, values) in controllers::values(props) {
            let is_down = values[0] > 0.5;
            match name {
                "go" => {
                    if let Some(way) = self.steps.hold(values, self.now) {
                        self.step(way);
                    }
                }
                "uncover" if is_down => drop(self.key(&[val("key", " ")], "")),
                "flag" if is_down => drop(self.key(&[val("key", "f")], "")),
                "new" if is_down => drop(self.act("new", "")),
                _ => {}
            }
        }
    }

    // The pointer

    /// Returns whether the pointer is needed until it is released.
    fn down(&mut self, props: &[Prop], point: (f64, f64)) -> bool {
        self.cursor = None;
        if self.board.is_over() {
            self.draw();
            return false;
        }
        let at = self.layout().hit(point);
        let is_touch = device::is_finger("w", props) || get(props, "pointer-type") == Some("pen");
        let held = number(props, "buttons").unwrap_or(0.0) as u32;
        let is_marking = has(props, "mod-ctrl") || has(props, "mod-meta");
        let action = match get(props, "button").unwrap_or("0") {
            "0" if is_marking => None,
            "0" if has(props, "mod-shift") || held & 2 > 0 => Some(Action::Chord),
            "0" => Some(Action::Open),
            "1" => Some(Action::Chord),
            // That is how the compositor says that a finger is held, which we know already.
            "2" if self.press.is_some_and(|press| press.is_touch) => return false,
            "2" if self.press.is_some() => Some(Action::Chord),
            "2" => None,
            _ => return self.press.is_some(),
        };
        let Some(action) = action else {
            if let Some(at) = at {
                self.mark(at);
            }
            return false;
        };
        self.press = Some(Press {
            action,
            at,
            is_touch,
        });
        let holds = is_touch && action == Action::Open && at.is_some();
        self.holds = holds.then(|| self.now + HOLD);
        self.draw();
        // It may still scroll, which it can't once it is captured.
        !(is_touch && self.layout().whole(self.space) != self.space)
    }

    fn pull(&mut self, point: (f64, f64)) {
        let at = self.layout().hit(point);
        if let Some(press) = &mut self.press
            && press.at != at
        {
            press.at = at;
            self.holds = None;
            self.draw();
        }
    }

    fn up(&mut self, props: &[Prop], point: (f64, f64)) {
        let Some(press) = self.press else {
            return;
        };
        // With both buttons, the first one that is released counts.
        let is_left = get(props, "button").unwrap_or("0") == "0";
        if press.action == Action::Open && !is_left {
            return;
        }
        self.press = None;
        self.holds = None;
        let at = self.layout().hit(point);
        let has_changed = at.is_some_and(|at| match press.action {
            Action::Open if press.is_touch && self.board.cells[at].is_open => self.board.chord(at),
            Action::Open => {
                let has_changed = self.board.open(at);
                if has_changed {
                    self.opened = Some((at, self.now));
                }
                has_changed
            }
            Action::Chord => self.board.chord(at),
            Action::Nothing => false,
        });
        self.after(has_changed);
    }

    /// For trackpads, where it is hard to press two buttons
    fn double(&mut self, point: (f64, f64)) -> bool {
        let at = self.layout().hit(point);
        let opened = self.opened.take();
        let opened = opened.filter(|(_, then)| self.now.duration_since(*then) < DOUBLE);
        let at = at.filter(|at| opened.is_none_or(|(opened, _)| opened != *at));
        let has_changed = at.is_some_and(|at| self.board.chord(at));
        self.after(has_changed);
        has_changed
    }

    // Time

    /// When something happens without anyone doing something
    fn due(&self) -> Option<Instant> {
        let all = [
            self.next_second,
            self.settles,
            self.holds,
            self.steps.next(),
        ];
        all.into_iter().flatten().min()
    }

    fn tick(&mut self, now: Instant) {
        self.now = now;
        let is_due = |due: Option<Instant>| due.is_some_and(|due| due <= now);
        if is_due(self.next_second) {
            self.board.tick();
            // It doesn't catch up on what it has missed while the computer slept.
            let next = self.next_second.map(|n| n + SECOND);
            self.next_second = next.filter(|n| *n > now).or(Some(now + SECOND));
        }
        if is_due(self.settles) {
            self.settles = None;
            self.settle();
        }
        if let Some(way) = self.steps.tick(now) {
            self.step(way);
        }
        if is_due(self.holds) {
            self.holds = None;
            let at = self.press.as_mut().and_then(|press| {
                press.action = Action::Nothing;
                press.at
            });
            if let Some(at) = at {
                self.board.mark(at, self.has_questions);
            }
        }
        self.draw();
        self.schedule();
    }

    /// Have pictures in the size that they are shown in.
    fn settle(&mut self) {
        if self.piece != self.wanted_piece() {
            self.piece = self.wanted_piece();
            self.pieces.start_over();
        }
    }

    fn schedule(&mut self) {
        self.next_second = match self.board.has_clock() && !self.is_minimized {
            true => self.next_second.or(Some(self.now + SECOND)),
            false => None,
        };
    }

    fn resize(&mut self, space: (f64, f64), scale: Option<f64>) {
        if space.0 < 1.0 || space.1 < 1.0 {
            return;
        }
        self.space = space;
        self.scale = scale.unwrap_or(self.scale).clamp(0.25, 8.0);
        if self.is_placed {
            let is_same = self.wanted_piece() == self.piece;
            self.settles = (!is_same).then(|| self.now + SETTLED);
        } else {
            // Nobody has seen the others yet.
            self.settle();
        }
        self.is_placed = true;
        self.draw();
    }

    // What others say

    /// Returns whether to go on.
    fn update(&mut self, command: Command, now: Instant) -> bool {
        self.now = now;
        let is_new = matches!(command, Command::Upsert { .. });
        match command {
            Command::Upsert { kind, props, .. } | Command::Patch { kind, props, .. }
                if kind == "appearance" =>
            {
                let bar = toolbar_height(&props, "toolbar-sm", is_new);
                if let Some(bar) = bar.filter(|bar| *bar != self.bar) {
                    // The cells stay as large as they are.
                    let cell = self.layout().cell;
                    self.bar = bar;
                    self.fit(cell);
                    self.draw();
                }
                let has_tint = is_new || props.iter().any(|p| p.key() == "control");
                let scheme = get(&props, "color-scheme");
                if has_tint {
                    self.tint = get(&props, "control").and_then(dark::tint);
                }
                if has_tint || scheme.is_some() {
                    let is_dark = scheme.map_or(self.pieces.look().is_dark, |s| s != "light");
                    self.set_look(is_dark);
                    self.draw();
                }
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
                let (is_handled, captures) = self.event(kind.as_str(), &id, &props);
                let mut answer = vec![val("handled", is_handled.to_string())];
                answer.extend(captures.then(|| val("capture", "true")));
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
                let ends = [("quit", "main"), ("close", "w")];
                if ends.contains(&(kind.as_str(), id.as_ref())) {
                    self.store_now();
                    return false;
                }
            }
            _ => {}
        }
        self.schedule();
        true
    }

    /// Returns whether it was handled, and whether the pointer is needed until it is released.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> (bool, bool) {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        let at = |name| number(props, name).unwrap_or(0.0);
        let point = (at("x"), at("y"));
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return (true, false),
            Heard::Changed { key, .. } => {
                self.learn(key);
                return (true, false);
            }
        }
        let (part, rest) = id.split_once('-').unwrap_or((id, ""));
        let is_handled = match (part, kind) {
            ("main", "action") => {
                let name = get(props, "name").unwrap_or_default();
                let is_there = name == "settings" || Level::by_name(name).is_some();
                is_there && self.act(name, seat)
            }
            ("main", "quit") | ("w", "close") => true,
            // Its window comes to the front by itself.
            ("main", _) => false,
            ("pad", "game-input") => {
                self.controller(props);
                true
            }
            ("field", "pointerdown") => return (true, self.down(props, point)),
            ("field", "pointermove") => {
                self.pull(point);
                true
            }
            ("field", "pointerup") => {
                self.up(props, point);
                true
            }
            ("field", "lostpointercapture" | "pointercancel") => {
                if self.press.take().is_some() {
                    self.holds = None;
                    self.draw();
                }
                true
            }
            ("field", "dblclick") => self.double(point),
            ("stage", "resize") => {
                self.resize((at("width"), at("height")), number(props, "scale"));
                true
            }
            ("face", "pointerdown") => {
                self.is_face_down = get(props, "button").unwrap_or("0") == "0";
                self.draw();
                return (true, self.is_face_down);
            }
            ("face", "pointerup") => {
                let is_in = |n: f64| (0.0..=draw::FACE).contains(&n);
                let was_down = std::mem::take(&mut self.is_face_down);
                if was_down && is_in(point.0) && is_in(point.1) {
                    self.act("new", seat);
                } else {
                    self.draw();
                }
                true
            }
            ("face", "lostpointercapture") => {
                if std::mem::take(&mut self.is_face_down) {
                    self.draw();
                }
                true
            }
            ("body", "keydown") => self.key(props, seat),
            ("do", "press") => {
                let is_there = self.act(rest, seat);
                if self.sheet.is_none() {
                    self.page(|page| page.focus("body", seat));
                }
                is_there
            }
            ("level", "change") => {
                let is_there = self.act(value, seat);
                if self.sheet.is_none() {
                    self.page(|page| page.focus("body", seat));
                }
                is_there
            }
            ("menu", "activate") if rest == "close" => {
                self.store_now();
                byo::pipes::exit(0);
            }
            ("menu", "activate") => self.act(rest, seat),
            ("size", "change") => {
                let Size {
                    mut width,
                    mut height,
                    mut mines,
                } = self.draft;
                let new = at("value").max(0.0) as usize;
                match rest {
                    "width" => width = new,
                    "height" => height = new,
                    _ => mines = new,
                }
                self.draft = Size::new(width, height, mines);
                self.draw_sizes();
                true
            }
            ("name", "press") => {
                self.remember(Answer::of(props).text, seat);
                true
            }
            ("w" | "sheet", "configure") => {
                let both = |width, height| Some((number(props, width)?, number(props, height)?));
                if let Some(size) = both("width", "height") {
                    let size = draw::size_props(size);
                    self.page(|page| page.patch("app-window", id, &size));
                }
                if id == "w" && device::configured("w", props) {
                    self.settle();
                    self.draw();
                }
                if id == "w" {
                    self.is_minimized = has(props, "minimized");
                    self.is_floating = matches!(get(props, "mode"), None | Some("floating"));
                    self.most = both("max-width", "max-height").or(self.most);
                }
                true
            }
            ("w", "activate") => {
                let place = match self.sheet {
                    Some(Sheet::Name(_)) => return (true, false),
                    Some(_) => "sheet-body",
                    None => "body",
                };
                self.page(|page| page.focus(place, seat));
                true
            }
            ("sheet", "activate") => {
                self.page(|page| page.focus("sheet-body", seat));
                true
            }
            ("sheet", "press") if rest == "yes" => {
                self.confirm(seat);
                true
            }
            ("sheet", "press") if rest == "reset" => {
                self.saved.best = Default::default();
                self.open(Sheet::Best);
                true
            }
            ("sheet", "press" | "close") => {
                self.close_sheet(seat);
                true
            }
            ("sheet", "keydown") => match get(props, "key").unwrap_or_default() {
                "Escape" => {
                    self.close_sheet(seat);
                    true
                }
                "Enter" => {
                    self.confirm(seat);
                    true
                }
                _ => false,
            },
            _ => false,
        };
        (is_handled, false)
    }
}

enum Input {
    Commands(Vec<Command>),
    End,
}

/// Until its window is closed
pub fn run(io: Io, args: Vec<String>) -> i32 {
    let out = SharedOut::new(io.output);
    let files = Files::find("mines");
    let mut app = App::new(out, files, Some(saved::path()), board::new_seed());
    if args.iter().any(|a| a == "--settings") {
        app.act("settings", "");
    }
    let (sender, inputs) = mpsc::channel();
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Input::Commands(commands)))
        });
        drop(sender.send(Input::End));
    });
    loop {
        let now = Instant::now();
        if app.due().is_some_and(|due| due <= now) {
            app.tick(now);
        }
        let wait = app.due().map_or(Duration::from_secs(3600), |due| {
            due.saturating_duration_since(Instant::now())
        });
        match inputs.recv_timeout(wait) {
            Ok(Input::Commands(commands)) => {
                if byo_kit::formats::is_new(&commands) {
                    app.translate();
                }
                let now = Instant::now();
                if !commands.into_iter().all(|c| app.update(c, now)) {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    app.store_now();
    0
}

#[cfg(test)]
mod tests;

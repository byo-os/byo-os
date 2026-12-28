//! The color of what is below the pointer, anywhere on the screen.
//!
//! The pixels come from the capture daemon, see `?pixels` in `CAPTURE.md`. Choosing a color is what `byo-pickers` does.

mod draw;
mod notation;
mod pixels;

use std::io;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use byo::{Command, Prop, mime};
use byo_kit::device;
use byo_kit::icons::Picture;
use byo_kit::keys::is_shortcut;
use byo_kit::out::{Image, SharedOut, base64, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::{get, has};

use crate::notation::Color;
use crate::pixels::{APERTURES, SIZE, Square};

const APP: &str = "org.byo.ColorMeter";

const TEXT: [&str; 2] = ["text/plain;charset=utf-8", "text/plain"];
const PICTURE: [&str; 1] = ["image/png"];

/// Not more often than that, even if the pointer moves all the time
const EACH: Duration = Duration::from_millis(66);

/// How long to wait if there was nothing to see, such as while the screen is locked
const LATER: Duration = Duration::from_secs(1);

/// How many colors are held at most
const MOST: usize = 200;

/// The settings, and what counts without them
const SETTINGS: [(&str, &str); 2] = [("aperture", "1"), ("notation", "hex")];

/// A color that someone wants to keep for now
#[derive(Debug, Clone, Copy, PartialEq)]
struct Held {
    number: u64,
    color: Color,
}

/// What was copied last, for as long as nobody copies something else
struct Clip {
    id: String,
    data: Copied,
}

enum Copied {
    Text(String),
    Png(Vec<u8>),
}

impl Copied {
    fn types(&self) -> &'static [&'static str] {
        match self {
            Self::Text(_) => &TEXT,
            Self::Png(_) => &PICTURE,
        }
    }
}

struct Meter {
    out: SharedOut,
    /// What others know us as
    client: String,
    is_open: bool,
    /// Nobody sees the window then, so nothing has to be done for it.
    is_minimized: bool,
    /// Who can say what is on the screen
    tool: Option<String>,
    /// It was asked, and hasn't answered yet.
    is_asked: bool,
    /// Not before that
    next: Instant,
    requests: u64,
    /// The `time` of the last answer
    time: String,
    /// Why there is nothing to see
    problem: Option<&'static str>,
    square: Option<Square>,
    color: Option<Color>,
    aperture: u32,
    notation: String,
    /// Where it stays, across and down
    lock: (Option<i64>, Option<i64>),
    held: Vec<Held>,
    numbers: u64,
    /// The one that the panel has made, which it still may change
    from_panel: Option<u64>,
    has_panel: bool,
    has_contrast: bool,
    /// The numbers of the colors that are compared
    pair: (u64, u64),
    /// The color that is shown was copied.
    copied: bool,
    clip: Option<Clip>,
    clips: u64,
    magnified: Option<Image>,
    parts: Parts,
    menus: Parts,
}

fn local(id: &str) -> &str {
    id.split_once(':').map_or(id, |(_, local)| local)
}

fn seat_prop(seat: &str) -> Option<Prop> {
    (!seat.is_empty()).then(|| val("seat", seat))
}

impl Meter {
    fn new(out: SharedOut, client: String) -> Self {
        out.batch(|em| {
            em.observe_many(&["clipboard", "capture-tool"])?;
            em.upsert("app", "main", &[val("app-id", APP)])?;
            for (key, default) in SETTINGS {
                let props = [
                    val("domain", "color-meter"),
                    val("key", key),
                    val("default", default),
                ];
                em.upsert("setting", &format!("set-{key}"), &props)?;
            }
            Ok(())
        });
        Self {
            out,
            client,
            is_open: false,
            is_minimized: false,
            tool: None,
            is_asked: false,
            next: Instant::now(),
            requests: 0,
            time: String::new(),
            problem: None,
            square: None,
            color: None,
            aperture: 1,
            notation: "hex".to_owned(),
            lock: (None, None),
            held: Vec::new(),
            numbers: 0,
            from_panel: None,
            has_panel: false,
            has_contrast: false,
            pair: (0, 0),
            copied: false,
            clip: None,
            clips: 0,
            magnified: None,
            parts: Parts::default(),
            menus: Parts::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    fn open(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.page(|page| {
            draw::window(page);
            page.put("menu", "bar", &[val("window", "w")]);
        });
        self.draw();
    }

    fn draw(&mut self) {
        if !self.is_open {
            return;
        }
        let parts = draw::body(self, self.magnified.as_ref());
        let menus = draw::menus(self);
        let mut page = Page::new(());
        self.parts.update("body", parts, &mut page);
        self.menus.update_in("menu", "bar", menus, &mut page);
        page.send(&self.out);
    }

    // -- What is on the screen ----------------------------------------------------------

    /// Whether there is anything to ask
    fn is_watching(&self) -> bool {
        self.is_open && !self.is_minimized && !self.is_asked && self.tool.is_some()
    }

    /// Ask for the next pixels if it is time. The answer comes once there is something new.
    fn ask(&mut self, now: Instant) {
        let Some(tool) = self.tool.clone().filter(|_| self.is_watching()) else {
            return;
        };
        if now < self.next {
            return;
        }
        self.next = now + EACH;
        self.is_asked = true;
        self.requests += 1;
        let mut props = vec![val("size", SIZE.to_string())];
        for (name, lock) in [("x", self.lock.0), ("y", self.lock.1)] {
            props.extend(lock.map(|at| val(name, at.to_string())));
        }
        if let Some(square) = self.square.as_ref().filter(|_| !self.time.is_empty()) {
            let (x, y) = square.at;
            props.extend([val("since", &*self.time), val("last", format!("{x} {y}"))]);
        }
        let seq = self.requests;
        self.out
            .batch(|em| em.request("pixels", seq, &tool, &props));
    }

    fn answered(&mut self, seq: u64, props: &[Prop], now: Instant) {
        // An older one is about something that was given up.
        if seq != self.requests || !self.is_asked {
            return;
        }
        self.is_asked = false;
        if let Some(square) = Square::parse(props) {
            get(props, "time")
                .unwrap_or_default()
                .clone_into(&mut self.time);
            let had_problem = self.problem.take().is_some();
            // It is also new if we have drawn something, which isn't a reason to do that again.
            if self.square.as_ref() != Some(&square) {
                self.square = Some(square);
                self.look();
            } else if had_problem {
                self.draw();
            }
            return;
        }
        self.time.clear();
        self.next = now + LATER;
        let problem = match get(props, "error") {
            Some("locked") => "The screen is locked",
            Some("not-allowed" | "unhandled") => "No permission to view the screen",
            _ => "The screen can’t be read",
        };
        if self.problem.replace(problem) != Some(problem) {
            self.draw();
        }
    }

    /// Show what the pixels are now.
    fn look(&mut self) {
        let Some(square) = &self.square else {
            return self.draw();
        };
        let scale = square.scale.round().clamp(1.0, 2.0) as u32;
        let picture = square.picture(self.aperture, scale);
        let color = square.average(self.aperture);
        if self.color != color {
            self.color = color;
            self.copied = false;
        }
        let image = self.out.lock().upload(&picture);
        let old = self.magnified.replace(image);
        self.draw();
        if let Some(old) = old {
            self.out.lock().forget(old);
        }
    }

    /// Where that is, or why it isn't there
    fn about(&self) -> String {
        if let Some(problem) = self.problem {
            return problem.to_owned();
        }
        let Some(square) = &self.square else {
            return "Screen colors aren’t available".to_owned();
        };
        let (x, y) = square.at;
        match self.lock {
            (None, None) => format!("{x}, {y}"),
            (Some(_), Some(_)) => format!("{x}, {y} (locked)"),
            (Some(_), None) => format!("{x} (locked), {y}"),
            (None, Some(_)) => format!("{x}, {y} (locked)"),
        }
    }

    fn write(&self, color: Color) -> String {
        let found = draw::NOTATIONS.iter().find(|n| n.0 == self.notation);
        found.unwrap_or(&draw::NOTATIONS[0]).2(color)
    }

    // -- Colors that are held -----------------------------------------------------------------

    fn hold(&mut self, color: Color) -> u64 {
        self.numbers += 1;
        self.held.push(Held {
            number: self.numbers,
            color,
        });
        if self.held.len() > MOST {
            self.held.remove(0);
        }
        self.keep();
        self.numbers
    }

    /// For the next one, if this crashes
    fn keep(&self) {
        let colors: Vec<String> = self.held.iter().map(|h| notation::hex(h.color)).collect();
        let props = [val("colors", colors.join(" "))];
        self.page(|page| page.put("state", "kept", &props));
    }

    /// The two colors to compare: those that someone has chosen, or else the last ones
    fn pair(&self) -> Option<(Held, Held)> {
        let find = |number: u64| self.held.iter().find(|h| h.number == number).copied();
        let last = |other: Option<Held>| {
            let mut all = self.held.iter().rev().copied();
            all.find(|h| other != Some(*h))
        };
        let (first, second) = (find(self.pair.0), find(self.pair.1));
        let first = first.or_else(|| last(second))?;
        let second = second.or_else(|| last(Some(first)))?;
        Some((first, second))
    }

    // -- Copying --------------------------------------------------------------------------

    fn copy(&mut self, data: Copied, seat: &str) {
        self.clips += 1;
        let id = format!("copy{}", self.clips);
        let mut props = vec![val("types", data.types().join(","))];
        props.extend(seat_prop(seat));
        let clip = Clip {
            id: id.clone(),
            data,
        };
        let old = self.clip.replace(clip);
        self.page(|page| {
            page.put("clipboard", &id, &props);
            if let Some(old) = old {
                page.remove("clipboard", &old.id);
            }
        });
    }

    fn paste(&self, target: &str, wanted: &str) -> Vec<Prop> {
        let Some(clip) = self.clip.as_ref().filter(|c| c.id == local(target)) else {
            return vec![val("error", "unhandled")];
        };
        match (mime::choose(clip.data.types(), wanted), &clip.data) {
            (Some(kind), Copied::Text(text)) => vec![val("type", kind), val("text", &**text)],
            (Some(kind), Copied::Png(data)) => vec![val("type", kind), val("data", base64(data))],
            (None, _) => vec![val("error", "no-such-type")],
        }
    }

    /// Someone else has copied something, so ours isn't there any more.
    fn copied_elsewhere(&mut self, id: &str) {
        let is_own = id
            .split_once(':')
            .is_none_or(|(client, _)| client == self.client);
        if is_own {
            return;
        }
        if let Some(old) = self.clip.take() {
            self.page(|page| page.remove("clipboard", &old.id));
            self.copied = false;
            self.draw();
        }
    }

    // -- What people do ------------------------------------------------------------------------

    /// For items of the menu that are on or off
    fn is_on(&self, name: &str) -> Option<bool> {
        match name {
            "lock" => Some(self.lock.0.is_some() && self.lock.1.is_some()),
            "lock-x" => Some(self.lock.0.is_some()),
            "lock-y" => Some(self.lock.1.is_some()),
            "contrast" => Some(self.has_contrast),
            _ => None,
        }
    }

    fn can(&self, name: &str) -> bool {
        match name {
            "copy" | "copy-picture" | "hold" | "share" => self.color.is_some(),
            "clear" => !self.held.is_empty(),
            "lock" | "lock-x" | "lock-y" => self.square.is_some(),
            "larger" => self.aperture < APERTURES[APERTURES.len() - 1],
            "smaller" => self.aperture > 1,
            _ => true,
        }
    }

    fn act(&mut self, name: &str, seat: &str) -> bool {
        if !self.can(name) {
            return false;
        }
        match (name, self.color) {
            ("close", _) => {
                self.is_open = false;
                return true;
            }
            ("share", Some(color)) => {
                let mut props = vec![val("parent", "w"), val("text", self.write(color))];
                props.extend(seat_prop(seat));
                self.page(|page| page.put("share", "share", &props));
            }
            ("copy", Some(color)) => {
                self.copy(Copied::Text(self.write(color)), seat);
                self.copied = true;
            }
            ("copy-picture", Some(color)) => {
                let picture = Picture {
                    width: 128,
                    height: 128,
                    rgba: color.repeat(128 * 128),
                };
                if let Some(data) = picture.to_png() {
                    self.copy(Copied::Png(data), seat);
                }
            }
            ("hold", Some(color)) => {
                self.hold(color);
            }
            ("clear", _) => {
                self.held.clear();
                self.from_panel = None;
                self.keep();
            }
            ("colors", _) => self.show_panel(),
            ("contrast", _) => self.has_contrast = !self.has_contrast,
            ("swap", _) => {
                if let Some((first, second)) = self.pair() {
                    self.pair = (second.number, first.number);
                }
            }
            ("lock" | "lock-x" | "lock-y", _) => self.toggle_lock(name),
            ("larger", _) => self.set_aperture(self.aperture + 2),
            ("smaller", _) => self.set_aperture(self.aperture - 2),
            _ => return false,
        }
        self.draw();
        true
    }

    fn show_panel(&mut self) {
        self.has_panel = true;
        self.from_panel = None;
        let color = self.color.unwrap_or([0x33, 0x66, 0xcc, 255]);
        let props = [
            val("parent", "w"),
            val("title", "Colors"),
            val("value", notation::hex(color)),
        ];
        self.page(|page| page.put("color-dialog", "colors", &props));
    }

    fn close_panel(&mut self) {
        if std::mem::take(&mut self.has_panel) {
            self.page(|page| page.remove("color-dialog", "colors"));
        }
        self.from_panel = None;
    }

    /// A color of the panel is held as well, and changes until that closes.
    fn from_panel(&mut self, color: Color) {
        let number = self.from_panel;
        let old = self.held.iter_mut().find(|h| Some(h.number) == number);
        match old {
            Some(held) => {
                held.color = color;
                self.keep();
            }
            None => self.from_panel = Some(self.hold(color)),
        }
        self.draw();
    }

    fn toggle_lock(&mut self, name: &str) {
        let Some((x, y)) = self.square.as_ref().map(|s| s.at) else {
            return;
        };
        let toggle = |lock: Option<i64>, at: i64| if lock.is_some() { None } else { Some(at) };
        self.lock = match (name, self.lock) {
            ("lock", (Some(_), Some(_))) => (None, None),
            ("lock", (across, down)) => (across.or(Some(x)), down.or(Some(y))),
            ("lock-x", (across, down)) => (toggle(across, x), down),
            (_, (across, down)) => (across, toggle(down, y)),
        };
        self.give_up();
    }

    /// The question isn't right any more, so there is another one.
    fn give_up(&mut self) {
        self.is_asked = false;
    }

    /// With the arrow keys, by one pixel, or ten
    fn step(&mut self, props: &[Prop]) -> bool {
        let far = if has(props, "mod-shift") { 10 } else { 1 };
        let is_plain = ["mod-ctrl", "mod-alt", "mod-meta"]
            .iter()
            .all(|m| !has(props, m));
        let lock = match get(props, "key") {
            _ if !is_plain => return false,
            Some("ArrowLeft") => (&mut self.lock.0, -far),
            Some("ArrowRight") => (&mut self.lock.0, far),
            Some("ArrowUp") => (&mut self.lock.1, -far),
            Some("ArrowDown") => (&mut self.lock.1, far),
            _ => return false,
        };
        let (Some(at), by) = lock else {
            return false;
        };
        *at = (*at + by).max(0);
        self.give_up();
        true
    }

    fn set_aperture(&mut self, aperture: u32) {
        if APERTURES.contains(&aperture) && aperture != self.aperture {
            self.aperture = aperture;
            self.store("aperture", &aperture.to_string());
            self.look();
        }
    }

    fn store(&self, key: &str, value: &str) {
        let value = [val("value", value)];
        self.page(|page| page.message("set", &format!("set-{key}"), &value));
    }

    /// Someone has changed a setting, maybe elsewhere.
    fn set(&mut self, key: &str, value: &str) -> bool {
        match key {
            "aperture" => {
                let aperture = value.parse().ok().filter(|a| APERTURES.contains(a));
                self.aperture = aperture.unwrap_or(1);
                self.look();
            }
            "notation" => {
                value.clone_into(&mut self.notation);
                self.copied = false;
                self.draw();
            }
            _ => return false,
        }
        true
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let mut items = draw::MENUS.iter().flat_map(|(_, items)| items.iter());
        let found = items.find(|(_, _, keys)| !keys.is_empty() && is_shortcut(keys, props));
        match found {
            Some((name, ..)) => self.act(name, seat),
            None => self.step(props),
        }
    }

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        match (id, kind) {
            (_, "ping") => {}
            ("main", "open" | "activate") => self.open(),
            ("main", "quit") | ("w", "close") => self.is_open = false,
            ("w", "configure") => {
                if device::configured("w", props) {
                    self.draw();
                }
                self.is_minimized = has(props, "minimized");
                if let (Some(width), Some(height)) = (get(props, "width"), get(props, "height")) {
                    let size = [val("width", width), val("height", height)];
                    self.page(|page| page.patch("app-window", "w", &size));
                }
            }
            ("w", "activate") | ("body", "pointerdown") => {
                self.page(|page| page.focus("body", seat));
            }
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            ("body", "keydown") => return self.key(props, seat),
            ("aperture", "change") => self.set_aperture(value.parse().unwrap_or(1)),
            ("notation", "change") => {
                self.store("notation", value);
                self.set("notation", value);
            }
            ("pair-text" | "pair-below", "change") => {
                let Some((first, second)) = self.pair() else {
                    return false;
                };
                let chosen = value.parse().unwrap_or(0);
                self.pair = match id {
                    "pair-text" => (chosen, second.number),
                    _ => (first.number, chosen),
                };
                self.draw();
            }
            ("colors", "input") => {}
            ("colors", "change") => {
                if let Some(color) = notation::parse(value) {
                    self.from_panel(color);
                }
            }
            ("colors", "close") => self.close_panel(),
            _ => match (id.split_once('-'), kind) {
                (Some(("set", key)), "change") => return self.set(key, value),
                (Some(("menu", name)), "activate") | (Some(("do", name)), "press") => {
                    return self.act(name, seat);
                }
                (Some((what @ ("copy" | "drop"), number)), "press") => {
                    return self.held_event(what, number, seat);
                }
                _ => return false,
            },
        }
        true
    }

    fn held_event(&mut self, what: &str, number: &str, seat: &str) -> bool {
        let number = number.parse().ok();
        let Some(at) = self.held.iter().position(|h| Some(h.number) == number) else {
            return false;
        };
        if what == "drop" {
            self.held.remove(at);
            self.keep();
            self.draw();
        } else {
            let text = self.write(self.held[at].color);
            self.copy(Copied::Text(text), seat);
        }
        true
    }

    /// Returns whether to go on.
    fn update(&mut self, command: Command, now: Instant) -> bool {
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
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                let answer = match kind.as_str() {
                    "paste" => self.paste(&target, get(&props, "type").unwrap_or("*/*")),
                    _ => vec![val("error", "unhandled")],
                };
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Response { seq, props, .. } => self.answered(seq, &props, now),
            Command::Upsert { kind, id, props } if kind == "clipboard" => {
                if !has(&props, "primary") {
                    self.copied_elsewhere(&id);
                }
            }
            Command::Upsert { kind, id, props } if kind == "capture-tool" => {
                // Only a newer one can do that.
                self.tool = has(&props, "pixels").then(|| id.to_string());
                self.give_up();
            }
            Command::Destroy { kind, id } if kind == "capture-tool" => {
                if self.tool.as_deref() == Some(&*id) {
                    self.tool = None;
                    self.give_up();
                }
            }
            Command::Upsert { kind, props, .. } if kind == "state" => {
                let colors = get(&props, "colors").unwrap_or_default();
                for color in colors.split(' ').filter_map(notation::parse) {
                    self.hold(color);
                }
                self.draw();
            }
            _ => {}
        }
        true
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "color-meter".into());
    let (sender, inputs) = mpsc::channel();
    let mut meter = Meter::new(SharedOut::new(io::stdout()), client);
    meter.open();
    std::thread::spawn(move || byo_kit::input::read(|commands| drop(sender.send(commands))));
    loop {
        // Nothing wakes this up while there is nothing to see.
        let wait = match meter.is_watching() {
            true => meter.next.saturating_duration_since(Instant::now()),
            false => Duration::from_secs(3600),
        };
        let commands = match inputs.recv_timeout(wait) {
            Ok(commands) => commands,
            Err(RecvTimeoutError::Timeout) => Vec::new(),
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let now = Instant::now();
        if !commands.into_iter().all(|c| meter.update(c, now)) {
            break;
        }
        meter.ask(now);
    }
}

#[cfg(test)]
mod tests;

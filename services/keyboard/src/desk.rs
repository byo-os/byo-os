//! The keyboard on a desktop: a small panel with all keys of a computer keyboard, which people can move and resize. See “On
//! a desktop” in `KEYBOARD.md`.
//!
//! Each key works like a real one: it counts when it is pressed, and again while it is held. Shift, Ctrl and so on stay down
//! by themselves, as a mouse can't hold them.

use std::time::{Duration, Instant};

use byo::Prop;
use byo::screens::Place;
use byo_kit::floating::{self, Floating};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page as Out, Part, Parts, flag_if};
use byo_kit::props::{get, has, number};

use crate::board::Rect;
use crate::full::{self, Full, Level};
use crate::layouts::{Layout, Script};

pub const PANEL: &str = "keys-panel";
const PAD: &str = "desk-pad";
const GRIP: &str = "desk-grip";

/// How wide it is, in pixels
const USUAL: f64 = 660.0;
const LEAST: f64 = 420.0;
const MOST: f64 = 1200.0;
/// Around the keys, and how much of that is for the corner that one resizes it with
const EDGE: f64 = 8.0;
const CORNER: f64 = 16.0;
/// How wide a row is, compared with a letter
const UNITS: f64 = 15.0;
/// How high rows are, compared with the width of a letter. The upper one, with F1 and so on, is lower.
const HIGH: f64 = 0.96;
const LOW: f64 = 0.72;

const REPEATS_AFTER: Duration = Duration::from_millis(420);
const REPEATS: Duration = Duration::from_millis(33);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mod {
    Shift,
    Ctrl,
    Alt,
    Meta,
    /// AltGr, which is only about what other keys type
    Third,
}

/// Those that programs hear of, with the names of the keys and flags
const MODS: [(Mod, &str, &str, &str); 4] = [
    (Mod::Shift, "Shift", "ShiftLeft", "mod-shift"),
    (Mod::Ctrl, "Control", "ControlLeft", "mod-ctrl"),
    (Mod::Alt, "Alt", "AltLeft", "mod-alt"),
    (Mod::Meta, "Meta", "MetaLeft", "mod-meta"),
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Held {
    #[default]
    Off,
    /// For the next key
    Once,
    /// Until it is pressed again
    Locked,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Act {
    /// Whatever the layout says
    Sign,
    Space,
    /// A key that types nothing, by its name
    Named(&'static str),
    Mod(Mod),
    Caps,
    /// The next layout
    Globe,
}

#[derive(Debug, Clone, PartialEq)]
struct Key {
    code: &'static str,
    act: Act,
    label: &'static str,
    at: Rect,
}

/// What a key does
#[derive(Debug, Clone, PartialEq)]
struct Stroke {
    key: String,
    code: &'static str,
    text: String,
}

struct Finger {
    pointer: String,
    code: &'static str,
    act: Act,
    stroke: Option<Stroke>,
    /// When it counts again
    next: Option<Instant>,
}

/// Someone resizes it: where they began, and how wide it was
struct Resize {
    from: f64,
    width: f64,
}

/// What it depends on besides
pub struct Around {
    pub layout: &'static Layout,
    pub has_globe: bool,
    /// Someone types a password.
    pub is_secret: bool,
    /// The screen that it is on, and whether that isn't clear otherwise
    pub screen: Place,
    pub is_one_of_many: bool,
}

/// What an event came to
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Done {
    pub handled: bool,
    pub captures: bool,
    pub goes_on: bool,
    /// The setting for the width
    pub width: Option<f64>,
    pub is_closed: bool,
}

#[derive(Default)]
pub struct Desk {
    pub is_open: bool,
    pub width: Option<f64>,
    pub has_functions: bool,
    /// Keys are called as on a Mac.
    pub is_mac: bool,
    held: [Held; 5],
    has_caps: bool,
    /// Waits for a letter
    accent: Option<char>,
    fingers: Vec<Finger>,
    /// Those of real keyboards that are pressed, as far as we get to know that
    real: Vec<String>,
    resize: Option<Resize>,
    /// Someone has moved it, so it isn't in the middle any more.
    is_moved: bool,
    is_drawn: bool,
    panel: Vec<Prop>,
    parts: Parts,
}

/// The keys from the left to the right, each with how wide it is
struct Rows {
    keys: Vec<Key>,
    unit: f64,
    x: f64,
    y: f64,
    height: f64,
}

impl Rows {
    fn begin(&mut self, height: f64) {
        self.y += self.height;
        (self.x, self.height) = (0.0, height * self.unit);
    }

    fn add(&mut self, units: f64, code: &'static str, act: Act, label: &'static str) {
        let gap = (self.unit * 0.05).max(1.5);
        let wide = units * self.unit;
        self.keys.push(Key {
            code,
            act,
            label,
            at: Rect {
                x: self.x + gap,
                y: self.y + gap,
                w: wide - 2.0 * gap,
                h: self.height - 2.0 * gap,
            },
        });
        self.x += wide;
    }

    fn signs(&mut self, full: &Full, row: usize) {
        for code in full::CODES[row].iter().filter(|c| full.form.has(c)) {
            self.add(1.0, code, Act::Sign, "");
        }
    }
}

const FUNCTIONS: [&str; 12] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
];

/// Where all keys are, for a letter that is so wide, and how high they are together
fn place(
    full: &Full,
    unit: f64,
    has_functions: bool,
    has_globe: bool,
    is_mac: bool,
) -> (Vec<Key>, f64) {
    let mut rows = Rows {
        keys: Vec::new(),
        unit,
        x: 0.0,
        y: 0.0,
        height: 0.0,
    };
    if has_functions {
        rows.begin(LOW);
        rows.add(1.0, "Escape", Act::Named("Escape"), "esc");
        for name in FUNCTIONS {
            rows.add(1.0, name, Act::Named(name), name);
        }
        rows.add(2.0, "Delete", Act::Named("Delete"), "⌦");
    }
    rows.begin(HIGH);
    rows.signs(full, 0);
    rows.add(2.0, "Backspace", Act::Named("Backspace"), "⌫");

    rows.begin(HIGH);
    rows.add(1.5, "Tab", Act::Named("Tab"), "⇥");
    rows.signs(full, 1);
    if !full.form.has_high_enter() {
        rows.add(1.5, "Backslash", Act::Sign, "");
    }

    rows.begin(HIGH);
    rows.add(1.75, "CapsLock", Act::Caps, "⇪");
    match full.form.has_high_enter() {
        true => {
            rows.signs(full, 2);
            rows.add(1.25, "Enter", Act::Named("Enter"), "↩");
            // It goes over two rows, as on such keyboards.
            if let Some(enter) = rows.keys.last_mut() {
                let more = HIGH * unit;
                (enter.at.y, enter.at.h) = (enter.at.y - more, enter.at.h + more);
            }
        }
        false => {
            for code in full::CODES[2].iter().filter(|c| **c != "Backslash") {
                rows.add(1.0, code, Act::Sign, "");
            }
            rows.add(2.25, "Enter", Act::Named("Enter"), "↩");
        }
    }

    rows.begin(HIGH);
    let shift = Act::Mod(Mod::Shift);
    rows.add(
        if full.form.has_high_enter() { 1.25 } else { 2.25 },
        "ShiftLeft",
        shift,
        "⇧",
    );
    for code in full::CODES[3].iter().filter(|c| full.form.has(c)) {
        if full.form.has_high_enter() || *code != "IntlBackslash" {
            rows.add(1.0, code, Act::Sign, "");
        }
    }
    let rest = UNITS - rows.x / unit;
    rows.add(rest, "ShiftRight", shift, "⇧");

    rows.begin(HIGH);
    let (ctrl, alt, meta) = match is_mac {
        true => ("⌃", "⌥", "⌘"),
        false => ("Ctrl", "Alt", "Super"),
    };
    let (alt, meta) = (
        ("AltLeft", Act::Mod(Mod::Alt), alt),
        ("MetaLeft", Act::Mod(Mod::Meta), meta),
    );
    rows.add(1.25, "ControlLeft", Act::Mod(Mod::Ctrl), ctrl);
    for (code, act, label) in if is_mac { [alt, meta] } else { [meta, alt] } {
        rows.add(1.25, code, act, label);
    }
    let third = if full.has_third() { 1.25 } else { 0.0 };
    let globe = if has_globe { 1.0 } else { 0.0 };
    let space = UNITS - 3.75 - globe - third - 3.0;
    if has_globe {
        rows.add(globe, "Globe", Act::Globe, "");
    }
    rows.add(space, "Space", Act::Space, "");
    if full.has_third() {
        rows.add(third, "AltRight", Act::Mod(Mod::Third), "AltGr");
    }
    rows.add(1.0, "ArrowLeft", Act::Named("ArrowLeft"), "←");
    rows.add(1.0, "ArrowUp", Act::Named("ArrowUp"), "↑");
    // One above the other
    if let Some(up) = rows.keys.last_mut() {
        up.at.h = (up.at.h - 2.0) / 2.0;
        let down = Key {
            code: "ArrowDown",
            act: Act::Named("ArrowDown"),
            label: "↓",
            at: Rect {
                y: up.at.y + up.at.h + 2.0,
                ..up.at
            },
        };
        rows.keys.push(down);
    }
    rows.add(1.0, "ArrowRight", Act::Named("ArrowRight"), "→");
    rows.begin(0.0);
    (rows.keys, rows.y)
}

/// How wide a letter is in a panel that is so wide
fn unit_of(width: f64) -> f64 {
    (width - 2.0 * EDGE) / UNITS
}

impl Desk {
    fn width_on(&self, screen: &Place) -> f64 {
        let most = (screen.width - 32.0).clamp(LEAST, MOST);
        self.width.unwrap_or(USUAL).clamp(LEAST, most).round()
    }

    fn keys(&self, around: &Around) -> (Vec<Key>, f64) {
        let unit = unit_of(self.width_on(&around.screen));
        let full = full::of(around.layout);
        place(
            full,
            unit,
            self.has_functions,
            around.has_globe,
            self.is_mac,
        )
    }

    /// Whether something is held here, or on a real keyboard
    fn has(&self, wanted: Mod) -> bool {
        let codes = match wanted {
            Mod::Shift => ["ShiftLeft", "ShiftRight"],
            Mod::Ctrl => ["ControlLeft", "ControlRight"],
            Mod::Alt => ["AltLeft", ""],
            Mod::Meta => ["MetaLeft", "MetaRight"],
            Mod::Third => ["AltRight", ""],
        };
        self.held[wanted as usize] != Held::Off || self.real.iter().any(|r| codes.contains(&&**r))
    }

    fn level(&self) -> Level {
        Level {
            shift: self.has(Mod::Shift),
            caps: self.has_caps,
            third: self.has(Mod::Third),
        }
    }

    // -- What keys do ------------------------------------------------------------------

    /// What a key does now. An accent does nothing before the letter that it is for.
    fn stroke(&mut self, code: &'static str, act: Act, layout: &Layout) -> Option<Stroke> {
        let text = match act {
            Act::Space => match self.accent.take() {
                Some(accent) => full::alone(accent).to_string(),
                None => " ".to_owned(),
            },
            Act::Named(key) => {
                let had_accent = self.accent.take().is_some();
                // These only take it back.
                if had_accent && matches!(key, "Backspace" | "Escape") {
                    return None;
                }
                return Some(Stroke {
                    key: key.to_owned(),
                    code,
                    text: String::new(),
                });
            }
            Act::Sign => self.sign(code, layout)?,
            Act::Mod(_) | Act::Caps | Act::Globe => return None,
        };
        let mut chars = text.chars();
        let key = match (chars.next(), chars.next()) {
            (Some(one), None) => one.to_string(),
            _ => "Unidentified".to_owned(),
        };
        Some(Stroke { key, code, text })
    }

    fn sign(&mut self, code: &str, layout: &Layout) -> Option<String> {
        let sign = full::of(layout).sign(code, self.level())?;
        // Ctrl+A isn't about text.
        if [Mod::Ctrl, Mod::Alt, Mod::Meta]
            .into_iter()
            .any(|m| self.has(m))
        {
            return Some(full::alone(sign).to_string());
        }
        let Some(accent) = self.accent.take() else {
            if full::is_accent(sign) {
                self.accent = Some(sign);
                return None;
            }
            return Some(sign.to_string());
        };
        if full::is_accent(sign) {
            // Twice the same is only one.
            self.accent = (sign != accent).then_some(sign);
            return Some(full::alone(accent).to_string());
        }
        Some(match full::compose(accent, sign) {
            Some(one) => one.to_string(),
            None => format!("{}{sign}", full::alone(accent)),
        })
    }

    fn send(&self, out: &SharedOut, kind: &str, stroke: &Stroke, repeats: bool) {
        let mut props = vec![val("key", &*stroke.key), val("code", stroke.code)];
        for (one, _, _, name) in MODS {
            flag_if(&mut props, name, self.has(one));
        }
        let is_command = [Mod::Ctrl, Mod::Alt, Mod::Meta]
            .into_iter()
            .any(|m| self.has(m));
        if kind == "keydown" && !stroke.text.is_empty() && !is_command {
            props.push(val("text", &*stroke.text));
        }
        flag_if(&mut props, "repeat", repeats);
        out.batch(|em| em.message(kind, crate::service::KEYS, &props));
    }

    /// Hold it for the next key, then for all, and then not any more.
    fn turn(&mut self, one: Mod, out: &SharedOut) {
        let held = match self.held[one as usize] {
            Held::Off => Held::Once,
            Held::Once => Held::Locked,
            Held::Locked => Held::Off,
        };
        self.hold(one, held, out);
    }

    fn hold(&mut self, one: Mod, held: Held, out: &SharedOut) {
        let old = std::mem::replace(&mut self.held[one as usize], held);
        let kind = match (old, held) {
            (Held::Off, Held::Once | Held::Locked) => "keydown",
            (Held::Once | Held::Locked, Held::Off) => "keyup",
            _ => return,
        };
        // Some shortcuts are about these keys alone.
        if let Some((_, key, code, _)) = MODS.iter().find(|m| m.0 == one) {
            let stroke = Stroke {
                key: (*key).to_owned(),
                code,
                text: String::new(),
            };
            self.send(out, kind, &stroke, false);
        }
    }

    fn release_once(&mut self, out: &SharedOut) {
        for one in [Mod::Shift, Mod::Ctrl, Mod::Alt, Mod::Meta, Mod::Third] {
            if self.held[one as usize] == Held::Once {
                self.hold(one, Held::Off, out);
            }
        }
    }

    /// Returns whether it was the key for the next layout.
    fn press(
        &mut self,
        pointer: String,
        key: &Key,
        layout: &Layout,
        out: &SharedOut,
        now: Instant,
    ) -> bool {
        self.lift(&pointer, out);
        let (code, act) = (key.code, key.act);
        match act {
            Act::Mod(one) => self.turn(one, out),
            Act::Caps => self.has_caps = !self.has_caps,
            _ => {}
        }
        let stroke = self.stroke(code, act, layout);
        if let Some(stroke) = &stroke {
            self.send(out, "keydown", stroke, false);
        }
        self.fingers.push(Finger {
            pointer,
            code,
            act,
            next: stroke.is_some().then(|| now + REPEATS_AFTER),
            stroke,
        });
        act == Act::Globe
    }

    fn lift(&mut self, pointer: &str, out: &SharedOut) {
        let Some(index) = self.fingers.iter().position(|f| f.pointer == pointer) else {
            return;
        };
        let finger = self.fingers.remove(index);
        if let Some(stroke) = &finger.stroke {
            self.send(out, "keyup", stroke, false);
        }
        // Also after an accent, for which there may have been a Shift
        if matches!(finger.act, Act::Sign | Act::Space | Act::Named(_)) {
            self.release_once(out);
        }
    }

    /// It goes away, and nothing stays pressed.
    pub fn close(&mut self, out: &SharedOut) {
        while let Some(finger) = self.fingers.first() {
            let pointer = finger.pointer.clone();
            self.lift(&pointer, out);
        }
        for one in [Mod::Shift, Mod::Ctrl, Mod::Alt, Mod::Meta, Mod::Third] {
            self.hold(one, Held::Off, out);
        }
        (self.accent, self.has_caps, self.resize) = (None, false, None);
        self.forget_real();
        if std::mem::take(&mut self.is_drawn) {
            self.parts.clear();
            self.panel.clear();
            self.is_moved = false;
            out.batch(|em| em.destroy(floating::KIND, PANEL));
        }
    }

    // -- Real keys ---------------------------------------------------------------------

    /// A key of a real keyboard, as input methods hear of it: only while something takes text, and never for a password
    pub fn hear(&mut self, code: &str, is_down: bool) {
        self.real.retain(|c| c != code);
        if is_down && self.is_open && !code.is_empty() {
            self.real.push(code.to_owned());
        }
    }

    /// Something else has the focus, so nobody says when they are released.
    pub fn forget_real(&mut self) {
        self.real.clear();
    }

    // -- What happens ------------------------------------------------------------------

    /// `None` if it is about something else.
    pub fn event(
        &mut self,
        kind: &str,
        id: &str,
        props: &[Prop],
        around: &Around,
        out: &SharedOut,
        now: Instant,
    ) -> Option<Done> {
        let pointer = || get(props, "pointer-id").unwrap_or("1").to_owned();
        let of = |name| number(props, name).unwrap_or(0.0);
        let is_primary = get(props, "button").is_none_or(|b| b == "0");
        let mut done = Done {
            handled: true,
            ..Done::default()
        };
        match (id, kind) {
            (PANEL, "close") => done.is_closed = true,
            (PANEL, "moved") => self.is_moved = true,
            (PANEL, _) => {}
            (PAD, "pointerdown") => {
                let (x, y) = (of("x"), of("y"));
                let (keys, _) = self.keys(around);
                let key = keys.iter().find(|k| k.at.distance(x, y) < 3.0);
                // Next to the keys, the panel can be moved.
                let Some(key) = key.filter(|_| is_primary) else {
                    done.handled = !is_primary;
                    return Some(done);
                };
                done.goes_on = self.press(pointer(), key, around.layout, out, now);
                done.captures = true;
            }
            (PAD, "pointerup" | "pointercancel" | "lostpointercapture") => {
                self.lift(&pointer(), out);
            }
            (GRIP, "pointerdown") if is_primary => {
                let width = self.width_on(&around.screen);
                self.resize = Some(Resize {
                    from: of("client-x"),
                    width,
                });
                done.captures = true;
            }
            (GRIP, "pointermove") => {
                if let Some(Resize { from, width }) = &self.resize {
                    // In the middle of the screen, both sides move.
                    let sides = if self.is_moved { 1.0 } else { 2.0 };
                    self.width = Some(width + sides * (of("client-x") - from));
                    self.width = Some(self.width_on(&around.screen));
                }
            }
            (GRIP, "pointerup" | "pointercancel" | "lostpointercapture") => {
                if self.resize.take().is_some() {
                    done.width = self.width;
                }
            }
            (PAD | GRIP, _) => {}
            _ => return None,
        }
        Some(done)
    }

    pub fn next(&self) -> Option<Instant> {
        self.fingers.iter().filter_map(|f| f.next).min()
    }

    pub fn wait(&mut self, out: &SharedOut, now: Instant) {
        for index in 0..self.fingers.len() {
            let finger = &mut self.fingers[index];
            if finger.next.is_some_and(|at| at <= now) {
                finger.next = Some(now + REPEATS);
                if let Some(stroke) = finger.stroke.clone() {
                    self.send(out, "keydown", &stroke, true);
                }
            }
        }
    }

    // -- What one sees -------------------------------------------------------------------

    /// What is on a key, and whether that is an accent that waits for a letter
    fn label(&self, key: &Key, around: &Around) -> (String, bool) {
        let layout = around.layout;
        let sign = match key.act {
            Act::Sign => full::of(layout).sign(key.code, self.level()),
            Act::Globe => {
                let short = layout.id.get(..2).unwrap_or(layout.id);
                return (short.to_uppercase(), false);
            }
            Act::Space => return (layout.name.to_owned(), false),
            _ => return (key.label.to_owned(), false),
        };
        let Some(sign) = sign else {
            return (String::new(), false);
        };
        if let Script::Places(label) = layout.script {
            return (label(sign).unwrap_or(sign).to_string(), false);
        }
        if full::is_accent(sign) {
            return (full::alone(sign).to_string(), true);
        }
        // Others could read from the keys what someone types.
        let accent = self.accent.filter(|_| !around.is_secret);
        let with = accent.and_then(|a| full::compose(a, sign));
        (with.unwrap_or(sign).to_string(), false)
    }

    fn key(&self, key: &Key, around: &Around, unit: f64) -> Part {
        let (label, is_accent) = self.label(key, around);
        let is_typing = matches!(key.act, Act::Sign | Act::Space);
        let is_real = self.real.iter().any(|r| r == key.code);
        let is_pressed = is_real || self.fingers.iter().any(|f| f.code == key.code);
        let held = match key.act {
            Act::Mod(one) => self.held[one as usize],
            Act::Caps if self.has_caps => Held::Locked,
            _ => Held::Off,
        };
        let look = match (is_typing, held) {
            (true, _) if is_pressed && !around.is_secret => " skin-keyboard-key-pressed",
            (true, _) => "",
            (_, Held::Locked) => " skin-keyboard-key-special skin-keyboard-key-primary",
            (_, Held::Once) => " skin-keyboard-key-special skin-keyboard-key-pressed",
            _ if is_pressed => " skin-keyboard-key-special skin-keyboard-key-pressed",
            _ => " skin-keyboard-key-special",
        };
        let color = match (key.act, held) {
            (_, Held::Locked) => "text-on-accent",
            (Act::Space, _) => "text-fg-muted",
            _ if is_accent => "text-accent",
            _ => "text-fg",
        };
        let size = match key.act {
            Act::Sign => (unit * 0.4).clamp(11.0, 26.0),
            _ if label.chars().count() == 1 => (unit * 0.36).clamp(10.0, 22.0),
            _ => (unit * 0.27).clamp(8.0, 16.0),
        };
        let Rect { x, y, w, h } = key.at;
        Part::new("view", format!("desk-key-{}", key.code), |id, page| {
            let class = format!(
                "absolute left-[{x:.1}px] top-[{y:.1}px] w-[{w:.1}px] h-[{h:.1}px] flex-row items-center \
                 justify-center overflow-clip pointer-events-none skin-keyboard-key{look}"
            );
            page.view(id, &class, |page| {
                if !label.is_empty() {
                    let class = format!("text-[{size:.0}px] {color} whitespace-nowrap select-none");
                    page.text(&format!("{id}-text"), &label, &class);
                }
            });
        })
    }

    pub fn draw(&mut self, around: &Around, out: &SharedOut) {
        let width = self.width_on(&around.screen);
        let (keys, height) = self.keys(around);
        let height = (height + 2.0 * EDGE).round();
        let screen = &around.screen;
        let floating = Floating {
            title: "Keyboard",
            width,
            height: Some(height),
            // With a phone next to it, it would be on the one that was used last.
            anchor: around.is_one_of_many.then_some(floating::Rect {
                x: screen.x + (screen.width - width) / 2.0,
                y: screen.y + screen.height - 24.0,
                width: 0.0,
                height: 0.0,
            }),
            place: "bottom",
            ..Floating::default()
        };
        let panel = floating.props();
        let mut page = Out::new(());
        if !std::mem::replace(&mut self.is_drawn, true) {
            page.put_with(floating::KIND, PANEL, &panel, |page| {
                let class = format!("{} relative", floating::CONTENT);
                page.view("desk", &class, |page| {
                    page.put("view", PAD, &pad());
                    page.put("view", GRIP, &grip());
                });
            });
            self.panel = panel;
        } else if self.panel != panel {
            page.patch(floating::KIND, PANEL, &panel);
            self.panel = panel;
        }
        let unit = unit_of(width);
        let keys = keys.iter().map(|k| self.key(k, around, unit)).collect();
        self.parts.update(PAD, keys, &mut page);
        page.send(out);
    }
}

/// What the keys are in. It gets all fingers itself, and captures them.
fn pad() -> [Prop; 3] {
    let edge = EDGE;
    let class = format!(
        "absolute left-[{edge}px] top-[{edge}px] right-[{edge}px] bottom-[{edge}px] pointer-events-auto"
    );
    let events =
        "pointerdown verbose, pointerup verbose, pointercancel verbose, lostpointercapture";
    [
        val("class", class),
        val("events", events),
        val("touch-action", "none"),
    ]
}

/// The corner that one resizes it with
fn grip() -> [Prop; 4] {
    let class =
        format!("absolute right-0 bottom-0 w-[{CORNER}px] h-[{CORNER}px] pointer-events-auto");
    [
        val("class", class),
        val("cursor", "nwse-resize"),
        val(
            "events",
            "pointerdown, pointermove, pointerup, pointercancel, lostpointercapture",
        ),
        val("touch-action", "none"),
    ]
}

/// What the menu bar has, for whoever wants it there. It is only shown by itself while the keyboard is.
pub fn tray(is_open: bool) -> Vec<Prop> {
    let (status, tooltip) = match is_open {
        true => ("active", "Hide Keyboard"),
        false => ("passive", "Show Keyboard"),
    };
    vec![
        val("app-id", "byo-keyboard"),
        val("title", "On-Screen Keyboard"),
        val("status", status),
        val("tooltip", tooltip),
    ]
}

/// The code of a key in an event, and whether it is one of a real keyboard
pub fn real_key(props: &[Prop], ours: &str) -> Option<String> {
    let keyboard = get(props, "keyboard").unwrap_or_default();
    let is_ours = keyboard.rsplit(':').next() == Some(ours);
    let code = get(props, "code").filter(|_| !is_ours && !has(props, "repeat"))?;
    Some(code.to_owned())
}

#[cfg(test)]
impl Desk {
    /// The middle of a key in the panel
    pub fn place_of(&self, code: &str, around: &Around) -> (f64, f64) {
        let (keys, _) = self.keys(around);
        let key = keys.iter().find(|k| k.code == code);
        let key = key.unwrap_or_else(|| panic!("there is no {code}"));
        (key.at.x + key.at.w / 2.0, key.at.y + key.at.h / 2.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layouts::LAYOUTS;

    #[test]
    fn keys_fill_the_rows() {
        for layout in LAYOUTS.iter() {
            for (functions, globe) in [(false, false), (true, true)] {
                let full = full::of(layout);
                let (keys, height) = place(full, 40.0, functions, globe, false);
                for key in &keys {
                    let at = key.at;
                    let is_in = at.x >= 0.0 && at.x + at.w <= 600.1 && at.y + at.h <= height;
                    assert!(is_in, "{} {} {at:?}", layout.id, key.code);
                    // None of them covers another one.
                    let (x, y) = (at.x + at.w / 2.0, at.y + at.h / 2.0);
                    let here = keys.iter().filter(|k| k.at.distance(x, y) == 0.0);
                    assert_eq!(here.count(), 1, "{} {}", layout.id, key.code);
                    let same = keys.iter().filter(|k| k.code == key.code);
                    assert_eq!(same.count(), 1, "{} {}", layout.id, key.code);
                }
                let ends = keys.iter().filter(|k| k.at.x + k.at.w > 590.0).count();
                // A high Enter key is at the end of two of them.
                let rows = 5 + usize::from(functions) - usize::from(full.form.has_high_enter());
                assert_eq!(ends, rows, "{}", layout.id);
            }
        }
    }
}

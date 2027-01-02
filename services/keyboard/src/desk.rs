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
use byo_kit::{tr, trc};

use crate::board::{Arm, Rect};
use crate::full::{self, Level};
use crate::large::{Act, Extra, Key, Shape};
use crate::layouts::{self, Layout, Script};
use crate::mods::{Held, Mod, Mods};
use crate::track::{self, Track};

/// The flags for what is held on a real keyboard meanwhile
const REAL: [(Mod, &str); 4] = [
    (Mod::Shift, "mod-shift"),
    (Mod::Ctrl, "mod-ctrl"),
    (Mod::Alt, "mod-alt"),
    (Mod::Meta, "mod-meta"),
];

pub const PANEL: &str = "keys-panel";
const PAD: &str = "desk-pad";
const GRIP: &str = "desk-grip";

/// What shows it if it isn't a panel, and the space that it takes at the bottom of the screen
const DOCK: &str = "desk-dock";
const SPACE: &str = "desk-space";
const TRACK: &str = "desk-track";
/// Above windows and the dock, but below menus
const ORDER: &str = "894000";

/// How wide the part with the letters is, in pixels
const USUAL: f64 = 660.0;
const LEAST: f64 = 420.0;
const MOST: f64 = 1200.0;
/// Around the keys, and how much of that is for the corner that one resizes it with
const EDGE: f64 = 8.0;
const CORNER: f64 = 16.0;
/// How wide that part is, compared with a letter
const UNITS: f64 = 14.5;
/// At the bottom of the screen, keys are never wider than that, and all of it is never higher than this much of the screen.
const WIDEST: f64 = 72.0;
const HIGHEST: f64 = 0.55;
/// The trackpad below the keys, compared with a letter, and the space above it
const TRACK_SIZE: (f64, f64) = (6.4, 4.0);
const TRACK_GAP: f64 = 0.25;

const REPEATS_AFTER: Duration = Duration::from_millis(420);
const REPEATS: Duration = Duration::from_millis(33);

/// Where it is
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Spot {
    /// In a panel that people can move
    #[default]
    Floating,
    /// At the bottom of the screen, where windows stay out of it
    Docked,
    /// On all of a screen, such as the lower one of a computer with two
    Screen,
}

impl Spot {
    pub fn parse(name: &str) -> Self {
        match name {
            "docked" => Self::Docked,
            "screen" => Self::Screen,
            _ => Self::Floating,
        }
    }
}

/// How large everything is
struct Sizes {
    unit: f64,
    high: f64,
    /// Of all of it
    width: f64,
    height: f64,
    /// Where the keys begin, and where the trackpad is
    keys: (f64, f64),
    track: Option<Rect>,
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
    /// Its object, unless it is the main one
    pub screen_id: Option<String>,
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
    /// Besides the letters
    pub extra: Extra,
    /// Keys are called as on a Mac.
    pub is_mac: bool,
    pub spot: Spot,
    pub has_track: bool,
    mods: Mods,
    has_caps: bool,
    /// Waits for a letter
    accent: Option<char>,
    fingers: Vec<Finger>,
    /// Those of real keyboards that are pressed, as far as we get to know that
    real: Vec<String>,
    resize: Option<Resize>,
    /// Someone has moved it, so it isn't in the middle any more.
    is_moved: bool,
    /// What it is drawn as now
    drawn: Option<Spot>,
    panel: Vec<Prop>,
    reserved: Vec<Prop>,
    padded: Vec<Prop>,
    tracked: Option<Vec<Prop>>,
    track: Track,
    parts: Parts,
}

impl Desk {
    /// How wide the part with the letters is in a panel
    fn width_on(&self, screen: &Place, shape: &Shape) -> f64 {
        let most = (screen.width - 32.0) * UNITS / shape.units();
        let most = most.clamp(LEAST, MOST);
        self.width.unwrap_or(USUAL).clamp(LEAST, most).round()
    }

    fn shape(&self, around: &Around) -> Shape {
        Shape {
            full: full::of(around.layout),
            has_functions: self.has_functions,
            extra: self.extra,
            has_globe: around.has_globe,
            is_mac: self.is_mac,
            decimal: around.layout.decimal(),
        }
    }

    fn sizes(&self, shape: &Shape, screen: &Place) -> Sizes {
        let below = match self.has_track {
            true => TRACK_SIZE.1 + 2.0 * TRACK_GAP,
            false => 0.0,
        };
        let rows = shape.rows() + below;
        let inner = screen.width - 2.0 * EDGE;
        let unit = match self.spot {
            Spot::Floating => (self.width_on(screen, shape) - 2.0 * EDGE) / UNITS,
            Spot::Docked => (inner / shape.units()).min(WIDEST),
            Spot::Screen => (inner / shape.units()).min((screen.height - 2.0 * EDGE) / rows),
        };
        let high = match self.spot {
            Spot::Docked => unit.min(screen.height * HIGHEST / rows),
            _ => unit,
        };
        let wide = unit * shape.units();
        let keys = high * shape.rows();
        let (width, height) = match self.spot {
            Spot::Floating => (
                (wide + 2.0 * EDGE).round(),
                (high * rows + 2.0 * EDGE).round(),
            ),
            Spot::Docked => (screen.width, (high * rows + 2.0 * EDGE).round()),
            Spot::Screen => (screen.width, screen.height),
        };
        let left = ((width - wide) / 2.0).round();
        let top = match self.spot {
            // What is left is above the keys, or below the trackpad, where the wrists are.
            Spot::Screen if !self.has_track => ((height - keys) / 2.0).round(),
            _ => EDGE,
        };
        // Below the space bar, which is where the letters are
        let (w, h) = (TRACK_SIZE.0 * unit, TRACK_SIZE.1 * high);
        let track = self.has_track.then(|| Rect {
            x: (left + (UNITS * unit - w) / 2.0).round(),
            y: (top + keys + TRACK_GAP * high).round(),
            w: w.round(),
            h: match self.spot {
                Spot::Screen => (height - top - keys - 2.0 * TRACK_GAP * high).min(1.6 * h),
                _ => h,
            }
            .round(),
        });
        Sizes {
            unit,
            high,
            width,
            height,
            keys: (left, top),
            track,
        }
    }

    fn keys(&self, around: &Around) -> Vec<Key> {
        let shape = self.shape(around);
        let sizes = self.sizes(&shape, &around.screen);
        shape.place(sizes.unit, sizes.high)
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
        self.mods.has(wanted) || self.real.iter().any(|r| codes.contains(&&**r))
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
            Act::Types(sign) => sign.to_string(),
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
        self.mods.flags(&mut props);
        for (one, name) in REAL {
            let has_it = props.iter().any(|p| p.key() == name);
            flag_if(&mut props, name, !has_it && self.has(one));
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
            Act::Mod(one) => self.mods.turn(one, out),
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
        if matches!(
            finger.act,
            Act::Sign | Act::Types(_) | Act::Space | Act::Named(_)
        ) {
            self.mods.release_once(out);
        }
    }

    /// It goes away, and nothing stays pressed.
    pub fn close(&mut self, out: &SharedOut) {
        while let Some(finger) = self.fingers.first() {
            let pointer = finger.pointer.clone();
            self.lift(&pointer, out);
        }
        self.mods.release_all(out);
        self.track.stop(out);
        (self.accent, self.has_caps, self.resize) = (None, false, None);
        self.forget_real();
        self.undraw(out);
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
                let keys = self.keys(around);
                let key = keys
                    .iter()
                    .find(|k| Arm::has(k.arm, k.at, x, y) || k.at.distance(x, y) < 3.0);
                // Next to the keys, the panel can be moved.
                let Some(key) = key.filter(|_| is_primary) else {
                    done.handled = !is_primary || self.spot != Spot::Floating;
                    return Some(done);
                };
                done.goes_on = self.press(pointer(), key, around.layout, out, now);
                done.captures = true;
            }
            (PAD, "pointerup" | "pointercancel" | "lostpointercapture") => {
                self.lift(&pointer(), out);
            }
            (GRIP, "pointerdown") if is_primary => {
                let width = self.width_on(&around.screen, &self.shape(around));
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
                    let shape = self.shape(around);
                    let by = sides * (of("client-x") - from) * UNITS / shape.units();
                    self.width = Some(width + by);
                    self.width = Some(self.width_on(&around.screen, &shape));
                }
            }
            (GRIP, "pointerup" | "pointercancel" | "lostpointercapture") => {
                if self.resize.take().is_some() {
                    done.width = self.width;
                }
            }
            (TRACK, _) => done.captures = self.track.event(kind, props, out, now),
            (DOCK, _) | (PAD | GRIP, _) => {}
            _ => return None,
        }
        Some(done)
    }

    pub fn next(&self) -> Option<Instant> {
        let fingers = self.fingers.iter().filter_map(|f| f.next);
        fingers.chain(self.track.next()).min()
    }

    pub fn wait(&mut self, out: &SharedOut, now: Instant) {
        self.track.wait(out, now);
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
            return (layouts::label(label(sign).unwrap_or(sign)), false);
        }
        if full::is_accent(sign) {
            return (full::alone(sign).to_string(), true);
        }
        // Others could read from the keys what someone types.
        let accent = self.accent.filter(|_| !around.is_secret);
        let with = accent.and_then(|a| full::compose(a, sign));
        (layouts::label(with.unwrap_or(sign)), false)
    }

    fn key(&self, key: &Key, around: &Around, unit: f64) -> Part {
        let (label, is_accent) = self.label(key, around);
        let is_typing = matches!(key.act, Act::Sign | Act::Types(_) | Act::Space);
        let is_real = self.real.iter().any(|r| r == key.code);
        let is_pressed = is_real || self.fingers.iter().any(|f| f.code == key.code);
        let held = match key.act {
            Act::Mod(one) => self.mods.get(one),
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
            Act::Sign | Act::Types(_) => (unit * 0.4).clamp(11.0, 26.0),
            _ if label.chars().count() == 1 => (unit * 0.36).clamp(10.0, 22.0),
            _ => (unit * 0.27).clamp(8.0, 16.0),
        };
        let Rect { x, y, w, h } = key.at;
        let name = match key.act {
            Act::Space => trc!("key", "Space"),
            Act::Globe => tr!("Next Keyboard"),
            _ => crate::draw::spoken(&label),
        };
        let name = name.to_owned();
        Part::new("view", format!("desk-key-{}", key.code), |id, page| {
            if let Some(arm) = key.arm {
                let skin = format!("skin-keyboard-key{look}");
                return crate::draw::high_key(id, (key.at, arm), (&skin, &name), page, |page| {
                    let class = format!("text-[{size:.0}px] {color} whitespace-nowrap select-none");
                    page.text(&format!("{id}-text"), &label, &class);
                });
            }
            let class = format!(
                "absolute left-[{x:.1}px] top-[{y:.1}px] w-[{w:.1}px] h-[{h:.1}px] flex-row items-center \
                 justify-center overflow-clip pointer-events-none skin-keyboard-key{look}"
            );
            crate::draw::key_view(id, &class, &name, page, |page| {
                if let Act::Mod(one) = key.act
                    && self.is_mac
                    && let Some(word) = crate::draw::word_of(one, key.at)
                {
                    let is_right = key.code.ends_with("Right");
                    return crate::draw::sign_and_word(id, &label, word, is_right, color, page);
                }
                if !label.is_empty() {
                    let class = format!("text-[{size:.0}px] {color} whitespace-nowrap select-none");
                    page.text(&format!("{id}-text"), &label, &class);
                }
            });
        })
    }

    fn undraw(&mut self, out: &SharedOut) {
        self.parts.clear();
        self.panel.clear();
        self.padded.clear();
        self.tracked = None;
        self.is_moved = false;
        let had_space = !std::mem::take(&mut self.reserved).is_empty();
        match self.drawn.take() {
            Some(Spot::Floating) => out.batch(|em| em.destroy(floating::KIND, PANEL)),
            Some(_) => out.batch(|em| {
                if had_space {
                    em.destroy("screen-inset", SPACE)?;
                }
                em.destroy("view", DOCK)
            }),
            None => {}
        }
    }

    /// The panel, or whatever it is in
    fn frame(&self, sizes: &Sizes, around: &Around) -> Vec<Prop> {
        let screen = &around.screen;
        let (width, height) = (sizes.width, sizes.height);
        if self.spot == Spot::Floating {
            let floating = Floating {
                title: tr!("Keyboard"),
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
            return floating.props();
        }
        let class = format!(
            "absolute left-0 bottom-0 w-full h-[{height:.0}px] skin-keyboard pointer-events-auto"
        );
        let mut props = vec![
            val("order", ORDER),
            val("class", class),
            // Nothing below it should get those.
            val("events", "pointerdown, scroll"),
        ];
        props.extend(around.screen_id.as_deref().map(|id| val("screen", id)));
        props
    }

    pub fn draw(&mut self, around: &Around, out: &SharedOut) {
        if self.drawn.is_some_and(|d| d != self.spot) {
            self.undraw(out);
        }
        let shape = self.shape(around);
        let sizes = self.sizes(&shape, &around.screen);
        let frame = self.frame(&sizes, around);
        let (left, top) = sizes.keys;
        let (wide, high) = (sizes.unit * shape.units(), sizes.high * shape.rows());
        let padded: Vec<Prop> = pad(Rect {
            x: left,
            y: top,
            w: wide,
            h: high,
        })
        .into();
        let mut page = Out::new(());
        let (kind, id) = match self.spot {
            Spot::Floating => (floating::KIND, PANEL),
            _ => ("view", DOCK),
        };
        let inside = match self.spot {
            Spot::Floating => format!("{} relative", floating::CONTENT),
            _ => "relative w-full h-full".to_owned(),
        };
        if self.drawn.replace(self.spot).is_none() {
            page.put_with(kind, id, &frame, |page| {
                page.view("desk", &inside, |page| {
                    page.put("view", PAD, &padded);
                    if self.spot == Spot::Floating {
                        page.put("view", GRIP, &grip());
                    }
                });
            });
        } else {
            if self.panel != frame {
                page.patch(kind, id, &frame);
            }
            if self.padded != padded {
                page.patch("view", PAD, &padded);
            }
        }
        (self.panel, self.padded) = (frame, padded);
        let tracked = sizes.track.map(|at| {
            let class = format!("{} skin-keyboard-key", crate::draw::within(at));
            Vec::from(track::props(class))
        });
        if tracked != self.tracked {
            page.patch_with("view", "desk", |page| match &tracked {
                Some(props) => page.put("view", TRACK, props),
                None => page.remove("view", TRACK),
            });
            self.tracked = tracked;
        }
        let keys = shape.place(sizes.unit, sizes.high);
        let keys = keys.iter().map(|k| self.key(k, around, sizes.unit));
        self.parts.update(PAD, keys.collect(), &mut page);
        page.send(out);
        // The screen ends above it for all others. On a screen of its own, there are none.
        if self.spot == Spot::Docked {
            let mut space = vec![val("bottom", format!("{:.0}", sizes.height))];
            space.extend(around.screen_id.as_deref().map(|id| val("screen", id)));
            if space != self.reserved {
                out.batch(|em| em.upsert("screen-inset", SPACE, &space));
                self.reserved = space;
            }
        }
    }
}

/// What the keys are in. It gets all fingers itself, and captures them.
fn pad(at: Rect) -> [Prop; 3] {
    let class = format!("{} pointer-events-auto", crate::draw::within(at));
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
        true => ("active", tr!("Hide Keyboard")),
        false => ("passive", tr!("Show Keyboard")),
    };
    vec![
        val("app-id", "byo-keyboard"),
        val("title", tr!("On-Screen Keyboard")),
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
        let keys = self.keys(around);
        let key = keys.iter().find(|k| k.code == code);
        let key = key.unwrap_or_else(|| panic!("there is no {code}"));
        (key.at.x + key.at.w / 2.0, key.at.y + key.at.h / 2.0)
    }
}

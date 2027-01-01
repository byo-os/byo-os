//! Where the keys of a computer keyboard are, with the proportions of a Mac: rows are 14½ keys wide, all gaps are the same, and
//! the arrows are at the end of the last row. Panels on a desktop and large touchscreens have them.

use crate::board::{Arm, Rect};
use crate::full::{CODES, Form, Full};
use crate::mods::Mod;

/// How wide a row is, compared with a letter
const UNITS: f64 = 14.5;
/// In Japan, those that aren't Macs have another key in the first row.
const WIDER: f64 = 15.0;
/// How high the row with F1 and so on is, compared with the others
const LOW: f64 = 0.66;
/// Between the letters and the other groups of keys
const APART: f64 = 0.3;
/// Of 19 mm from one key to the next one, 16.5 are the key.
const GAP: f64 = 0.066;

/// Which keys there are besides the letters
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Extra {
    #[default]
    None,
    /// Home, End and so on, and arrows of their own
    Navigation,
    /// Those and the keys for numbers
    Numbers,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    /// Whatever the layout says
    Sign,
    /// The same with every layout
    Types(char),
    Space,
    /// A key that types nothing, by its name
    Named(&'static str),
    Mod(Mod),
    Caps,
    /// The next layout
    Globe,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    pub code: &'static str,
    pub act: Act,
    pub label: &'static str,
    pub at: Rect,
    pub arm: Option<Arm>,
}

#[derive(Clone, Copy)]
pub struct Shape {
    pub full: &'static Full,
    pub has_functions: bool,
    pub extra: Extra,
    pub has_globe: bool,
    /// Keys are where they are on a Mac, and have its symbols.
    pub is_mac: bool,
    /// What separates whole numbers from the rest
    pub decimal: char,
}

/// The keys from the left to the right, each with how wide it is
struct Rows {
    keys: Vec<Key>,
    unit: f64,
    high: f64,
    x: f64,
    y: f64,
    height: f64,
}

impl Rows {
    fn begin(&mut self, height: f64) {
        self.y += self.height;
        (self.x, self.height) = (0.0, height * self.high);
    }

    fn add(&mut self, units: f64, code: &'static str, act: Act, label: &'static str) {
        let gap = (self.unit * GAP).max(1.5);
        let wide = units * self.unit;
        self.keys.push(Key {
            code,
            act,
            label,
            arm: None,
            at: Rect {
                x: self.x + gap,
                y: self.y + gap,
                w: wide - 2.0 * gap,
                h: self.height - 2.0 * gap,
            },
        });
        self.x += wide;
    }

    /// The last one goes on in the row below, or came from the one above.
    fn stretch(&mut self, rows_up: f64, rows_down: f64) {
        let high = self.high;
        if let Some(key) = self.keys.last_mut() {
            key.at.y -= rows_up * high;
            key.at.h += (rows_up + rows_down) * high;
        }
    }

    /// The last one, which came from the row above, goes on there up to the key before it, so that it looks like an L.
    fn reach(&mut self, before: &str) {
        let gap = 2.0 * (self.unit * GAP).max(1.5);
        let before = self.keys.iter().find(|k| k.code == before).map(|k| k.at);
        let (Some(before), Some(key)) = (before, self.keys.last_mut()) else {
            return;
        };
        let wide = key.at.x - gap - before.x - before.w;
        key.arm = (wide > 2.0).then_some(Arm {
            wide,
            high: before.h,
        });
    }

    fn named(&mut self, units: f64, code: &'static str, label: &'static str) {
        self.add(units, code, Act::Named(code), label);
    }
}

const FUNCTIONS: [&str; 12] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
];

impl Shape {
    fn main_units(&self) -> f64 {
        match (self.full.form, self.is_mac) {
            (Form::Jis, false) => WIDER,
            _ => UNITS,
        }
    }

    /// How many letters fit next to each other in all of it
    pub fn units(&self) -> f64 {
        self.main_units()
            + match self.extra {
                Extra::None => 0.0,
                Extra::Navigation => APART + 3.0,
                Extra::Numbers => 2.0 * APART + 7.0,
            }
    }

    /// The same for the rows below each other
    pub fn rows(&self) -> f64 {
        5.0 + if self.has_functions { LOW } else { 0.0 }
    }

    /// Where all keys are, for letters that are so wide and high
    pub fn place(&self, unit: f64, high: f64) -> Vec<Key> {
        let mut rows = Rows {
            keys: Vec::new(),
            unit,
            high,
            x: 0.0,
            y: 0.0,
            height: 0.0,
        };
        if self.has_functions {
            rows.begin(LOW);
            self.functions(&mut rows);
        }
        rows.begin(1.0);
        self.digits(&mut rows);
        rows.begin(1.0);
        self.upper(&mut rows);
        rows.begin(1.0);
        self.middle(&mut rows);
        rows.begin(1.0);
        self.lower(&mut rows);
        rows.begin(1.0);
        self.bottom(&mut rows);
        rows.keys
    }

    /// Another word for the same key on a Mac
    fn called(&self, mac: &'static str, other: &'static str) -> &'static str {
        if self.is_mac { mac } else { other }
    }

    fn rest(&self, rows: &Rows) -> f64 {
        self.main_units() - rows.x / rows.unit
    }

    /// To the group of keys on the right
    fn skip(&self, rows: &mut Rows, groups: f64) {
        let before = if groups > 1.0 { 3.0 + APART } else { 0.0 };
        rows.x = (self.main_units() + APART + before) * rows.unit;
    }

    fn functions(&self, rows: &mut Rows) {
        rows.named(1.5, "Escape", "esc");
        for name in FUNCTIONS {
            rows.named(1.0, name, name);
        }
        let rest = self.rest(rows);
        match self.extra {
            Extra::None => rows.named(rest, "Delete", self.called("⌦", "Del")),
            _ if self.is_mac => {
                rows.named(rest, "Eject", "⏏");
                self.skip(rows, 1.0);
                for f in ["F13", "F14", "F15"] {
                    rows.named(1.0, f, f);
                }
                if self.extra == Extra::Numbers {
                    self.skip(rows, 2.0);
                    for f in ["F16", "F17", "F18", "F19"] {
                        rows.named(1.0, f, f);
                    }
                }
            }
            _ => {
                rows.named(rest, "ContextMenu", "☰");
                self.skip(rows, 1.0);
                rows.named(1.0, "PrintScreen", "PrtSc");
                rows.named(1.0, "ScrollLock", "ScrLk");
                rows.named(1.0, "Pause", "Pause");
            }
        }
    }

    fn digits(&self, rows: &mut Rows) {
        let is_jis = self.full.form == Form::Jis;
        for code in CODES[0].iter().filter(|c| self.full.form.has(c)) {
            match *code {
                "Backquote" if is_jis && self.is_mac => {}
                "Backquote" if is_jis => rows.named(1.0, "ZenkakuHankaku", "半/全"),
                "Digit1" if is_jis && self.is_mac => rows.add(1.5, code, Act::Sign, ""),
                _ => rows.add(1.0, code, Act::Sign, ""),
            }
        }
        rows.named(self.rest(rows), "Backspace", "⌫");
        if self.extra != Extra::None {
            self.skip(rows, 1.0);
            rows.named(1.0, "Insert", self.called("help", "Ins"));
            rows.named(1.0, "Home", self.called("↖", "Home"));
            rows.named(1.0, "PageUp", self.called("⇞", "PgUp"));
        }
        if self.extra == Extra::Numbers {
            self.skip(rows, 2.0);
            rows.named(1.0, "NumLock", self.called("⌧", "Num"));
            if self.is_mac {
                rows.add(1.0, "NumpadEqual", Act::Types('='), "=");
            }
            rows.add(1.0, "NumpadDivide", Act::Types('/'), "/");
            rows.add(1.0, "NumpadMultiply", Act::Types('*'), "×");
            if !self.is_mac {
                rows.add(1.0, "NumpadSubtract", Act::Types('-'), "−");
            }
        }
    }

    fn pad(&self, rows: &mut Rows, keys: [(&'static str, char, &'static str); 3]) {
        if self.extra == Extra::Numbers {
            self.skip(rows, 2.0);
            for (code, sign, label) in keys {
                rows.add(1.0, code, Act::Types(sign), label);
            }
        }
    }

    fn upper(&self, rows: &mut Rows) {
        rows.named(1.5, "Tab", self.called("⇥", "Tab"));
        for code in CODES[1] {
            rows.add(1.0, code, Act::Sign, "");
        }
        if !self.full.form.has_high_enter() {
            rows.add(self.rest(rows), "Backslash", Act::Sign, "");
        }
        if self.extra != Extra::None {
            self.skip(rows, 1.0);
            rows.named(1.0, "Delete", self.called("⌦", "Del"));
            rows.named(1.0, "End", self.called("↘", "End"));
            rows.named(1.0, "PageDown", self.called("⇟", "PgDn"));
        }
        let keys = [
            ("Numpad7", '7', "7"),
            ("Numpad8", '8', "8"),
            ("Numpad9", '9', "9"),
        ];
        self.pad(rows, keys);
        match (self.extra, self.is_mac) {
            (Extra::Numbers, true) => rows.add(1.0, "NumpadSubtract", Act::Types('-'), "−"),
            (Extra::Numbers, false) => {
                rows.add(1.0, "NumpadAdd", Act::Types('+'), "+");
                rows.stretch(0.0, 1.0);
            }
            _ => {}
        }
    }

    fn middle(&self, rows: &mut Rows) {
        rows.add(1.75, "CapsLock", Act::Caps, self.called("⇪", "Caps"));
        for code in CODES[2].iter().filter(|c| **c != "Backslash") {
            rows.add(1.0, code, Act::Sign, "");
        }
        let has_high_enter = self.full.form.has_high_enter();
        if has_high_enter {
            rows.add(1.0, "Backslash", Act::Sign, "");
        }
        rows.named(self.rest(rows), "Enter", "↩");
        if has_high_enter {
            rows.stretch(1.0, 0.0);
            rows.reach("BracketRight");
        }
        let keys = [
            ("Numpad4", '4', "4"),
            ("Numpad5", '5', "5"),
            ("Numpad6", '6', "6"),
        ];
        self.pad(rows, keys);
        if self.extra == Extra::Numbers && self.is_mac {
            rows.add(1.0, "NumpadAdd", Act::Types('+'), "+");
        }
    }

    fn lower(&self, rows: &mut Rows) {
        let (shift, label) = (Act::Mod(Mod::Shift), self.called("⇧", "Shift"));
        let form = self.full.form;
        let wide = match form {
            _ if form.has("IntlBackslash") => 1.25,
            Form::Jis => 1.75,
            _ => 2.25,
        };
        rows.add(wide, "ShiftLeft", shift, label);
        for code in CODES[3].iter().filter(|c| form.has(c)) {
            rows.add(1.0, code, Act::Sign, "");
        }
        rows.add(self.rest(rows), "ShiftRight", shift, label);
        if self.extra != Extra::None {
            self.skip(rows, 1.0);
            rows.x += rows.unit;
            rows.named(1.0, "ArrowUp", "↑");
        }
        let keys = [
            ("Numpad1", '1', "1"),
            ("Numpad2", '2', "2"),
            ("Numpad3", '3', "3"),
        ];
        self.pad(rows, keys);
        if self.extra == Extra::Numbers {
            rows.named(1.0, "NumpadEnter", "↩");
            rows.stretch(0.0, 1.0);
        }
    }

    fn bottom(&self, rows: &mut Rows) {
        let has_third = self.full.has_third();
        let is_compact = self.extra == Extra::None;
        let (ctrl, alt, meta) = (
            (Act::Mod(Mod::Ctrl), self.called("⌃", "Ctrl")),
            (Act::Mod(Mod::Alt), self.called("⌥", "Alt")),
            (Act::Mod(Mod::Meta), self.called("⌘", "Super")),
        );
        // With more space, they are wider.
        let (small, wide) = if is_compact { (1.0, 1.25) } else { (1.25, 1.5) };
        if self.has_globe && self.is_mac {
            rows.add(1.0, "Globe", Act::Globe, "");
        }
        rows.add(
            if self.is_mac { small } else { wide },
            "ControlLeft",
            ctrl.0,
            ctrl.1,
        );
        match self.is_mac {
            true => {
                rows.add(small, "AltLeft", alt.0, alt.1);
                rows.add(wide, "MetaLeft", meta.0, meta.1);
            }
            false => {
                rows.add(small, "MetaLeft", meta.0, meta.1);
                rows.add(small, "AltLeft", alt.0, alt.1);
            }
        }
        // What comes after the space bar
        type Side = Vec<(f64, &'static str, Act, &'static str)>;
        let (mut before, mut after): (Side, Side) = (Vec::new(), Vec::new());
        match (self.full.form, self.is_mac) {
            (Form::Jis, true) => {
                before.push((1.25, "Lang2", Act::Named("Eisu"), "英数"));
                after.push((1.25, "Lang1", Act::Named("KanaMode"), "かな"));
            }
            (Form::Jis, false) => {
                before.push((1.0, "NonConvert", Act::Named("NonConvert"), "無変換"));
                after.push((1.0, "Convert", Act::Named("Convert"), "変換"));
                after.push((1.0, "KanaMode", Act::Named("KanaMode"), "かな"));
            }
            (Form::Korean, _) => {
                after.push((1.0, "Lang1", Act::Named("HangulMode"), "한/영"));
                after.push((1.0, "Lang2", Act::Named("HanjaMode"), "한자"));
            }
            _ => {}
        }
        // It is the same key, but types other signs where there are some.
        let right = match has_third {
            true => (Act::Mod(Mod::Third), self.called("⌥", "AltGr")),
            false => alt,
        };
        if self.is_mac {
            after.push((wide, "MetaRight", meta.0, meta.1));
            after.push((small, "AltRight", right.0, right.1));
        } else {
            after.push((small, "AltRight", right.0, right.1));
            if self.has_globe {
                after.push((1.0, "Globe", Act::Globe, ""));
            }
        }
        if !is_compact {
            after.push((small, "ControlRight", ctrl.0, ctrl.1));
        }
        for (units, code, act, label) in before {
            rows.add(units, code, act, label);
        }
        let taken: f64 = after.iter().map(|k| k.0).sum();
        let arrows = if is_compact { 3.0 } else { 0.0 };
        rows.add(self.rest(rows) - taken - arrows, "Space", Act::Space, "");
        for (units, code, act, label) in after {
            rows.add(units, code, act, label);
        }
        if !is_compact {
            self.skip(rows, 1.0);
        }
        rows.named(1.0, "ArrowLeft", "←");
        if is_compact {
            // One above the other
            rows.named(1.0, "ArrowUp", "↑");
            if let Some(up) = rows.keys.last_mut() {
                up.at.h = (up.at.h - 2.0) / 2.0;
                let mut down = up.clone();
                (down.code, down.act, down.label) = ("ArrowDown", Act::Named("ArrowDown"), "↓");
                down.at.y += up.at.h + 2.0;
                rows.keys.push(down);
            }
        } else {
            rows.named(1.0, "ArrowDown", "↓");
        }
        rows.named(1.0, "ArrowRight", "→");
        if self.extra == Extra::Numbers {
            self.skip(rows, 2.0);
            rows.add(2.0, "Numpad0", Act::Types('0'), "0");
            let label = if self.decimal == ',' { "," } else { "." };
            rows.add(1.0, "NumpadDecimal", Act::Types(self.decimal), label);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{full, layouts};

    #[test]
    fn keys_fill_the_rows() {
        let sizes = [Extra::None, Extra::Navigation, Extra::Numbers];
        for layout in layouts::languages().iter().chain(layouts::SOURCES.iter()) {
            for (extra, is_mac) in sizes.into_iter().flat_map(|e| [(e, true), (e, false)]) {
                let shape = Shape {
                    full: full::of(layout),
                    has_functions: is_mac,
                    extra,
                    has_globe: extra != Extra::Navigation,
                    is_mac,
                    decimal: '.',
                };
                let keys = shape.place(40.0, 40.0);
                let (width, height) = (shape.units() * 40.0, shape.rows() * 40.0);
                let name = format!("{} {extra:?} {is_mac}", layout.id);
                for key in &keys {
                    let at = key.at;
                    let is_in = at.x >= 0.0 && at.x + at.w <= width + 0.1 && at.y + at.h <= height;
                    assert!(is_in && at.w > 20.0, "{name} {} {at:?}", key.code);
                    // None of them covers another one.
                    let (x, y) = (at.x + at.w / 2.0, at.y + at.h / 2.0);
                    let here = keys.iter().filter(|k| k.at.distance(x, y) == 0.0);
                    assert_eq!(here.count(), 1, "{name} {}", key.code);
                    let same = keys.iter().filter(|k| k.code == key.code);
                    assert_eq!(same.count(), 1, "{name} {}", key.code);
                }
                // The space bar is still one.
                let space = keys.iter().find(|k| k.code == "Space").unwrap();
                assert!(space.at.w > 90.0, "{name} {:?}", space.at);
                let end = shape.main_units() * 40.0 - 10.0;
                let ends = keys
                    .iter()
                    .filter(|k| k.at.x < end && k.at.x + k.at.w > end);
                let rows = 5 + usize::from(is_mac);
                let high = usize::from(shape.full.form.has_high_enter());
                let enter = keys.iter().find(|k| k.code == "Enter").unwrap();
                assert_eq!(enter.arm.is_some(), high == 1, "{name}");
                assert_eq!(ends.count(), rows - high, "{name}");
            }
        }
    }
}

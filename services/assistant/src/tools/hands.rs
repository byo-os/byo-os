//! A pointer and keyboard for each agent, next to those of whoever is here. They can only do something in what someone has
//! allowed: the compositor looks at that for each press and key, as something else could be there by then.

use std::time::Duration;

use byo::Prop;
use byo_acp::engine::Engine;
use byo_acp::mcp::{Outcome, text as said};
use byo_acp::tools::{Access, Level, Scope};
use byo_kit::out::{SharedOut, flag, val};

use super::desk::{self, Desk, Window};
use super::{Input, Work, own, see};

/// How long it takes until programs know of something
const SOON: Duration = Duration::from_millis(60);
/// How long something has to change after it was used
const SETTLE: Duration = Duration::from_millis(300);
const LONGEST_WAIT: f64 = 10.0;
/// Longer text comes at once instead of a key for each letter.
const SHORT_TEXT: usize = 200;
const LONGEST_TEXT: usize = 20_000;

/// What they can do something in, as the compositor wants it
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Limits {
    pub within: Option<String>,
    pub without: String,
}

impl Limits {
    fn props(&self) -> Vec<Prop> {
        let mut props = vec![match &self.within {
            Some(within) => val("within", within.as_str()),
            None => Prop::remove("within"),
        }];
        props.push(val("without", self.without.as_str()));
        props
    }
}

/// `None` if it can't use anything
pub fn limits(desk: &Desk, blocked: &[String], engine: &Engine, key: u64) -> Option<Limits> {
    let without = see::secret_views(desk, blocked).join(" ");
    if engine.has_access(key, &Access::new(Scope::Desktop, Level::Control)) {
        let within = None;
        return Some(Limits { within, without });
    }
    let mut is_any = engine.grants(key).filter(|a| a.level == Level::Control);
    if !is_any.any(|a| matches!(a.scope, Scope::App { .. })) {
        return None;
    }
    let windows = desk.windows(blocked);
    let fine = windows
        .iter()
        .filter(|w| see::may_see(engine, key, w, Level::Control));
    let fine: Vec<&Window> = fine.collect();
    let mut all: Vec<String> = fine.iter().map(|w| w.view.clone()).collect();
    all.extend(desk.popups_of(&fine));
    all.sort();
    let within = Some(all.join(" "));
    Some(Limits { within, without })
}

pub struct Hands {
    key: u64,
    limits: Limits,
    /// What is held, to let go of it if nobody does
    button: Option<&'static str>,
    keys: Vec<Key>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    key: String,
    code: String,
}

impl Hands {
    fn new(key: u64, name: &str, limits: Limits, out: &SharedOut) -> Self {
        let seat = own(key, "seat");
        let mut keyboard = vec![val("seat", seat.as_str()), flag("remote")];
        keyboard.extend(
            limits
                .props()
                .into_iter()
                .filter(|p| !matches!(p, Prop::Remove { .. })),
        );
        let mut pointer = keyboard.clone();
        pointer.extend([
            val("name", byo_kit::plain::line(name, 40)),
            val("color", "#8b5cf6"),
        ]);
        out.batch(|em| {
            // What they type is meant as it is. An input method would make accents and so on from it.
            em.upsert("seat", &seat, &[flag("no-ime")])?;
            em.upsert("keyboard", &own(key, "keys"), &keyboard)?;
            em.upsert("pointer", &own(key, "pointer"), &pointer)
        });
        Self {
            key,
            limits,
            button: None,
            keys: Vec::new(),
        }
    }

    pub fn limit(&mut self, limits: &Limits, out: &SharedOut) {
        if self.limits == *limits {
            return;
        }
        self.limits = limits.clone();
        let props = limits.props();
        out.batch(|em| {
            em.patch("keyboard", &own(self.key, "keys"), &props)?;
            em.patch("pointer", &own(self.key, "pointer"), &props)
        });
    }

    fn point(&self, (x, y): (f64, f64), out: &SharedOut) {
        let to = [val("x", format!("{x:.2}")), val("y", format!("{y:.2}"))];
        out.batch(|em| em.message("point", &own(self.key, "pointer"), &to));
    }

    fn press(&mut self, button: &'static str, out: &SharedOut) {
        self.button = Some(button);
        let props = [val("button", button)];
        out.batch(|em| em.message("press", &own(self.key, "pointer"), &props));
    }

    fn release(&mut self, out: &SharedOut) {
        if let Some(button) = self.button.take() {
            let props = [val("button", button)];
            out.batch(|em| em.message("release", &own(self.key, "pointer"), &props));
        }
    }

    fn scroll(&self, dx: f64, dy: f64, out: &SharedOut) {
        let by = [val("dx", format!("{dx:.2}")), val("dy", format!("{dy:.2}"))];
        out.batch(|em| em.message("scroll", &own(self.key, "pointer"), &by));
    }

    fn mods(&self) -> Vec<Prop> {
        let held = MODS
            .iter()
            .filter(|m| self.keys.iter().any(|k| k.key == m.key));
        held.map(|m| flag(m.flag)).collect()
    }

    fn down(&mut self, key: Key, text: Option<&str>, out: &SharedOut) {
        self.keys.push(key.clone());
        let mut props = vec![val("key", key.key), val("code", key.code)];
        props.extend(text.map(|t| val("text", t)));
        props.extend(self.mods());
        out.batch(|em| em.message("keydown", &own(self.key, "keys"), &props));
    }

    /// Let go of all keys, the last one first.
    fn up(&mut self, out: &SharedOut) {
        while let Some(key) = self.keys.pop() {
            let mut props = vec![val("key", key.key), val("code", key.code)];
            props.extend(self.mods());
            out.batch(|em| em.message("keyup", &own(self.key, "keys"), &props));
        }
    }

    pub fn stop(&mut self, out: &SharedOut) {
        self.release(out);
        self.up(out);
        out.batch(|em| {
            em.destroy("pointer", &own(self.key, "pointer"))?;
            em.destroy("keyboard", &own(self.key, "keys"))?;
            em.destroy("seat", &own(self.key, "seat"))
        });
    }
}

/// Use them, as long as there is something that they may be used for.
fn with<T: Send + 'static>(
    work: &Work,
    f: impl FnOnce(&mut Hands, &SharedOut) -> T + Send + 'static,
) -> Result<T, String> {
    let key = work.key;
    work.with(move |engine, tools| {
        let limits = limits(&tools.desk, &tools.blocked, engine, key);
        let limits = limits
            .ok_or("The user hasn't allowed you to control anything. Call request_access first.")?;
        let name = engine
            .names_of(key)
            .map_or_else(String::new, |(agent, _)| agent);
        let stage = tools.stages.entry(key).or_default();
        let hands = stage
            .hands
            .get_or_insert_with(|| Hands::new(key, &name, limits.clone(), &tools.out));
        hands.limit(&limits, &tools.out);
        Ok(f(hands, &tools.out))
    })
}

fn begin(work: &Work) -> Result<(), String> {
    work.observe(desk::WINDOWS)?;
    work.observe(desk::SHOWN)
}

/// A place on the plane, from what a call says: `ref`, or `x` and `y` in the last picture
fn place(work: &Work, input: &Input, names: [&str; 3]) -> Result<(f64, f64), String> {
    let [name, x, y] = names;
    if let Some(name) = input.text(name) {
        let [x, y, width, height] = see::find(work, name, Level::Control)?;
        return Ok((x + width / 2.0, y + height / 2.0));
    }
    let (Some(x), Some(y)) = (input.number(x), input.number(y)) else {
        return Err(format!("Say where, with '{name}' or with '{x}' and '{y}'"));
    };
    let frame = work.stage(|stage| stage.frame)?;
    let frame = frame.ok_or("Take a screenshot first, as places are in pixels of the last one.")?;
    Ok(frame.place(x, y))
}

/// What is held while a pointer does something
fn hold(work: &Work, input: &Input) -> Result<(), String> {
    let keys = match input.text("modifiers") {
        Some(names) => names
            .split('+')
            .map(modifier)
            .collect::<Result<Vec<_>, _>>()?,
        None => return Ok(()),
    };
    with(work, |hands, out| {
        for key in keys {
            hands.down(key, None, out);
        }
    })
}

fn let_go(work: &Work) -> Result<(), String> {
    with(work, |hands, out| {
        hands.release(out);
        hands.up(out);
    })
}

const DONE: &str = "Done. Look at the window again to see what has changed.";

pub fn click(work: &Work, input: &Input) -> Outcome {
    begin(work)?;
    let button = match input.text("button") {
        None | Some("left") => "left",
        Some("right") => "right",
        Some("middle") => "middle",
        Some(_) => return Err("'button' has to be \"left\", \"right\" or \"middle\"".into()),
    };
    let count = input.number("count").unwrap_or(1.0).clamp(1.0, 3.0) as usize;
    let at = place(work, input, ["ref", "x", "y"])?;
    with(work, move |hands, out| hands.point(at, out))?;
    work.pause(SOON)?;
    hold(work, input)?;
    for _ in 0..count {
        with(work, move |hands, out| hands.press(button, out))?;
        work.pause(Duration::from_millis(40))?;
        with(work, |hands, out| hands.release(out))?;
    }
    let_go(work)?;
    work.pause(SETTLE)?;
    said(DONE)
}

pub fn move_pointer(work: &Work, input: &Input) -> Outcome {
    begin(work)?;
    let at = place(work, input, ["ref", "x", "y"])?;
    with(work, move |hands, out| hands.point(at, out))?;
    work.pause(SETTLE)?;
    said(DONE)
}

pub fn drag(work: &Work, input: &Input) -> Outcome {
    begin(work)?;
    let from = place(work, input, ["from_ref", "from_x", "from_y"])?;
    let to = place(work, input, ["to_ref", "to_x", "to_y"])?;
    with(work, move |hands, out| hands.point(from, out))?;
    work.pause(SOON)?;
    hold(work, input)?;
    with(work, |hands, out| hands.press("left", out))?;
    // Programs want to see that it moves.
    for step in 1..=12 {
        work.pause(Duration::from_millis(16))?;
        let part = f64::from(step) / 12.0;
        let at = (
            from.0 + (to.0 - from.0) * part,
            from.1 + (to.1 - from.1) * part,
        );
        with(work, move |hands, out| hands.point(at, out))?;
    }
    work.pause(Duration::from_millis(150))?;
    let_go(work)?;
    work.pause(SETTLE)?;
    said(DONE)
}

pub fn scroll(work: &Work, input: &Input) -> Outcome {
    begin(work)?;
    let at = place(work, input, ["ref", "x", "y"])?;
    let by = |name| input.number(name).unwrap_or(0.0).clamp(-20_000.0, 20_000.0);
    let (dx, dy) = (by("dx"), by("dy"));
    if (dx, dy) == (0.0, 0.0) {
        return Err("Say how far, with 'dx' or 'dy'".into());
    }
    with(work, move |hands, out| hands.point(at, out))?;
    work.pause(SOON)?;
    hold(work, input)?;
    with(work, move |hands, out| hands.scroll(dx, dy, out))?;
    let_go(work)?;
    work.pause(SETTLE)?;
    said(DONE)
}

/// Wait until what was typed has got to where it belongs, as what is clicked next could take the focus from that.
fn arrive(work: &Work) -> Result<(), String> {
    match work.ask("typed", &own(work.key, "keys"), Vec::new()) {
        Err(e) if e == super::GONE => Err(e),
        _ => work.pause(SETTLE),
    }
}

pub fn type_text(work: &Work, input: &Input) -> Outcome {
    let text = input.0["text"].as_str().ok_or("'text' is missing")?;
    let text = text.replace("\r\n", "\n");
    if text.chars().count() > LONGEST_TEXT {
        return Err(format!("At most {LONGEST_TEXT} characters at once"));
    }
    if text
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err("There are control characters in it. Use press_keys for keys.".into());
    }
    begin(work)?;
    // Lines and tabs are keys, as they do something else in some fields.
    for part in text.split_inclusive(['\n', '\t']) {
        let (words, key) = match part.chars().last() {
            Some('\n') => (&part[..part.len() - 1], Some("Enter")),
            Some('\t') => (&part[..part.len() - 1], Some("Tab")),
            _ => (part, None),
        };
        let words = words.to_owned();
        with(work, move |hands, out| {
            if words.len() <= SHORT_TEXT && words.is_ascii() {
                // Those that don't take text, such as a calculator, count on keys.
                for c in words.chars() {
                    let has_shift = needs_shift(c);
                    if has_shift && let Ok(shift) = modifier("Shift") {
                        hands.down(shift, None, out);
                    }
                    hands.down(plain_key(c, has_shift), Some(&c.to_string()), out);
                    hands.up(out);
                }
            } else {
                let any = Key {
                    key: "Unidentified".into(),
                    code: String::new(),
                };
                hands.down(any, Some(&words), out);
                hands.up(out);
            }
            if let Some(key) = key.and_then(named) {
                hands.down(key, None, out);
                hands.up(out);
            }
        })?;
    }
    arrive(work)?;
    said(
        "Done, if something that takes text has the focus of your pointer. Click it first otherwise.",
    )
}

pub fn press_keys(work: &Work, input: &Input) -> Outcome {
    let all: Result<Vec<_>, _> = input
        .must("keys")?
        .split_whitespace()
        .map(shortcut)
        .collect();
    let all = all?;
    if all.len() > 50 {
        return Err("At most 50 at once".into());
    }
    begin(work)?;
    for keys in all {
        with(work, move |hands, out| {
            for (key, text) in keys {
                hands.down(key, text.as_deref(), out);
            }
            hands.up(out);
        })?;
        work.pause(Duration::from_millis(30))?;
    }
    arrive(work)?;
    said(DONE)
}

pub fn wait(work: &Work, input: &Input) -> Outcome {
    let seconds = input
        .number("seconds")
        .unwrap_or(1.0)
        .clamp(0.0, LONGEST_WAIT);
    work.pause(Duration::from_secs_f64(seconds))?;
    said(format!("{seconds} seconds have passed."))
}

// Keys

struct Mod {
    names: &'static [&'static str],
    key: &'static str,
    code: &'static str,
    flag: &'static str,
}

const MODS: [Mod; 4] = [
    Mod {
        names: &["ctrl", "control"],
        key: "Control",
        code: "ControlLeft",
        flag: "mod-ctrl",
    },
    Mod {
        names: &["shift"],
        key: "Shift",
        code: "ShiftLeft",
        flag: "mod-shift",
    },
    Mod {
        names: &["alt", "option"],
        key: "Alt",
        code: "AltLeft",
        flag: "mod-alt",
    },
    Mod {
        names: &["meta", "cmd", "command", "super", "win"],
        key: "Meta",
        code: "MetaLeft",
        flag: "mod-meta",
    },
];

fn modifier(name: &str) -> Result<Key, String> {
    let small = name.trim().to_lowercase();
    let found = MODS.iter().find(|m| m.names.contains(&small.as_str()));
    let found = found.ok_or_else(|| format!("'{name}' isn't one of Ctrl, Shift, Alt and Meta"))?;
    Ok(Key {
        key: found.key.into(),
        code: found.code.into(),
    })
}

/// Keys that have a name, as in the events of browsers
const NAMED: [&str; 24] = [
    "Enter",
    "Escape",
    "Tab",
    "Backspace",
    "Delete",
    "Insert",
    "Home",
    "End",
    "PageUp",
    "PageDown",
    "ArrowUp",
    "ArrowDown",
    "ArrowLeft",
    "ArrowRight",
    "F1",
    "F2",
    "F3",
    "F4",
    "F5",
    "F6",
    "F7",
    "F8",
    "F9",
    "F10",
];
const OTHERS: [(&str, &str); 7] = [
    ("esc", "Escape"),
    ("return", "Enter"),
    ("up", "ArrowUp"),
    ("down", "ArrowDown"),
    ("left", "ArrowLeft"),
    ("right", "ArrowRight"),
    ("del", "Delete"),
];
/// The other characters on a keyboard from the U.S., with and without Shift
const SIGNS: [(char, char, &str); 21] = [
    ('1', '!', "Digit1"),
    ('2', '@', "Digit2"),
    ('3', '#', "Digit3"),
    ('4', '$', "Digit4"),
    ('5', '%', "Digit5"),
    ('6', '^', "Digit6"),
    ('7', '&', "Digit7"),
    ('8', '*', "Digit8"),
    ('9', '(', "Digit9"),
    ('0', ')', "Digit0"),
    ('-', '_', "Minus"),
    ('=', '+', "Equal"),
    ('[', '{', "BracketLeft"),
    (']', '}', "BracketRight"),
    ('\\', '|', "Backslash"),
    (';', ':', "Semicolon"),
    ('\'', '"', "Quote"),
    ('`', '~', "Backquote"),
    (',', '<', "Comma"),
    ('.', '>', "Period"),
    ('/', '?', "Slash"),
];

fn named(name: &str) -> Option<Key> {
    let other = OTHERS.iter().find(|(o, _)| o.eq_ignore_ascii_case(name));
    let name = other.map_or(name, |(_, n)| n);
    let found = NAMED
        .iter()
        .chain(&["F11", "F12"])
        .find(|n| n.eq_ignore_ascii_case(name))?;
    Some(Key {
        key: (*found).into(),
        code: (*found).into(),
    })
}

/// Whether a letter or sign is on its key only with Shift. Some programs go by the key, and not by what it types.
fn needs_shift(c: char) -> bool {
    c.is_ascii_uppercase() || SIGNS.iter().any(|(_, shifted, _)| *shifted == c)
}

/// A key with one character, and what it types
fn plain_key(c: char, has_shift: bool) -> Key {
    let code = match c {
        'a'..='z' | 'A'..='Z' => format!("Key{}", c.to_ascii_uppercase()),
        ' ' => "Space".into(),
        _ => {
            let sign = SIGNS.iter().find(|(a, b, _)| *a == c || *b == c);
            sign.map_or(String::new(), |(_, _, code)| (*code).to_owned())
        }
    };
    let key = match has_shift {
        true => c.to_uppercase().to_string(),
        false => c.to_string(),
    };
    Key { key, code }
}

/// One such as `Ctrl+Shift+S`, as keys that are pressed one after the other, and what each of them types
fn shortcut(text: &str) -> Result<Vec<(Key, Option<String>)>, String> {
    // The last one can be a plus itself.
    let (mods, last) = match text.strip_suffix("++") {
        Some(mods) => (mods, "+"),
        None if text == "+" => ("", "+"),
        None => text.rsplit_once('+').unwrap_or(("", text)),
    };
    let mods = mods.split('+').filter(|m| !m.is_empty()).map(modifier);
    let mut keys: Vec<(Key, Option<String>)> = Vec::new();
    for key in mods {
        keys.push((key?, None));
    }
    let has = |name| keys.iter().any(|(k, _)| k.key == name);
    let is_typed = !["Control", "Alt", "Meta"].into_iter().any(has);
    let mut chars = last.chars();
    let last = match (chars.next(), chars.next()) {
        (Some(c), None) => {
            // `Ctrl+S` is what people write for the key S without Shift.
            let c = if keys.is_empty() || has("Shift") {
                c
            } else {
                c.to_ascii_lowercase()
            };
            let key = plain_key(c, has("Shift"));
            let text = is_typed.then(|| key.key.clone());
            (key, text)
        }
        _ if last.eq_ignore_ascii_case("space") => {
            (plain_key(' ', false), is_typed.then(|| " ".to_owned()))
        }
        _ => match named(last).or_else(|| modifier(last).ok()) {
            // Programs know by themselves what Enter and Tab do.
            Some(key) => (key, None),
            None => {
                return Err(format!(
                    "There is no key '{last}'. Use names such as Enter, ArrowDown, F5 or a."
                ));
            }
        },
    };
    keys.push(last);
    Ok(keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_shortcuts_are() {
        let show = |text: &str| {
            let keys = shortcut(text).unwrap();
            let keys = keys
                .into_iter()
                .map(|(k, t)| format!("{}/{}/{:?}", k.key, k.code, t));
            keys.collect::<Vec<_>>().join(" ")
        };
        assert_eq!(show("a"), "a/KeyA/Some(\"a\")");
        assert_eq!(show("Ctrl+s"), "Control/ControlLeft/None s/KeyS/None");
        assert_eq!(show("Ctrl+S"), show("Ctrl+s"));
        assert_eq!(show("shift+a"), "Shift/ShiftLeft/None A/KeyA/Some(\"A\")");
        assert_eq!(show("Cmd++"), "Meta/MetaLeft/None +/Equal/None");
        assert_eq!(show("+"), "+/Equal/Some(\"+\")");
        assert_eq!(show("esc"), "Escape/Escape/None");
        assert_eq!(show("Meta"), "Meta/MetaLeft/None");
        assert!(needs_shift(':') && needs_shift('*') && needs_shift('S'));
        assert!(!needs_shift(';') && !needs_shift('8') && !needs_shift(' '));
        assert_eq!(plain_key(':', true).code, "Semicolon");
        assert!(shortcut("Ctrl+Nothing").is_err() && shortcut("Hyper+a").is_err());
    }
}

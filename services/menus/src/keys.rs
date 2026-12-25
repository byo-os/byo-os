//! Pressing keys for someone, such as `Ctrl+Shift+N`.

use byo::Prop;
use byo_kit::out::{flag, val};

#[derive(Debug, Clone, PartialEq)]
pub struct Keys {
    mods: Vec<&'static Mod>,
    key: String,
    code: String,
}

#[derive(Debug, PartialEq)]
struct Mod {
    names: [&'static str; 3],
    key: &'static str,
    code: &'static str,
    prop: &'static str,
}

static MODS: [Mod; 4] = [
    Mod {
        names: ["ctrl", "control", "strg"],
        key: "Control",
        code: "ControlLeft",
        prop: "mod-ctrl",
    },
    Mod {
        names: ["alt", "option", "opt"],
        key: "Alt",
        code: "AltLeft",
        prop: "mod-alt",
    },
    Mod {
        names: ["shift", "shift", "shift"],
        key: "Shift",
        code: "ShiftLeft",
        prop: "mod-shift",
    },
    Mod {
        names: ["meta", "super", "cmd"],
        key: "Meta",
        code: "MetaLeft",
        prop: "mod-meta",
    },
];

/// What is on the key of a sign, on a keyboard from the US
const SIGNS: [(char, char, &str); 11] = [
    (',', '<', "Comma"),
    ('.', '>', "Period"),
    ('/', '?', "Slash"),
    (';', ':', "Semicolon"),
    ('\'', '"', "Quote"),
    ('[', '{', "BracketLeft"),
    (']', '}', "BracketRight"),
    ('\\', '|', "Backslash"),
    ('-', '_', "Minus"),
    ('=', '+', "Equal"),
    ('`', '~', "Backquote"),
];

const NAMED: [(&str, &str); 17] = [
    ("enter", "Enter"),
    ("return", "Enter"),
    ("tab", "Tab"),
    ("escape", "Escape"),
    ("esc", "Escape"),
    ("space", "Space"),
    ("backspace", "Backspace"),
    ("delete", "Delete"),
    ("insert", "Insert"),
    ("home", "Home"),
    ("end", "End"),
    ("pageup", "PageUp"),
    ("pagedown", "PageDown"),
    ("up", "ArrowUp"),
    ("down", "ArrowDown"),
    ("left", "ArrowLeft"),
    ("right", "ArrowRight"),
];

/// The key and its code, and whether it needs Shift.
fn key_of(name: &str) -> Option<(String, String, bool)> {
    let lower = name.to_lowercase();
    if let Some((_, key)) = NAMED.iter().find(|(n, _)| *n == lower) {
        let text = if *key == "Space" { " " } else { key };
        return Some((text.to_owned(), (*key).to_owned(), false));
    }
    let number = lower.strip_prefix('f').and_then(|n| n.parse::<u8>().ok());
    if number.is_some_and(|n| (1..=24).contains(&n)) {
        return Some((lower.to_uppercase(), lower.to_uppercase(), false));
    }
    let mut chars = lower.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return None;
    };
    if c.is_ascii_lowercase() {
        return Some((lower, format!("Key{}", c.to_ascii_uppercase()), false));
    }
    if c.is_ascii_digit() {
        return Some((lower, format!("Digit{c}"), false));
    }
    let sign = SIGNS.iter().find(|(a, b, _)| c == *a || c == *b)?;
    Some((lower, sign.2.to_owned(), c == sign.1))
}

pub fn parse(text: &str) -> Option<Keys> {
    // The plus can be a key itself.
    let (mods, key) = match text.trim().strip_suffix("++") {
        Some(mods) => (mods, "+"),
        None if text.trim() == "+" => ("", "+"),
        None => text.trim().rsplit_once('+').unwrap_or(("", text.trim())),
    };
    let mut found = Vec::new();
    for name in mods.split('+').map(str::trim).filter(|m| !m.is_empty()) {
        let name = name.to_lowercase();
        found.push(MODS.iter().find(|m| m.names.contains(&name.as_str()))?);
    }
    let (key, code, needs_shift) = key_of(key.trim())?;
    if needs_shift && !found.contains(&&MODS[2]) {
        found.push(&MODS[2]);
    }
    let has_shift = found.contains(&&MODS[2]);
    let key = match has_shift && key.chars().count() == 1 {
        true => key.to_uppercase(),
        false => key,
    };
    Some(Keys {
        mods: found,
        key,
        code,
    })
}

impl Keys {
    /// All that has to be sent to a keyboard: whether each is pressed, or let go.
    pub fn strokes(&self) -> Vec<(bool, Vec<Prop>)> {
        let mut all = Vec::new();
        let stroke = |key: &str, code: &str, held: &[&Mod]| {
            let mut props = vec![val("key", key), val("code", code)];
            props.extend(held.iter().map(|m| flag(m.prop)));
            props
        };
        for (i, m) in self.mods.iter().enumerate() {
            all.push((true, stroke(m.key, m.code, &self.mods[..=i])));
        }
        let mut key = stroke(&self.key, &self.code, &self.mods);
        all.push((true, key.clone()));
        let types = self.key.chars().count() == 1 && self.mods.iter().all(|m| m.key == "Shift");
        if types && let Some((_, props)) = all.last_mut() {
            props.push(val("text", &*self.key));
        }
        key.truncate(2 + self.mods.len());
        all.push((false, key));
        for (i, m) in self.mods.iter().enumerate().rev() {
            all.push((false, stroke(m.key, m.code, &self.mods[..i])));
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_keys() {
        let of = |text: &str| parse(text).map(|k| (k.mods.len(), k.key, k.code));
        let key = |n, key: &str, code: &str| Some((n, key.to_owned(), code.to_owned()));
        assert_eq!(of("Ctrl+S"), key(1, "s", "KeyS"));
        assert_eq!(of("ctrl + shift + n"), key(2, "N", "KeyN"));
        assert_eq!(of("Ctrl++"), key(2, "+", "Equal"));
        assert_eq!(of("Ctrl+,"), key(1, ",", "Comma"));
        assert_eq!(of("F11"), key(0, "F11", "F11"));
        assert_eq!(of("Alt+Left"), key(1, "ArrowLeft", "ArrowLeft"));
        assert_eq!(of("Ctrl+Nothing"), None);
        assert_eq!(of("Hyper+a"), None);
        assert_eq!(of(""), None);
    }

    #[test]
    fn pressed_and_let_go() {
        let strokes = parse("Ctrl+Shift+N").unwrap().strokes();
        let text: Vec<_> = strokes
            .iter()
            .map(|(down, props)| {
                let key = byo_kit::props::get(props, "key").unwrap();
                format!("{}{key}{}", if *down { "+" } else { "-" }, props.len() - 2)
            })
            .collect();
        let expected = ["+Control1", "+Shift2", "+N2", "-N2", "-Shift1", "-Control0"];
        assert_eq!(text, expected);
    }
}

//! What is on all keys of a computer keyboard, for each of [`LAYOUTS`](crate::layouts::LAYOUTS), as on a PC with Linux.
//!
//! Accents that wait for a letter are written as the marks that combine with one, such as `\u{301}`.

use crate::layouts::{Layout, large};
use crate::tables::{COMPOSED, FULL};

/// The keys that type something, from the left to the right. Not all keyboards have the last of each row, nor the one next to
/// the left Shift key.
#[rustfmt::skip]
pub const CODES: [&[&str]; 4] = [
    &[
        "Backquote", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8", "Digit9", "Digit0",
        "Minus", "Equal", "IntlYen",
    ],
    &[
        "KeyQ", "KeyW", "KeyE", "KeyR", "KeyT", "KeyY", "KeyU", "KeyI", "KeyO", "KeyP", "BracketLeft", "BracketRight",
    ],
    &[
        "KeyA", "KeyS", "KeyD", "KeyF", "KeyG", "KeyH", "KeyJ", "KeyK", "KeyL", "Semicolon", "Quote", "Backslash",
    ],
    &[
        "IntlBackslash", "KeyZ", "KeyX", "KeyC", "KeyV", "KeyB", "KeyN", "KeyM", "Comma", "Period", "Slash", "IntlRo",
    ],
];

/// Which keys a keyboard has
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// As in the United States, with an Enter key that is as high as all others
    Ansi,
    /// As in Europe, with a high Enter key, and another one next to the left Shift key
    Iso,
    /// As in Brazil: like that, but also with another one next to the right Shift key
    Abnt,
    /// As in Japan, with keys for input methods next to a short space bar
    Jis,
    /// As in Korea: like `Ansi`, but with keys for Hangul and Hanja
    Korean,
}

/// What is held
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Level {
    pub shift: bool,
    pub caps: bool,
    /// AltGr
    pub third: bool,
}

pub struct Full {
    pub id: &'static str,
    pub form: Form,
    /// One character for each of [`CODES`], or a space if there is none: without anything, with Shift, with AltGr, and with both
    pub levels: [[&'static str; 4]; 4],
}

pub fn of(layout: &Layout) -> &'static Full {
    let found = FULL.iter().find(|f| f.id == layout.table);
    found.unwrap_or(&FULL[0])
}

impl Form {
    /// It has an Enter key that goes over two rows.
    pub fn has_high_enter(self) -> bool {
        matches!(self, Self::Iso | Self::Abnt | Self::Jis)
    }

    pub fn has(self, code: &str) -> bool {
        match code {
            "IntlBackslash" => matches!(self, Self::Iso | Self::Abnt),
            "IntlRo" => matches!(self, Self::Abnt | Self::Jis),
            "IntlYen" => self == Self::Jis,
            _ => true,
        }
    }
}

impl Full {
    fn at(&self, level: usize, row: usize, at: usize) -> Option<char> {
        let sign = self.levels[level][row].chars().nth(at);
        sign.filter(|c| *c != ' ')
    }

    /// What a key types, if there is anything
    pub fn sign(&self, code: &str, level: Level) -> Option<char> {
        let find = |row: &&[&str]| row.iter().position(|c| *c == code);
        let (row, at) = CODES
            .iter()
            .enumerate()
            .find_map(|(i, row)| Some((i, find(row)?)))?;
        if level.third {
            return self.at(2 + usize::from(level.shift), row, at);
        }
        let plain = self.at(0, row, at);
        let shifted = self.at(1, row, at);
        // Caps Lock is only about letters.
        let has_caps = level.caps && plain.is_some() && plain.and_then(large) == shifted;
        if level.shift != has_caps {
            shifted
        } else {
            plain
        }
    }

    /// Whether AltGr makes something else of any key that there is
    pub fn has_third(&self) -> bool {
        let level = Level {
            third: true,
            ..Level::default()
        };
        let codes = CODES.iter().flat_map(|row| row.iter());
        // All have some old sign there, which isn't worth a key.
        let mut codes = codes.filter(|c| **c != "IntlBackslash" && self.form.has(c));
        codes.any(|code| self.sign(code, level).is_some())
    }
}

/// Whether it waits for a letter
pub fn is_accent(sign: char) -> bool {
    matches!(sign, '\u{300}'..='\u{36f}')
}

/// How an accent looks without a letter
pub fn alone(accent: char) -> char {
    match accent {
        '\u{300}' => '`',
        '\u{301}' => '´',
        '\u{302}' => '^',
        '\u{303}' => '~',
        '\u{304}' => '¯',
        '\u{306}' => '˘',
        '\u{307}' => '˙',
        '\u{308}' => '¨',
        '\u{30a}' => '°',
        '\u{30b}' => '˝',
        '\u{30c}' => 'ˇ',
        '\u{327}' => '¸',
        '\u{328}' => '˛',
        other => other,
    }
}

/// A letter with an accent, if there is such a one
pub fn compose(accent: char, letter: char) -> Option<char> {
    let small = letter.to_lowercase().next()?;
    let (_, pairs) = COMPOSED.iter().find(|(a, _)| *a == accent)?;
    let pairs: Vec<char> = pairs.chars().collect();
    let found = pairs.chunks_exact(2).find(|p| p[0] == small)?[1];
    match letter == small {
        true => Some(found),
        false => large(found),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layouts::LAYOUTS;

    #[test]
    fn each_layout_has_all_keys() {
        for full in &FULL {
            for (i, codes) in CODES.iter().enumerate() {
                for level in full.levels {
                    assert_eq!(level[i].chars().count(), codes.len(), "{} {i}", full.id);
                }
            }
        }
        for layout in LAYOUTS.iter() {
            let full = of(layout);
            assert_eq!(full.id, layout.table, "{}", layout.id);
            // Nobody has to find a letter that there is on a phone somewhere else.
            if layout.id.contains('+') {
                continue;
            }
            let all = full.levels.concat().concat();
            let missing = |c: &char| !all.contains(*c);
            let letters = layout.rows.concat();
            let missing: String = letters.chars().filter(missing).collect();
            assert!(missing.chars().count() <= 1, "{} {missing}", layout.id);
        }
    }

    #[test]
    fn what_keys_type() {
        let of = |id| super::of(crate::layouts::find(id).unwrap());
        let german = of("de");
        let level = |shift, caps, third| Level { shift, caps, third };
        assert_eq!(german.sign("KeyY", Level::default()), Some('z'));
        assert_eq!(german.sign("KeyY", level(false, true, false)), Some('Z'));
        assert_eq!(german.sign("KeyY", level(true, true, false)), Some('z'));
        assert_eq!(german.sign("Digit2", level(false, true, false)), Some('2'));
        assert_eq!(german.sign("Minus", level(false, true, false)), Some('ß'));
        assert_eq!(german.sign("KeyQ", level(false, false, true)), Some('@'));
        assert_eq!(german.sign("KeyQ", level(true, false, true)), Some('Ω'));
        assert!(is_accent(german.sign("Equal", Level::default()).unwrap()));
        assert_eq!(german.sign("F1", Level::default()), None);
        let brazil = of("pt-br");
        assert_eq!(brazil.sign("IntlRo", Level::default()), Some('/'));
        assert!(brazil.form.has("IntlRo") && !german.form.has("IntlRo"));
        assert_eq!(of("en+dvorak").sign("KeyS", Level::default()), Some('o'));
        assert!(!of("en").has_third() && german.has_third() && of("pl").has_third());
    }

    #[test]
    fn accents() {
        assert_eq!(compose('\u{301}', 'e'), Some('é'));
        assert_eq!(compose('\u{308}', 'U'), Some('Ü'));
        assert_eq!(compose('\u{301}', 'q'), None);
        assert_eq!(alone('\u{302}'), '^');
    }
}

//! Keys: from the W3C's names to Linux' numbers, and keymaps.
//!
//! Clients get the number of a key and a keymap that says what it means. We are told what a
//! key means each time, and that may be anything: it can come from an on-screen keyboard, or
//! from someone with another layout. So the keymap learns: when a key has another meaning
//! than expected, it is changed, and sent to the clients again.

use std::collections::BTreeMap;

use smithay::input::keyboard::xkb::{self, Keycode, Keymap, Keysym};

/// The W3C's names for keys, and Linux' numbers.
const CODES: &[(&str, u32)] = &[
    ("Escape", 1),
    ("Digit1", 2),
    ("Digit2", 3),
    ("Digit3", 4),
    ("Digit4", 5),
    ("Digit5", 6),
    ("Digit6", 7),
    ("Digit7", 8),
    ("Digit8", 9),
    ("Digit9", 10),
    ("Digit0", 11),
    ("Minus", 12),
    ("Equal", 13),
    ("Backspace", 14),
    ("Tab", 15),
    ("KeyQ", 16),
    ("KeyW", 17),
    ("KeyE", 18),
    ("KeyR", 19),
    ("KeyT", 20),
    ("KeyY", 21),
    ("KeyU", 22),
    ("KeyI", 23),
    ("KeyO", 24),
    ("KeyP", 25),
    ("BracketLeft", 26),
    ("BracketRight", 27),
    ("Enter", 28),
    ("ControlLeft", 29),
    ("KeyA", 30),
    ("KeyS", 31),
    ("KeyD", 32),
    ("KeyF", 33),
    ("KeyG", 34),
    ("KeyH", 35),
    ("KeyJ", 36),
    ("KeyK", 37),
    ("KeyL", 38),
    ("Semicolon", 39),
    ("Quote", 40),
    ("Backquote", 41),
    ("ShiftLeft", 42),
    ("Backslash", 43),
    ("KeyZ", 44),
    ("KeyX", 45),
    ("KeyC", 46),
    ("KeyV", 47),
    ("KeyB", 48),
    ("KeyN", 49),
    ("KeyM", 50),
    ("Comma", 51),
    ("Period", 52),
    ("Slash", 53),
    ("ShiftRight", 54),
    ("NumpadMultiply", 55),
    ("AltLeft", 56),
    ("Space", 57),
    ("CapsLock", 58),
    ("F1", 59),
    ("F2", 60),
    ("F3", 61),
    ("F4", 62),
    ("F5", 63),
    ("F6", 64),
    ("F7", 65),
    ("F8", 66),
    ("F9", 67),
    ("F10", 68),
    ("NumLock", 69),
    ("ScrollLock", 70),
    ("Numpad7", 71),
    ("Numpad8", 72),
    ("Numpad9", 73),
    ("NumpadSubtract", 74),
    ("Numpad4", 75),
    ("Numpad5", 76),
    ("Numpad6", 77),
    ("NumpadAdd", 78),
    ("Numpad1", 79),
    ("Numpad2", 80),
    ("Numpad3", 81),
    ("Numpad0", 82),
    ("NumpadDecimal", 83),
    ("Lang5", 85),
    ("IntlBackslash", 86),
    ("F11", 87),
    ("F12", 88),
    ("IntlRo", 89),
    ("Lang3", 90),
    ("Lang4", 91),
    ("Convert", 92),
    ("KanaMode", 93),
    ("NonConvert", 94),
    ("NumpadEnter", 96),
    ("ControlRight", 97),
    ("NumpadDivide", 98),
    ("PrintScreen", 99),
    ("AltRight", 100),
    ("Home", 102),
    ("ArrowUp", 103),
    ("PageUp", 104),
    ("ArrowLeft", 105),
    ("ArrowRight", 106),
    ("End", 107),
    ("ArrowDown", 108),
    ("PageDown", 109),
    ("Insert", 110),
    ("Delete", 111),
    ("AudioVolumeMute", 113),
    ("AudioVolumeDown", 114),
    ("AudioVolumeUp", 115),
    ("Power", 116),
    ("NumpadEqual", 117),
    ("Pause", 119),
    ("NumpadComma", 121),
    ("Lang1", 122),
    ("Lang2", 123),
    ("IntlYen", 124),
    ("MetaLeft", 125),
    ("MetaRight", 126),
    ("ContextMenu", 127),
    ("BrowserStop", 128),
    ("Copy", 133),
    ("Paste", 135),
    ("Find", 136),
    ("Cut", 137),
    ("Help", 138),
    ("LaunchApp2", 140),
    ("Sleep", 142),
    ("WakeUp", 143),
    ("LaunchMail", 155),
    ("BrowserFavorites", 156),
    ("BrowserBack", 158),
    ("BrowserForward", 159),
    ("Eject", 161),
    ("MediaTrackNext", 163),
    ("MediaPlayPause", 164),
    ("MediaTrackPrevious", 165),
    ("MediaStop", 166),
    ("BrowserHome", 172),
    ("BrowserRefresh", 173),
    ("F13", 183),
    ("F14", 184),
    ("F15", 185),
    ("F16", 186),
    ("F17", 187),
    ("F18", 188),
    ("F19", 189),
    ("F20", 190),
    ("F21", 191),
    ("F22", 192),
    ("F23", 193),
    ("F24", 194),
    ("BrowserSearch", 217),
];

/// The number of a key, as xkb and X11 count them: 8 more than Linux does.
pub fn keycode(code: &str) -> Option<Keycode> {
    let (_, number) = CODES.iter().find(|(name, _)| *name == code)?;
    Some(Keycode::new(number + 8))
}

/// The other way around.
pub fn code_name(code: Keycode) -> Option<&'static str> {
    let found = CODES.iter().find(|(_, n)| n + 8 == code.raw())?;
    Some(found.0)
}

/// The W3C's name for what a key means.
pub fn key_name(symbol: Keysym) -> Option<String> {
    let name = match symbol {
        Keysym::Return | Keysym::KP_Enter => "Enter",
        Keysym::Tab | Keysym::ISO_Left_Tab => "Tab",
        Keysym::BackSpace => "Backspace",
        Keysym::Escape => "Escape",
        Keysym::Delete | Keysym::KP_Delete => "Delete",
        Keysym::Left | Keysym::KP_Left => "ArrowLeft",
        Keysym::Right | Keysym::KP_Right => "ArrowRight",
        Keysym::Up | Keysym::KP_Up => "ArrowUp",
        Keysym::Down | Keysym::KP_Down => "ArrowDown",
        Keysym::Home | Keysym::KP_Home => "Home",
        Keysym::End | Keysym::KP_End => "End",
        Keysym::Prior | Keysym::KP_Prior => "PageUp",
        Keysym::Next | Keysym::KP_Next => "PageDown",
        Keysym::Insert | Keysym::KP_Insert => "Insert",
        Keysym::Shift_L | Keysym::Shift_R => "Shift",
        Keysym::Control_L | Keysym::Control_R => "Control",
        Keysym::Alt_L | Keysym::Alt_R => "Alt",
        Keysym::Super_L | Keysym::Super_R => "Meta",
        Keysym::Menu => "ContextMenu",
        symbol => {
            let f = symbol.raw().wrapping_sub(Keysym::F1.raw());
            if f < 24 {
                return Some(format!("F{}", f + 1));
            }
            let c = char::from_u32(xkb::keysym_to_utf32(symbol))?;
            return (!c.is_control()).then(|| c.to_string());
        }
    };
    Some(name.to_owned())
}

/// What the keys mean that a keyboard doesn't have, or that differ from its layout.
#[derive(Default)]
pub struct Meanings {
    /// By key and level, which is 1 with Shift.
    learned: BTreeMap<(u32, u32), Keysym>,
    /// Keys that nothing is on, which text can be typed with.
    spare: Vec<u32>,
    /// The next one to use.
    next: usize,
}

impl Meanings {
    pub fn new(keymap: &Keymap) -> Self {
        // X11 has no keys above 255. Those with a name that mean nothing are for hardware
        // that hardly anyone has.
        let codes = (9..=255).rev().filter(|c| {
            let code = Keycode::new(*c);
            let has_name = keymap.key_get_name(code).is_some();
            has_name && keymap.num_levels_for_key(code, 0) == 0
        });
        Self {
            learned: BTreeMap::new(),
            spare: codes.collect(),
            next: 0,
        }
    }

    pub fn learn(&mut self, key: Keycode, level: u32, meaning: Keysym) {
        self.learned.insert((key.raw(), level), meaning);
    }

    /// A key that types a character, which it may have to learn. Returns whether it did.
    /// Those in `used` have to keep their meaning.
    pub fn key_for(&mut self, c: char, used: &[Keycode]) -> Option<(Keycode, bool)> {
        let symbol = match c {
            '\n' => Keysym::Return,
            '\t' => Keysym::Tab,
            c => xkb::utf32_to_keysym(c as u32),
        };
        let has = |(&(code, _), &s): (&(u32, u32), &Keysym)| {
            (s == symbol && self.spare.contains(&code)).then_some(code)
        };
        if let Some(code) = self.learned.iter().find_map(has) {
            return Some((Keycode::new(code), false));
        }
        let count = self.spare.len();
        let mut spare = (self.next..self.next + count).map(|i| (i, self.spare[i % count]));
        let (index, code) = spare.find(|(_, code)| !used.contains(&Keycode::new(*code)))?;
        self.next = index + 1;
        self.learned.insert((code, 0), symbol);
        Some((Keycode::new(code), true))
    }

    /// The keymap with what was learned.
    pub fn apply(&self, base: &Keymap) -> String {
        let mut text = base.get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1);
        let mut added = String::new();
        let mut codes: Vec<u32> = self.learned.keys().map(|(code, _)| *code).collect();
        codes.dedup();
        for code in codes {
            let key = Keycode::new(code);
            let Some(name) = base.key_get_name(key) else {
                continue;
            };
            let learned = |level| self.learned.get(&(code, level)).copied();
            let known = base.num_levels_for_key(key, 0);
            let top = self.learned.range((code, 0)..=(code, u32::MAX)).next_back();
            let count = known.max(top.map_or(0, |((_, level), _)| level + 1));
            let symbols = (0..count).map(|level| {
                let old = base.key_get_syms_by_level(key, 0, level).first().copied();
                let symbol = learned(level).or(old).unwrap_or(Keysym::NoSymbol);
                xkb::keysym_get_name(symbol)
            });
            let symbols: Vec<_> = symbols.collect();
            added += &format!("\n\treplace key <{name}> {{ [ {} ] }};", symbols.join(", "));
        }
        // They go to the end of the section with the symbols.
        let start = text.find("xkb_symbols").unwrap_or(text.len());
        if let Some(end) = text[start..].find("\n};") {
            text.insert_str(start + end, &added);
        }
        text
    }
}

/// The symbol for what a key means, as the W3C calls it.
pub fn symbol(key: &str) -> Option<Keysym> {
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => Some(xkb::utf32_to_keysym(c as u32)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keymap() -> Keymap {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let flags = xkb::KEYMAP_COMPILE_NO_FLAGS;
        Keymap::new_from_names(&context, "", "", "us", "", None, flags).unwrap()
    }

    fn compile(text: String) -> Keymap {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let flags = xkb::KEYMAP_COMPILE_NO_FLAGS;
        Keymap::new_from_string(&context, text, xkb::KEYMAP_FORMAT_TEXT_V1, flags).unwrap()
    }

    #[test]
    fn keymaps_learn() {
        let base = keymap();
        let mut meanings = Meanings::new(&base);
        let key = keycode("Digit2").unwrap();
        meanings.learn(key, 0, symbol("é").unwrap());
        let learned = compile(meanings.apply(&base));
        let mut state = xkb::State::new(&learned);
        assert_eq!(state.key_get_utf8(key), "é");
        // The rest stays.
        assert_eq!(state.key_get_utf8(keycode("Digit3").unwrap()), "3");
        state.update_key(keycode("ShiftLeft").unwrap(), xkb::KeyDirection::Down);
        assert_eq!(state.key_get_utf8(key), "@");
    }

    #[test]
    fn letters_still_have_caps_lock() {
        let base = keymap();
        let mut meanings = Meanings::new(&base);
        let key = keycode("KeyQ").unwrap();
        meanings.learn(key, 0, symbol("a").unwrap());
        meanings.learn(key, 1, symbol("A").unwrap());
        let mut state = xkb::State::new(&compile(meanings.apply(&base)));
        let caps = keycode("CapsLock").unwrap();
        state.update_key(caps, xkb::KeyDirection::Down);
        state.update_key(caps, xkb::KeyDirection::Up);
        assert_eq!(state.key_get_utf8(key), "A");
    }

    #[test]
    fn any_text_can_be_typed() {
        let base = keymap();
        let mut meanings = Meanings::new(&base);
        let keys: Vec<_> = "日本😀\n"
            .chars()
            .map(|c| meanings.key_for(c, &[]).unwrap().0)
            .collect();
        assert_eq!(meanings.key_for('本', &[]), Some((keys[1], false)));
        let state = xkb::State::new(&compile(meanings.apply(&base)));
        let text: String = keys.iter().map(|k| state.key_get_utf8(*k)).collect();
        assert_eq!(text, "日本😀\r");
    }
}

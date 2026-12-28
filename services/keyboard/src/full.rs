//! What is on all keys of a computer keyboard, for each of [`LAYOUTS`](crate::layouts::LAYOUTS), as on a PC with Linux.
//!
//! Accents that wait for a letter are written as the marks that combine with one, such as `\u{301}`.

use crate::layouts::{Layout, large};

/// The keys that type something, from the left to the right
#[rustfmt::skip]
pub const CODES: [&[&str]; 4] = [
    &[
        "Backquote", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8", "Digit9", "Digit0",
        "Minus", "Equal",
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

/// What is held
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Level {
    pub shift: bool,
    pub caps: bool,
    /// AltGr
    pub third: bool,
}

pub struct Full {
    id: &'static str,
    /// One character for each of [`CODES`], and the same with Shift. The last row can have one less.
    plain: [&'static str; 4],
    shifted: [&'static str; 4],
    /// Pairs: what a key types without anything, and with AltGr
    third: &'static str,
    /// It has a key next to the left Shift key, and a high Enter key.
    pub is_iso: bool,
}

/// The first is also for input methods, which expect such a keyboard.
#[rustfmt::skip]
static FULL: [Full; 12] = [
    Full {
        id: "en",
        plain: ["`1234567890-=", "qwertyuiop[]", "asdfghjkl;'\\", "<zxcvbnm,./"],
        shifted: ["~!@#$%^&*()_+", "QWERTYUIOP{}", "ASDFGHJKL:\"|", ">ZXCVBNM<>?"],
        third: "",
        is_iso: false,
    },
    Full {
        id: "en-gb",
        plain: ["`1234567890-=", "qwertyuiop[]", "asdfghjkl;'#", "\\zxcvbnm,./"],
        shifted: ["¬!\"£$%^&*()_+", "QWERTYUIOP{}", "ASDFGHJKL:@~", "|ZXCVBNM<>?"],
        third: "`¦4€",
        is_iso: true,
    },
    Full {
        id: "de",
        plain: ["\u{302}1234567890ß\u{301}", "qwertzuiopü+", "asdfghjklöä#", "<yxcvbnm,.-"],
        shifted: ["°!\"§$%&/()=?\u{300}", "QWERTZUIOPÜ*", "ASDFGHJKLÖÄ'", ">YXCVBNM;:_"],
        third: "2²3³7{8[9]0}ß\\q@e€+~<|mµ",
        is_iso: true,
    },
    Full {
        id: "fr",
        plain: ["²&é\"'(-è_çà)=", "azertyuiop\u{302}$", "qsdfghjklmù*", "<wxcvbn,;:!"],
        shifted: ["~1234567890°+", "AZERTYUIOP\u{308}£", "QSDFGHJKLM%µ", ">WXCVBN?./§"],
        third: "é~\"#'{([-|è`_\\ç^à@)]=}e€$¤",
        is_iso: true,
    },
    Full {
        id: "es",
        plain: ["º1234567890'¡", "qwertyuiop\u{300}+", "asdfghjklñ\u{301}ç", "<zxcvbnm,.-"],
        shifted: ["ª!\"·$%&/()=?¿", "QWERTYUIOP\u{302}*", "ASDFGHJKLÑ\u{308}Ç", ">ZXCVBNM;:_"],
        third: "º\\1|2@3#4~6¬e€\u{300}[+]\u{301}{ç}",
        is_iso: true,
    },
    Full {
        id: "pt",
        plain: ["\\1234567890'«", "qwertyuiop+\u{301}", "asdfghjklçº\u{303}", "<zxcvbnm,.-"],
        shifted: ["|!\"#$%&/()=?»", "QWERTYUIOP*\u{300}", "ASDFGHJKLÇª\u{302}", ">ZXCVBNM;:_"],
        third: "2@3£4§7{8[9]0}e€+\u{308}",
        is_iso: true,
    },
    Full {
        id: "pt-br",
        plain: ["'1234567890-=", "qwertyuiop\u{301}[", "asdfghjklç\u{303}]", "\\zxcvbnm,.;/"],
        shifted: ["\"!@#$%\u{308}&*()_+", "QWERTYUIOP\u{300}{", "ASDFGHJKLÇ\u{302}}", "|ZXCVBNM<>:?"],
        third: "1¹2²3³4£5¢6¬=§[ª]ºe€",
        is_iso: true,
    },
    Full {
        id: "it",
        plain: ["\\1234567890'ì", "qwertyuiopè+", "asdfghjklòàù", "<zxcvbnm,.-"],
        shifted: ["|!\"£$%&/()=?^", "QWERTYUIOPé*", "ASDFGHJKLç°§", ">ZXCVBNM;:_"],
        third: "e€è[+]ò@à#ì~",
        is_iso: true,
    },
    Full {
        id: "sv",
        plain: ["§1234567890+\u{301}", "qwertyuiopå\u{308}", "asdfghjklöä'", "<zxcvbnm,.-"],
        shifted: ["½!\"#¤%&/()=?\u{300}", "QWERTYUIOPÅ\u{302}", "ASDFGHJKLÖÄ*", ">ZXCVBNM;:_"],
        third: "2@3£4$7{8[9]0}+\\e€\u{308}\u{303}<|mµ",
        is_iso: true,
    },
    Full {
        id: "fi",
        plain: ["§1234567890+\u{301}", "qwertyuiopå\u{308}", "asdfghjklöä'", "<zxcvbnm,.-"],
        shifted: ["½!\"#¤%&/()=?\u{300}", "QWERTYUIOPÅ\u{302}", "ASDFGHJKLÖÄ*", ">ZXCVBNM;:_"],
        third: "2@3£4$7{8[9]0}+\\e€\u{308}\u{303}<|mµ",
        is_iso: true,
    },
    Full {
        id: "da",
        plain: ["½1234567890+\u{301}", "qwertyuiopå\u{308}", "asdfghjklæø'", "<zxcvbnm,.-"],
        shifted: ["§!\"#¤%&/()=?\u{300}", "QWERTYUIOPÅ\u{302}", "ASDFGHJKLÆØ*", ">ZXCVBNM;:_"],
        third: "2@3£4$7{8[9]0}\u{301}|e€\u{308}\u{303}<\\mµ",
        is_iso: true,
    },
    Full {
        id: "no",
        plain: ["|1234567890+\\", "qwertyuiopå\u{308}", "asdfghjkløæ'", "<zxcvbnm,.-"],
        shifted: ["§!\"#¤%&/()=?\u{300}", "QWERTYUIOPÅ\u{302}", "ASDFGHJKLØÆ*", ">ZXCVBNM;:_"],
        third: "2@3£4$7{8[9]0}\\\u{301}e€\u{308}\u{303}mµ",
        is_iso: true,
    },
];

/// Input methods get the keys of an American keyboard.
pub fn of(layout: &Layout) -> &'static Full {
    let found = FULL.iter().find(|f| f.id == layout.id);
    found.unwrap_or(&FULL[0])
}

impl Full {
    /// What a key types, if there is anything
    pub fn sign(&self, code: &str, level: Level) -> Option<char> {
        let find = |row: &&[&str]| row.iter().position(|c| *c == code);
        let (row, at) = CODES
            .iter()
            .enumerate()
            .find_map(|(i, row)| Some((i, find(row)?)))?;
        let plain = self.plain[row].chars().nth(at)?;
        if level.third {
            let pairs: Vec<char> = self.third.chars().collect();
            let pair = pairs.chunks_exact(2).find(|p| p[0] == plain);
            return pair.map(|p| p[1]);
        }
        let shifted = self.shifted[row].chars().nth(at)?;
        // Caps Lock is only about letters.
        let has_caps = level.caps && large(plain) == Some(shifted);
        Some(if level.shift != has_caps {
            shifted
        } else {
            plain
        })
    }

    pub fn has_key(&self, code: &str) -> bool {
        self.sign(code, Level::default()).is_some()
    }

    pub fn has_third(&self) -> bool {
        !self.third.is_empty()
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
        '\u{308}' => '¨',
        other => other,
    }
}

/// Letters, and what they are with an accent
const COMPOSED: [(char, &str); 5] = [
    ('\u{300}', "aàeèiìoòuùnǹ"),
    ('\u{301}', "aáeéiíoóuúyýcćnńsśzźlĺrŕ"),
    ('\u{302}', "aâeêiîoôuûcĉgĝhĥjĵsŝwŵyŷ"),
    ('\u{303}', "aãnñoõiĩuũ"),
    ('\u{308}', "aäeëiïoöuüyÿ"),
];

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
        for layout in &LAYOUTS {
            let full = of(layout);
            assert_eq!(full.id, layout.id);
            for (i, codes) in CODES.iter().enumerate() {
                let count = full.plain[i].chars().count();
                assert_eq!(count, full.shifted[i].chars().count(), "{} {i}", layout.id);
                // Only one of them has the last key.
                let all = codes.len();
                assert!(
                    count == all || (i == 3 && count + 1 == all),
                    "{} {i}",
                    layout.id
                );
            }
            // The same letters as on a phone
            for c in layout.rows.concat().chars().filter(|c| c.is_alphabetic()) {
                assert!(full.plain.concat().contains(c), "{} {c}", layout.id);
            }
            assert_eq!(full.third.chars().count() % 2, 0, "{}", layout.id);
            for pair in full.third.chars().collect::<Vec<_>>().chunks(2) {
                assert!(
                    full.plain.concat().contains(pair[0]),
                    "{} {pair:?}",
                    layout.id
                );
            }
        }
    }

    #[test]
    fn what_keys_type() {
        let german = of(&LAYOUTS[2]);
        let level = |shift, caps, third| Level { shift, caps, third };
        assert_eq!(german.sign("KeyY", Level::default()), Some('z'));
        assert_eq!(german.sign("KeyY", level(false, true, false)), Some('Z'));
        assert_eq!(german.sign("KeyY", level(true, true, false)), Some('z'));
        assert_eq!(german.sign("Digit2", level(false, true, false)), Some('2'));
        assert_eq!(german.sign("Minus", level(false, true, false)), Some('ß'));
        assert_eq!(german.sign("KeyQ", level(false, false, true)), Some('@'));
        assert_eq!(german.sign("KeyA", level(false, false, true)), None);
        assert!(is_accent(german.sign("Equal", Level::default()).unwrap()));
        assert!(!german.has_key("IntlRo") && !german.has_key("F1"));
    }

    #[test]
    fn accents() {
        assert_eq!(compose('\u{301}', 'e'), Some('é'));
        assert_eq!(compose('\u{308}', 'U'), Some('Ü'));
        assert_eq!(compose('\u{301}', 'q'), None);
        assert_eq!(alone('\u{302}'), '^');
    }
}

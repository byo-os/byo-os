//! U.S. International: an English keyboard whose quotes, `, ~ and ^ wait for a letter to put an accent on. Option, or the
//! right Alt key, has more characters. It is as in Windows and macOS, so that `don't` is still `don't`.

use crate::engine::{Composition, Engine, Key, Kind, Mode};
use byo_kit::tr_later;

static MODES: [Mode; 1] = [Mode {
    id: "international",
    name: tr_later!("U.S. International"),
    mark: "Á",
}];

/// The keys that wait, what they fit, and what that makes
const ACCENTS: [(char, &str, &str); 5] = [
    ('\'', "aeiouycAEIOUYC", "áéíóúýçÁÉÍÓÚÝÇ"),
    ('"', "aeiouyAEIOUY", "äëïöüÿÄËÏÖÜŸ"),
    ('`', "aeiouAEIOU", "àèìòùÀÈÌÒÙ"),
    ('^', "aeiouAEIOU", "âêîôûÂÊÎÔÛ"),
    ('~', "anoANO", "ãñõÃÑÕ"),
];

/// What the keys type with Option, each followed by its character
const OPTION: &str = "1¡2²3³4¤5€6¼7½8¾9‘0’-¥=×qäwåeér®tþyüuúiíoópö[«]»\\¬aásßdðlø;¶'´zæc©nñmµ,ç/¿";

/// The same with Shift, where that isn't only a capital letter. `place` has the shifted character then.
const OPTION_SHIFT: &str = "!¹$£+÷|¦:°\"¨<ÇS§C¢";

/// Keys that have nothing more with Shift
const ONLY_SMALL: &str = "RM";

#[derive(Default)]
pub struct International {
    waiting: Option<char>,
}

/// The second of each pair, for the first one
fn paired(pairs: &str, key: char) -> Option<char> {
    let mut chars = pairs.chars();
    while let (Some(one), Some(other)) = (chars.next(), chars.next()) {
        if one == key {
            return Some(other);
        }
    }
    None
}

fn with_option(place: char) -> Option<char> {
    if let Some(found) = paired(OPTION_SHIFT, place).or_else(|| paired(OPTION, place)) {
        return Some(found);
    }
    if !place.is_ascii_uppercase() || ONLY_SMALL.contains(place) {
        return None;
    }
    paired(OPTION, place.to_ascii_lowercase())?
        .to_uppercase()
        .next()
}

/// A letter with an accent, if there is one
fn accented(accent: char, letter: char) -> Option<char> {
    let (_, letters, results) = ACCENTS.iter().find(|(a, ..)| *a == accent)?;
    let at = letters.chars().position(|l| l == letter)?;
    results.chars().nth(at)
}

/// The character of a key. Caps Lock counts for letters, and is only seen in what the key means otherwise. With Shift, it
/// makes them small.
fn character(key: &Key) -> Option<char> {
    if key.key == " " {
        return Some(' ');
    }
    let place = key.place()?;
    let mut chars = key.key.chars();
    let one = chars.next().filter(|_| chars.next().is_none());
    Some(match one {
        Some(one) if one.eq_ignore_ascii_case(&place) => one,
        // It is another one with Option.
        Some(one) if !key.shift && one.is_uppercase() => place.to_ascii_uppercase(),
        _ => place,
    })
}

impl Engine for International {
    fn key(&mut self, key: &Key) -> Option<String> {
        if key.ctrl {
            return None;
        }
        if matches!(key.key.as_str(), "Backspace" | "Escape") {
            return self.waiting.take().map(|_| String::new());
        }
        let place = character(key)?;
        let typed = match key.alt {
            true => with_option(place)?,
            false => place,
        };
        let is_accent = !key.alt && ACCENTS.iter().any(|(a, ..)| *a == typed);
        let Some(accent) = self.waiting else {
            if is_accent {
                // Whoever holds one gets it once.
                self.waiting = (!key.repeats).then_some(typed);
                return Some(String::new());
            }
            // The app gets the key itself, if it means the same.
            let is_same = key.key.chars().eq([typed]);
            return (!is_same).then(|| typed.to_string());
        };
        if is_accent && key.repeats {
            return Some(String::new());
        }
        self.waiting = None;
        Some(match accented(accent, typed) {
            _ if typed == ' ' => accent.to_string(),
            Some(letter) => letter.to_string(),
            None => format!("{accent}{typed}"),
        })
    }

    fn finish(&mut self) -> String {
        self.waiting.take().map(String::from).unwrap_or_default()
    }

    fn clear(&mut self) {
        self.waiting = None;
    }

    fn composition(&self) -> Composition {
        let mut composition = Composition::default();
        let text = self.waiting.map(String::from).unwrap_or_default();
        composition.push(&text, Kind::Dead);
        composition
    }

    fn takes_option(&self) -> bool {
        true
    }

    fn takes_screen_keys(&self) -> bool {
        false
    }

    fn mode(&self) -> &'static Mode {
        &MODES[0]
    }

    fn modes(&self) -> &'static [Mode] {
        &MODES
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::{key, type_in};

    fn typed(text: &str) -> String {
        let mut engine = International::default();
        let done = type_in(&mut engine, text);
        done + &engine.finish()
    }

    fn option(name: &str) -> Option<String> {
        International::default().key(&Key {
            alt: true,
            ..key(name)
        })
    }

    #[test]
    fn accents() {
        assert_eq!(typed("caf'e"), "café");
        assert_eq!(typed("'c\"u`a^o~n"), "çüàôñ");
        assert_eq!(typed("'C\"U`A^O~N"), "ÇÜÀÔÑ");
        for (accent, letters, results) in ACCENTS {
            assert_eq!(letters.chars().count(), results.chars().count(), "{accent}");
        }
    }

    #[test]
    fn caps_lock_and_shift() {
        let mut engine = International::default();
        let key = Key {
            shift: true,
            ..key("a")
        };
        assert_eq!(character(&key), Some('a'));
        engine.key(&self::key("'"));
        assert_eq!(engine.key(&key).as_deref(), Some("á"));
    }

    #[test]
    fn letters_that_do_not_fit() {
        assert_eq!(typed("don't"), "don't");
        assert_eq!(typed("it's \"The"), "it's \"The");
        assert_eq!(typed("~/ ^2"), "~/ ^2");
        // Two of them are two.
        assert_eq!(typed("''``"), "''``");
        assert_eq!(typed("'\"a"), "'\"a");
    }

    #[test]
    fn accents_alone() {
        assert_eq!(typed("' \" ` ^ ~ a"), "'\"`^~a");
        assert_eq!(typed("a  b"), "a  b");
        // What comes next has nothing to do with it.
        assert_eq!(typed("'<Enter>"), "'\n");
        assert_eq!(typed("'"), "'");
    }

    #[test]
    fn dropping_an_accent() {
        assert_eq!(typed("'<Backspace>e"), "e");
        assert_eq!(typed("'<Escape>e"), "e");
        // They are for the app otherwise.
        let mut engine = International::default();
        assert_eq!(engine.key(&key("Backspace")), None);
        assert_eq!(engine.key(&key("Escape")), None);
    }

    #[test]
    fn what_is_shown() {
        let mut engine = International::default();
        assert_eq!(engine.key(&key("'")), Some(String::new()));
        let shown = engine.composition();
        assert_eq!((shown.text.as_str(), shown.cursor), ("'", 1));
        assert_eq!(shown.spans(), "0-1 dead");
        // Holding it changes nothing.
        let held = Key {
            repeats: true,
            ..key("'")
        };
        assert_eq!(engine.key(&held), Some(String::new()));
        assert_eq!(engine.key(&key("e")), Some("é".into()));
        assert!(engine.composition().is_empty());
        assert_eq!(engine.key(&held), Some(String::new()));
        assert!(engine.composition().is_empty());
    }

    #[test]
    fn option_has_more() {
        for (keys, text) in [
            ("e", "é"),
            ("E", "É"),
            ("s", "ß"),
            ("S", "§"),
            ("5", "€"),
            ("!", "¹"),
            ("1", "¡"),
            ("'", "´"),
            ("\"", "¨"),
            ("/", "¿"),
            ("<", "Ç"),
            ("\\", "¬"),
            ("L", "Ø"),
        ] {
            assert_eq!(option(keys).as_deref(), Some(text), "{keys}");
        }
        // The layout of the system may have something there.
        assert_eq!(
            (option("f"), option("R"), option("Left")),
            (None, None, None)
        );
        // With an accent before it
        let mut engine = International::default();
        engine.key(&key("'"));
        let more = Key {
            alt: true,
            ..key("5")
        };
        assert_eq!(engine.key(&more), Some("'€".into()));
    }

    #[test]
    fn on_other_keyboards() {
        let mut engine = International::default();
        // The key that is Z on an American keyboard, but not on a German one
        let german = Key {
            key: "y".into(),
            ..key("z")
        };
        assert_eq!(engine.key(&german), Some("z".into()));
        // The system has accents, too, and may have used them already.
        let accent = Key {
            key: "Dead".into(),
            ..key("'")
        };
        assert_eq!(engine.key(&accent), Some(String::new()));
        let letter = Key {
            key: "é".into(),
            ..key("e")
        };
        assert_eq!(engine.key(&letter), Some("é".into()));
    }

    #[test]
    fn caps_lock_is_for_letters() {
        let mut engine = International::default();
        let locked = |name: &str, code: &str| Key {
            key: name.into(),
            code: code.into(),
            ..Key::default()
        };
        assert_eq!(engine.key(&locked("E", "KeyE")), None);
        engine.key(&locked("'", "Quote"));
        assert_eq!(engine.key(&locked("E", "KeyE")), Some("É".into()));
    }

    #[test]
    fn shortcuts_are_left_alone() {
        let mut engine = International::default();
        assert_eq!(engine.key(&key("C-'")), None);
        assert!(engine.composition().is_empty());
    }
}

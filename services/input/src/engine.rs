//! What all ways to type have in common: a key goes in, and what is being composed, what is done and what can be
//! chosen comes out. Nothing in here knows about windows, seats or the protocol.

use std::ops::Range;

use crate::words::Words;

/// A key that was pressed
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Key {
    /// What it means and which one it is, as in the W3C's `key` and `code`
    pub key: String,
    pub code: String,
    pub shift: bool,
    pub ctrl: bool,
    /// Option, or the Alt key that is for characters, which only those get that want it
    pub alt: bool,
    /// It is held.
    pub repeats: bool,
}

impl Key {
    /// The character that it types. In layouts without Latin letters, it is that of an English one.
    pub fn typed(&self) -> Option<char> {
        let mut chars = self.key.chars();
        let one = chars.next().filter(|_| chars.next().is_none())?;
        match one {
            ' '..='~' => Some(one),
            _ => self.place(),
        }
    }

    /// What is at its place on an English keyboard, for layouts that are about places. Caps Lock doesn't matter.
    pub fn place(&self) -> Option<char> {
        const OTHERS: [(&str, char, char); 21] = [
            ("Backquote", '`', '~'),
            ("Digit1", '1', '!'),
            ("Digit2", '2', '@'),
            ("Digit3", '3', '#'),
            ("Digit4", '4', '$'),
            ("Digit5", '5', '%'),
            ("Digit6", '6', '^'),
            ("Digit7", '7', '&'),
            ("Digit8", '8', '*'),
            ("Digit9", '9', '('),
            ("Digit0", '0', ')'),
            ("Minus", '-', '_'),
            ("Equal", '=', '+'),
            ("BracketLeft", '[', '{'),
            ("BracketRight", ']', '}'),
            ("Backslash", '\\', '|'),
            ("Semicolon", ';', ':'),
            ("Quote", '\'', '"'),
            ("Comma", ',', '<'),
            ("Period", '.', '>'),
            ("Slash", '/', '?'),
        ];
        let letter = self.code.strip_prefix("Key").and_then(|l| l.chars().next());
        if let Some(letter) = letter.filter(char::is_ascii_uppercase) {
            return Some(match self.shift {
                true => letter,
                false => letter.to_ascii_lowercase(),
            });
        }
        let found = OTHERS.iter().find(|(code, ..)| *code == self.code);
        found.map(|(_, plain, shifted)| if self.shift { *shifted } else { *plain })
    }

    /// The number of a candidate, from 0
    pub fn number(&self) -> Option<usize> {
        let digit = self.key.parse::<usize>().ok();
        let digit = match self.shift {
            true => digit,
            false => digit.or_else(|| self.code.strip_prefix("Digit")?.parse().ok()),
        };
        digit.filter(|d| (1..=9).contains(d)).map(|d| d - 1)
    }
}

/// What a part of what is being composed is, as `spans` says it
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Raw,
    Converted,
    Active,
    /// An accent that waits for its letter
    Dead,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Raw => "raw",
            Self::Converted => "converted",
            Self::Active => "active",
            Self::Dead => "dead",
        }
    }
}

/// Text that isn't finished. Places in it are in characters.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Composition {
    pub text: String,
    pub cursor: usize,
    pub spans: Vec<(Range<usize>, Kind)>,
}

impl Composition {
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Add a part at the end, which the caret is after then.
    pub fn push(&mut self, text: &str, kind: Kind) {
        let count = text.chars().count();
        if count > 0 {
            let start = self.text.chars().count();
            self.text.push_str(text);
            self.spans.push((start..start + count, kind));
            self.cursor = start + count;
        }
    }

    /// As in the protocol
    pub fn spans(&self) -> String {
        let parts = self.spans.iter();
        let parts = parts.map(|(r, kind)| format!("{}-{} {}", r.start, r.end, kind.name()));
        parts.collect::<Vec<_>>().join(", ")
    }
}

/// Something that can be chosen
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Item {
    pub text: String,
    pub note: Option<String>,
}

/// What someone can choose from
#[derive(Debug, Clone, PartialEq)]
pub struct Choices {
    pub items: Vec<Item>,
    /// None for what is only offered
    pub current: Option<usize>,
    /// How many are shown at once
    pub size: usize,
    /// Below each other, with their notes
    pub is_vertical: bool,
    /// The character of the composition that they are for
    pub at: usize,
}

impl Choices {
    /// The page that is shown, and how many there are
    pub fn page(&self) -> (usize, usize) {
        let size = self.size.max(1);
        (
            self.current.unwrap_or(0) / size,
            self.items.len().div_ceil(size),
        )
    }

    /// Those on it
    pub fn shown(&self) -> Range<usize> {
        let start = self.page().0 * self.size;
        start..(start + self.size).min(self.items.len())
    }
}

/// The next or last one of `count`, around the ends
pub fn step(at: usize, count: usize, forwards: bool) -> usize {
    match forwards {
        _ if count == 0 => 0,
        true => (at + 1) % count,
        false => (at + count - 1) % count,
    }
}

/// The first one of the next or last page of so many. At the ends, nothing changes.
pub fn turn(at: usize, count: usize, size: usize, forwards: bool) -> usize {
    let page = at / size;
    match forwards {
        true if (page + 1) * size < count => (page + 1) * size,
        false if page > 0 => (page - 1) * size,
        _ => at,
    }
}

/// One of several ways that an engine can be in, such as hiragana or katakana
#[derive(Debug, PartialEq, Eq)]
pub struct Mode {
    pub id: &'static str,
    pub name: &'static str,
    /// A character for it
    pub mark: &'static str,
}

/// What people can choose in the settings
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// Offer words while someone still types them.
    pub predicts: bool,
    /// The space bar types one that is as wide as other characters in Japanese.
    pub has_wide_spaces: bool,
    /// Shift alone changes between Chinese and English.
    pub shift_switches: bool,
    /// Punctuation in Chinese is that of Chinese.
    pub has_wide_punctuation: bool,
    /// Remember what was chosen.
    pub learns: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            predicts: true,
            has_wide_spaces: true,
            shift_switches: true,
            has_wide_punctuation: true,
            learns: true,
        }
    }
}

/// A way to type
pub trait Engine {
    /// Something was pressed. Returns text that is finished, which can be empty, or None if the key isn't for it. In that
    /// case, what is composed is finished first, and the app gets the key.
    fn key(&mut self, key: &Key) -> Option<String>;

    /// Shift was pressed and released with nothing in between. Returns text that is finished.
    fn tap_shift(&mut self) -> String {
        String::new()
    }

    /// Everything as it is. Nothing is being composed any more.
    fn finish(&mut self) -> String;

    /// The same, but the text has gone elsewhere already.
    fn clear(&mut self);

    fn composition(&self) -> Composition;

    fn choices(&self) -> Option<Choices> {
        None
    }

    /// Choose one with the pointer. Returns text that is finished.
    fn choose(&mut self, _index: usize) -> String {
        String::new()
    }

    /// Show the next page, or the last one.
    fn turn(&mut self, _forwards: bool) {}

    /// Whether keys with Option can be for it. For all others, those are shortcuts, or characters of the system.
    fn takes_option(&self) -> bool {
        false
    }

    /// Whether it is about the keys on the screen, too, or only about real ones.
    fn takes_screen_keys(&self) -> bool {
        true
    }

    fn mode(&self) -> &'static Mode;

    fn modes(&self) -> &'static [Mode];

    /// Returns text that is finished.
    fn set_mode(&mut self, _id: &str) -> String {
        String::new()
    }

    /// Someone wants something that needs a dictionary, and there is none.
    fn misses_words(&self) -> bool {
        false
    }

    fn set_words(&mut self, _words: &Words) {}

    fn set_options(&mut self, _options: &Options) {}
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Keys as people would write them: `nihao`, `<Space>`, `<S-Left>`, `<C-j>`
    pub fn keys(text: &str) -> Vec<Key> {
        let mut keys = Vec::new();
        let mut rest = text;
        while let Some(first) = rest.chars().next() {
            let end = rest.find('>').filter(|end| first == '<' && *end > 1);
            let name = match end {
                Some(end) => &rest[1..end],
                None => &rest[..first.len_utf8()],
            };
            rest = &rest[end.map_or(name.len(), |end| end + 1)..];
            keys.push(key(name));
        }
        keys
    }

    pub fn key(name: &str) -> Key {
        let mut key = Key::default();
        let mut name = name;
        while let Some((held, rest)) = name
            .split_once('-')
            .filter(|(h, r)| matches!(*h, "S" | "C") && !r.is_empty())
        {
            key.shift |= held == "S";
            key.ctrl |= held == "C";
            name = rest;
        }
        let name = match name {
            "Left" | "Right" | "Up" | "Down" => format!("Arrow{name}"),
            "Space" => " ".into(),
            other => other.to_owned(),
        };
        const SHIFTED: &str = "!1@2#3$4%5^6&7*8(9)0_-+={[}]|\\:;\"'<,>.?/~`";
        const CODES: [(char, &str); 11] = [
            ('-', "Minus"),
            ('=', "Equal"),
            ('[', "BracketLeft"),
            (']', "BracketRight"),
            ('\\', "Backslash"),
            (';', "Semicolon"),
            ('\'', "Quote"),
            (',', "Comma"),
            ('.', "Period"),
            ('/', "Slash"),
            ('`', "Backquote"),
        ];
        let mut chars = name.chars();
        if let (Some(one), None) = (chars.next(), chars.next()) {
            let shifted: Vec<char> = SHIFTED.chars().collect();
            let plain = shifted.chunks_exact(2).find(|pair| pair[0] == one);
            key.shift |= plain.is_some() || one.is_ascii_uppercase();
            let plain = plain.map_or(one, |pair| pair[1]);
            key.code = match plain {
                ' ' => "Space".into(),
                '0'..='9' => format!("Digit{plain}"),
                _ if plain.is_ascii_alphabetic() => format!("Key{}", plain.to_ascii_uppercase()),
                _ => {
                    let code = CODES.iter().find(|(c, _)| *c == plain);
                    code.map_or(String::new(), |(_, code)| (*code).to_owned())
                }
            };
        } else {
            key.code = name.clone();
        }
        key.key = name;
        key
    }

    /// Type something, and return what has arrived in the text. Keys that the engine doesn't want do what they
    /// do without it.
    pub fn type_in(engine: &mut dyn Engine, text: &str) -> String {
        let mut done = String::new();
        for key in keys(text) {
            match key.key.as_str() {
                "Shift" => done.push_str(&engine.tap_shift()),
                _ => match engine.key(&key) {
                    Some(text) => done.push_str(&text),
                    None => {
                        done.push_str(&engine.finish());
                        match key.key.as_str() {
                            "Enter" => done.push('\n'),
                            one if one.chars().count() == 1 => done.push_str(one),
                            _ => {}
                        }
                    }
                },
            }
        }
        done
    }

    /// What can be chosen on the page that is shown, with the current one in brackets
    pub fn offered(engine: &dyn Engine) -> String {
        let Some(choices) = engine.choices() else {
            return String::new();
        };
        let text = |i: usize| match choices.current == Some(i) {
            true => format!("[{}]", choices.items[i].text),
            false => choices.items[i].text.clone(),
        };
        choices.shown().map(text).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn keys_of_other_layouts() {
        let key = Key {
            key: "ф".into(),
            code: "KeyA".into(),
            ..Key::default()
        };
        assert_eq!(key.typed(), Some('a'));
        let key = Key {
            key: "q".into(),
            code: "KeyA".into(),
            ..Key::default()
        };
        assert_eq!((key.typed(), key.place()), (Some('q'), Some('a')));
        // Caps Lock
        let key = Key {
            key: "A".into(),
            code: "KeyA".into(),
            ..Key::default()
        };
        assert_eq!((key.typed(), key.place()), (Some('A'), Some('a')));
        assert_eq!(super::tests::key("!").place(), Some('!'));
        assert_eq!(super::tests::key("Enter").typed(), None);
        assert_eq!(super::tests::key("3").number(), Some(2));
        assert_eq!(super::tests::key("0").number(), None);
    }

    #[test]
    fn pages() {
        assert_eq!((step(0, 3, false), step(2, 3, true)), (2, 0));
        assert_eq!(turn(3, 20, 9, true), 9);
        assert_eq!(turn(12, 20, 9, true), 18);
        assert_eq!(turn(18, 20, 9, true), 18);
        assert_eq!(turn(12, 20, 9, false), 0);
        assert_eq!(turn(4, 20, 9, false), 4);
        let choices = Choices {
            items: vec![Item::default(); 20],
            current: Some(19),
            size: 9,
            is_vertical: true,
            at: 0,
        };
        assert_eq!((choices.page(), choices.shown()), ((2, 3), 18..20));
    }

    #[test]
    fn spans_are_in_characters() {
        let mut composition = Composition::default();
        composition.push("私は", Kind::Converted);
        composition.push("", Kind::Raw);
        composition.push("日本語", Kind::Active);
        assert_eq!(composition.spans(), "0-2 converted, 2-5 active");
        assert_eq!(composition.cursor, 5);
    }
}

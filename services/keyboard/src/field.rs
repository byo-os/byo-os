//! What has the focus, and what is known about the text there.

use crate::board::{Enter, Purpose};

/// How much of the text before the caret matters
const MOST: usize = 200;

/// Something that takes text and has the focus
#[derive(Debug, Clone)]
pub struct Field {
    pub target: String,
    /// What the app calls it, if something else draws it
    pub made_as: Option<String>,
    pub seat: String,
    pub purpose: Purpose,
    /// The text before the caret, as far as we know it. `None` if nobody says what it is.
    pub before: Option<String>,
    /// It says what is in it, so it is one of ours, whose caret can be moved with messages.
    pub has_text: bool,
    pub has_lines: bool,
    /// What it has said about its return key
    pub enter: Option<Enter>,
    /// What begins with a capital letter by itself
    pub capitals: Capitals,
    /// Its words can be wrong, so they can be suggested and corrected. That of a name can't.
    pub spells: bool,
    pub corrects: bool,
}

/// What begins with a capital letter, as the field says it with `capitals`
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Capitals {
    None,
    #[default]
    Sentences,
    /// Such as in names
    Words,
    /// All letters are, such as in a code
    All,
}

impl Capitals {
    /// Also with the names that `autocapitalize` has in HTML
    pub fn parse(name: &str) -> Self {
        match name {
            "none" | "off" => Self::None,
            "words" => Self::Words,
            "all" | "characters" => Self::All,
            _ => Self::Sentences,
        }
    }
}

impl Field {
    pub fn new(target: &str, seat: &str, purpose: Purpose) -> Self {
        Self {
            target: target.to_owned(),
            made_as: None,
            seat: seat.to_owned(),
            purpose,
            before: None,
            has_text: false,
            has_lines: false,
            enter: None,
            capitals: Capitals::default(),
            spells: true,
            corrects: !matches!(purpose, Purpose::Search),
        }
    }

    /// Nobody may see what is typed there.
    pub fn is_secret(&self) -> bool {
        self.purpose == Purpose::Password
    }

    pub fn enter(&self) -> Enter {
        self.enter.unwrap_or(match self.purpose {
            Purpose::Search => Enter::Search,
            Purpose::Url => Enter::Go,
            _ => Enter::Return,
        })
    }

    /// Sentences are written there, which begin with a capital letter and end with a full stop.
    pub fn has_sentences(&self) -> bool {
        self.purpose == Purpose::Text && self.has_text
    }

    /// What it says is from before our last keys, which haven't arrived there yet.
    pub fn is_behind(&self, before: &str) -> bool {
        /// More than that aren't on their way at once.
        const KEYS: usize = 4;
        let Some(ours) = self.before.as_deref().filter(|ours| *ours != before) else {
            return false;
        };
        // Both are cut off at the start, but not at the same place.
        let is_cut = before.chars().count() >= MOST;
        let is_same =
            |old: &str| old == before || is_cut && (before.ends_with(old) || old.ends_with(before));
        let mut ends = ours.char_indices().rev().take(KEYS);
        ends.any(|(i, _)| is_same(&ours[..i]))
    }

    pub fn hear(&mut self, before: &str) {
        let start = before.char_indices().rev().nth(MOST - 1);
        let last = &before[start.map_or(0, |(i, _)| i)..];
        self.before = Some(last.to_owned());
    }

    /// Something was typed, which the field says itself a bit later.
    pub fn typed(&mut self, text: &str) {
        if let Some(before) = &mut self.before {
            before.push_str(text);
        }
    }

    pub fn deleted(&mut self) {
        if let Some(before) = &mut self.before {
            before.pop();
        }
    }

    /// Whether the next letter is a capital one
    pub fn is_at_start(&self) -> bool {
        let Some(before) = self.before.as_deref().filter(|_| self.has_sentences()) else {
            return false;
        };
        match self.capitals {
            Capitals::None => false,
            Capitals::Sentences => is_start(before),
            Capitals::Words => before.chars().next_back().is_none_or(is_between_words),
            Capitals::All => true,
        }
    }

    /// Whether another space means the end of the sentence
    pub fn can_end(&self) -> bool {
        let before = self.before.as_deref().unwrap_or_default();
        let mut last = before.chars().rev();
        self.has_sentences()
            && last.next() == Some(' ')
            && last.next().is_some_and(|c| {
                c.is_alphanumeric() || matches!(c, ')' | '"' | '”' | '’' | '\'' | '»')
            })
    }
}

/// Whether another word begins after it, also within a name, such as Anne-Marie
fn is_between_words(last: char) -> bool {
    last.is_whitespace() || matches!(last, '-' | '–' | '(' | '"' | '“' | '„' | '«' | '/')
}

fn is_start(before: &str) -> bool {
    let line = before.trim_end_matches([' ', '\u{a0}']);
    if line.is_empty() || line.ends_with('\n') {
        return true;
    }
    // Without a space, it can be the middle of an address or a number.
    let has_space = line.len() < before.len();
    let end = line.trim_end_matches(['"', '”', '’', '\'', '»', ')']);
    // Quotes that open come before the first letter.
    let opened = line.trim_end_matches(['"', '“', '„', '«', '‘', '(', '¿', '¡']);
    let ends = |text: &str| text.ends_with(['.', '!', '?', '…']);
    if opened.len() < line.len() {
        let rest = opened.trim_end_matches(' ');
        let is_apart = rest.len() < opened.len();
        return rest.is_empty()
            || rest.ends_with('\n')
            || (is_apart && ends(rest))
            || (has_space && ends(end));
    }
    has_space && ends(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(before: &str) -> Field {
        let mut field = Field::new("a:f", "c:s", Purpose::Text);
        field.has_text = true;
        field.hear(before);
        field
    }

    #[test]
    fn sentences() {
        for start in [
            "",
            "Hello. ",
            "Hello!  ",
            "Hello.\n",
            "Hello\n",
            "He said “No.” ",
            "Hello. “",
            "¿",
            "“",
        ] {
            assert!(field(start).is_at_start(), "{start:?}");
        }
        for middle in ["Hello", "Hello ", "Hello.", "3.", "Hello, ", "He said “"] {
            assert!(!field(middle).is_at_start(), "{middle:?}");
        }
        let mut other = field("");
        other.purpose = Purpose::Email;
        assert!(!other.is_at_start());
        assert!(!Field::new("a:f", "c:s", Purpose::Text).is_at_start());
    }

    #[test]
    fn what_is_heard_too_late() {
        let mut one = field("reall");
        one.typed("y");
        assert!(one.is_behind("reall") && one.is_behind("rea"));
        assert!(!one.is_behind("really") && !one.is_behind("really ") && !one.is_behind(""));
        let long = "é".repeat(MOST);
        let mut one = field(&long);
        one.typed("y");
        assert!(one.is_behind(&long));
        assert!(!one.is_behind(&format!("{}y", "é".repeat(MOST - 1))));
    }

    #[test]
    fn other_capitals() {
        let starts = |capitals: &str, before: &str| {
            let mut field = field(before);
            field.capitals = Capitals::parse(capitals);
            field.is_at_start()
        };
        assert!(!starts("none", ""));
        for before in ["", "Ana ", "Ana-", "Ana ("] {
            assert!(starts("words", before), "{before:?}");
        }
        assert!(!starts("words", "Ana") && !starts("words", "Ana’"));
        assert!(starts("characters", "AB") && starts("all", ""));
        assert!(!starts("sentences", "Ana ") && starts("whatever", ""));
    }

    #[test]
    fn two_spaces() {
        assert!(field("word ").can_end() && field("(word) ").can_end());
        for other in ["", " ", "word", "word. ", "word  ", "word, "] {
            assert!(!field(other).can_end(), "{other:?}");
        }
    }

    #[test]
    fn it_follows_what_is_typed() {
        let mut field = field("Hi");
        field.typed(". ");
        assert!(field.is_at_start());
        field.deleted();
        field.deleted();
        assert_eq!(field.before.as_deref(), Some("Hi"));
        field.hear(&"é".repeat(500));
        assert_eq!(field.before.unwrap().chars().count(), MOST);
    }

    #[test]
    fn return_keys() {
        let enter = |purpose| Field::new("a:f", "c:s", purpose).enter();
        assert_eq!(enter(Purpose::Search), Enter::Search);
        assert_eq!(enter(Purpose::Url), Enter::Go);
        assert_eq!(enter(Purpose::Text), Enter::Return);
    }
}

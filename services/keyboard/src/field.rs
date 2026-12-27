//! What has the focus, and what is known about the text there.

use crate::board::{Enter, Purpose};

/// How much of the text before the caret matters
const MOST: usize = 200;

/// Something that takes text and has the focus
#[derive(Debug, Clone, Default)]
pub struct Field {
    pub target: String,
    pub seat: String,
    pub purpose: Purpose,
    /// The text before the caret, as far as we know it. `None` if nobody says what it is.
    pub before: Option<String>,
    /// It says what is in it, so it is one of ours, whose caret can be moved with messages.
    pub has_text: bool,
    pub has_lines: bool,
    /// What it has said about its return key
    pub enter: Option<Enter>,
    /// It wants no capital letters by itself.
    pub is_small: bool,
}

impl Field {
    pub fn new(target: &str, seat: &str, purpose: Purpose) -> Self {
        Self {
            target: target.to_owned(),
            seat: seat.to_owned(),
            purpose,
            ..Self::default()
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

    /// Whether the next letter begins a sentence
    pub fn is_at_start(&self) -> bool {
        self.has_sentences() && !self.is_small && self.before.as_deref().is_some_and(is_start)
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

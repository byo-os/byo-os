//! What input methods write. Windows puts all text into a field that nobody sees, and this says what is new in it. A field that has
//! nothing unfinished in it is emptied soon after.

#[derive(Debug, Default)]
pub struct Draft {
    /// How much of the text in the field the engine has already
    said: usize,
    /// The engine shows this, and an input method still changes it.
    unfinished: Vec<u16>,
    is_composing: bool,
    /// Nobody wants what is in the field any more, until it is empty.
    is_dropped: bool,
}

/// What the engine doesn't know yet
#[derive(Debug, Default, PartialEq, Eq)]
pub struct New {
    pub finished: Vec<u16>,
    /// It is from an input method, not from a key.
    pub is_composed: bool,
    /// The unfinished text and the caret in it, if that has changed. Empty text takes it away.
    pub unfinished: Option<(Vec<u16>, usize)>,
}

impl Draft {
    pub fn is_composing(&self) -> bool {
        self.is_composing
    }

    pub fn begin(&mut self) {
        self.is_composing = true;
    }

    /// Look at the text in the field. `part` is where an unfinished one begins, and how long it is.
    pub fn read(&mut self, text: &[u16], part: Option<(usize, usize)>, caret: usize) -> New {
        let was_composing = std::mem::replace(&mut self.is_composing, part.is_some());
        if self.is_dropped {
            self.is_dropped = !text.is_empty();
            self.said = text.len();
            self.is_composing = false;
            return New::default();
        }
        let (start, end) = match part {
            Some((start, length)) => {
                let start = start.min(text.len());
                (start, start.saturating_add(length).min(text.len()))
            }
            None => (text.len(), text.len()),
        };
        let finished = text[self.said.min(start)..start].to_vec();
        self.said = start;
        let unfinished = text[start..end].to_vec();
        let has_any = !unfinished.is_empty() || !self.unfinished.is_empty();
        self.unfinished.clone_from(&unfinished);
        let caret = caret.saturating_sub(start).min(unfinished.len());
        New {
            finished,
            is_composed: was_composing,
            unfinished: has_any.then_some((unfinished, caret)),
        }
    }

    /// Something else takes text now. Returns what was unfinished, if an input method is in the middle of something.
    pub fn end(&mut self) -> Option<Vec<u16>> {
        if !self.is_composing {
            return None;
        }
        self.is_composing = false;
        self.is_dropped = true;
        Some(std::mem::take(&mut self.unfinished))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn new(finished: &str, is_composed: bool, unfinished: Option<(&str, usize)>) -> New {
        New {
            finished: units(finished),
            is_composed,
            unfinished: unfinished.map(|(text, caret)| (units(text), caret)),
        }
    }

    #[test]
    fn letters_come_once() {
        let mut draft = Draft::default();
        assert_eq!(draft.read(&units("a"), None, 1), new("a", false, None));
        // It wasn't emptied yet.
        assert_eq!(draft.read(&units("ab"), None, 2), new("b", false, None));
        assert_eq!(draft.read(&[], None, 0), new("", false, None));
        assert_eq!(draft.read(&units("c"), None, 1), new("c", false, None));
    }

    #[test]
    fn words_are_finished_later() {
        let mut draft = Draft::default();
        draft.begin();
        assert!(draft.is_composing());
        let first = draft.read(&units("か"), Some((0, 1)), 1);
        assert_eq!(first, new("", false, Some(("か", 1))).composed());
        let second = draft.read(&units("漢字"), Some((0, 2)), 1);
        assert_eq!(second, new("", true, Some(("漢字", 1))));
        let done = draft.read(&units("漢字"), None, 2);
        assert_eq!(done, new("漢字", true, Some(("", 0))));
        assert!(!draft.is_composing());
        assert_eq!(draft.read(&units("漢字"), None, 2), new("", false, None));
    }

    #[test]
    fn a_syllable_begins_while_the_last_one_is_still_there() {
        let mut draft = Draft::default();
        draft.begin();
        draft.read(&units("가"), Some((0, 1)), 1);
        let next = draft.read(&units("가나"), Some((1, 1)), 2);
        assert_eq!(next, new("가", true, Some(("나", 1))));
        let done = draft.read(&units("가나"), None, 2);
        assert_eq!(done, new("나", true, Some(("", 0))));
    }

    #[test]
    fn what_was_dropped_never_comes() {
        let mut draft = Draft::default();
        assert_eq!(draft.end(), None);
        draft.begin();
        draft.read(&units("か"), Some((0, 1)), 1);
        assert_eq!(draft.end(), Some(units("か")));
        assert_eq!(draft.read(&units("か"), Some((0, 1)), 1), New::default());
        assert_eq!(draft.read(&[], None, 0), New::default());
        assert_eq!(draft.read(&units("a"), None, 1), new("a", false, None));
    }

    #[test]
    fn wrong_places_do_no_harm() {
        let mut draft = Draft::default();
        draft.begin();
        let all = draft.read(&units("a"), Some((7, usize::MAX)), 99);
        assert_eq!(all.unfinished, None);
        assert_eq!(all.finished, units("a"));
    }

    impl New {
        fn composed(mut self) -> Self {
            self.is_composed = true;
            self
        }
    }
}

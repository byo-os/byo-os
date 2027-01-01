//! Korean: letters become syllables. A syllable is in the text as soon as another one starts, or anything else is
//! pressed, so only the last one is being composed.

use crate::engine::{Composition, Engine, Key, Kind, Mode};
use crate::hangul::{self, Letter, Syllable};
use byo_kit::tr_later;

static MODES: [Mode; 1] = [Mode {
    id: "hangul",
    name: tr_later!("Hangul"),
    mark: "한",
}];

pub struct Korean {
    has_three_sets: bool,
    syllable: Syllable,
}

impl Korean {
    pub fn new(has_three_sets: bool) -> Self {
        Self {
            has_three_sets,
            syllable: Syllable::default(),
        }
    }
}

impl Engine for Korean {
    fn key(&mut self, key: &Key) -> Option<String> {
        if key.ctrl {
            return None;
        }
        if key.key == "Backspace" {
            return self.syllable.pop().then(String::new);
        }
        let place = key.place()?;
        if !self.has_three_sets {
            let letter = hangul::two_sets(place)?;
            return Some(self.syllable.push(letter).unwrap_or_default());
        }
        let done = match hangul::three_sets(place)? {
            hangul::Key::Letter(Letter::Vowel(letter)) => self.syllable.push_vowel_after(letter),
            hangul::Key::Letter(letter) => self.syllable.push(letter),
            hangul::Key::Symbol(symbol) => {
                let mut done = self.finish();
                done.push(symbol);
                Some(done)
            }
        };
        Some(done.unwrap_or_default())
    }

    fn finish(&mut self) -> String {
        std::mem::take(&mut self.syllable).text()
    }

    fn clear(&mut self) {
        self.syllable = Syllable::default();
    }

    fn composition(&self) -> Composition {
        let mut composition = Composition::default();
        composition.push(&self.syllable.text(), Kind::Raw);
        composition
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

    #[test]
    fn words() {
        let mut korean = Korean::new(false);
        assert_eq!(type_in(&mut korean, "gksrnrdj"), "한국");
        assert_eq!(korean.composition().text, "어");
        assert_eq!(type_in(&mut korean, " dlfma.<Enter>"), "어 이름.\n");
        assert!(korean.composition().is_empty());
        assert_eq!(type_in(&mut korean, "123"), "123");
    }

    #[test]
    fn backspace() {
        let mut korean = Korean::new(false);
        assert_eq!(type_in(&mut korean, "gks<Backspace>"), "");
        assert_eq!(korean.composition().text, "하");
        type_in(&mut korean, "<Backspace><Backspace>");
        assert!(korean.composition().is_empty());
        // It is for what is before the caret now.
        assert_eq!(korean.key(&key("Backspace")), None);
    }

    #[test]
    fn caps_lock_changes_nothing() {
        let mut korean = Korean::new(false);
        let locked = Key {
            shift: false,
            ..key("R")
        };
        assert_eq!(korean.key(&locked), Some(String::new()));
        assert_eq!(korean.composition().text, "ㄱ");
        assert_eq!(korean.key(&key("C-c")), None);
    }

    #[test]
    fn three_sets() {
        let mut korean = Korean::new(true);
        assert_eq!(type_in(&mut korean, "mfskgwJ "), "한글1 ");
        assert_eq!(type_in(&mut korean, "jfs."), "안.");
    }
}

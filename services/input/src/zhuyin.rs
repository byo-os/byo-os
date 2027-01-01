//! Chinese by the phonetic letters of Taiwan, zhuyin or bopomofo, on a keyboard with the standard layout (Dachen).
//!
//! A syllable ends with its tone, for which the space bar is the first one. What is there becomes characters by itself.
//! As the digits have letters on them, other characters can only be chosen once someone asks for them, with the space
//! bar or the down arrow.

use byo_conversion::zhuyin::{Zhuyin as Letters, place};

use crate::engine::{Choices, Composition, Engine, Item, Key, Kind, Mode, Options, step, turn};
use crate::pinyin::{ENGLISH, MOST, PAGE};
use crate::punctuation::on_zhuyin;
use crate::words::{Candidate, ChineseWords, Words};
use byo_kit::tr_later;

static MODES: [Mode; 2] = [
    Mode {
        id: "chinese",
        name: tr_later!("Chinese"),
        mark: "注",
    },
    ENGLISH,
];

/// What someone chose for some of the letters
struct Chosen {
    text: String,
    letters: usize,
}

#[derive(Default)]
pub struct Zhuyin {
    words: Option<ChineseWords>,
    options: Options,
    is_english: bool,
    letters: Letters,
    chosen: Vec<Chosen>,
    /// What the whole syllables after that are, as far as anyone can tell
    guess: String,
    found: Vec<Candidate>,
    current: usize,
    is_open: bool,
}

/// Where a character is in a text, in bytes
fn byte(text: &str, index: usize) -> usize {
    text.char_indices()
        .nth(index)
        .map_or(text.len(), |(i, _)| i)
}

/// Whole syllables, and one that still has no tone
fn split(letters: &str) -> (&str, &str) {
    let tone = letters.char_indices().rfind(|(_, l)| place(*l) == Some(3));
    letters.split_at(tone.map_or(0, |(i, l)| i + l.len_utf8()))
}

impl Zhuyin {
    pub fn new() -> Self {
        Self::default()
    }

    /// The letters that nobody has chosen anything for: whole syllables, and the last one
    fn rest(&self) -> (&str, &str) {
        let done = self.chosen.iter().map(|c| c.letters).sum();
        let text = self.letters.text();
        split(&text[byte(text, done)..])
    }

    fn look_up(&mut self) {
        let whole = self.rest().0.to_owned();
        self.current = 0;
        self.found.clear();
        self.guess.clear();
        let mut rest = whole.as_str();
        if let Some(words) = &self.words {
            while !rest.is_empty() {
                let limit = if self.is_open { MOST } else { 1 };
                let found = words.candidates(rest, limit);
                let Some(first) = found.first() else {
                    break;
                };
                self.guess.push_str(&first.text);
                rest = &rest[byte(rest, first.length.max(1))..];
                if self.found.is_empty() {
                    self.found = found;
                }
            }
        }
        self.guess.push_str(rest);
        self.is_open &= !self.found.is_empty();
    }

    fn open(&mut self) {
        let (whole, last) = self.rest();
        if !whole.is_empty() && last.is_empty() {
            self.is_open = true;
            self.look_up();
        }
    }

    fn close(&mut self) {
        self.is_open = false;
        self.look_up();
    }

    fn key_open(&mut self, key: &Key) -> bool {
        let count = self.found.len();
        if let Some(number) = key.number() {
            let index = self.choices().and_then(|c| c.shown().nth(number));
            if let Some(index) = index {
                self.choose(index);
            }
            return true;
        }
        match key.key.as_str() {
            " " | "ArrowRight" => self.current = step(self.current, count, true),
            "ArrowLeft" => self.current = step(self.current, count, false),
            "ArrowDown" | "PageDown" => self.turn(true),
            "ArrowUp" | "PageUp" => self.turn(false),
            "Enter" => drop(self.choose(self.current)),
            "Escape" | "Backspace" => self.close(),
            _ => {
                self.close();
                return false;
            }
        }
        true
    }

    fn key_composing(&mut self, key: &Key) -> Option<String> {
        match key.key.as_str() {
            "Enter" => return Some(self.finish()),
            "Escape" => {
                if self.chosen.pop().is_none() {
                    self.clear();
                }
                self.look_up();
            }
            "Backspace" => {
                self.letters.backspace();
                let count = self.letters.text().chars().count();
                while self.chosen.iter().map(|c| c.letters).sum::<usize>() > count {
                    self.chosen.pop();
                }
                self.look_up();
            }
            "ArrowDown" => self.open(),
            "ArrowLeft" | "ArrowRight" | "ArrowUp" | "Home" | "End" | "PageUp" | "PageDown"
            | "Tab" | "Delete" | "Insert" => {}
            " " => {
                if !self.feed(' ') {
                    self.open();
                }
            }
            _ => return self.key_typing(key),
        }
        Some(String::new())
    }

    fn feed(&mut self, typed: char) -> bool {
        // What was chosen isn't changed any more.
        let is_letter = self.letters.feed(typed);
        if is_letter {
            self.look_up();
        }
        is_letter
    }

    fn key_typing(&mut self, key: &Key) -> Option<String> {
        let typed = key.place().filter(|_| key.typed().is_some())?;
        if !key.shift && byo_conversion::zhuyin::bopomofo(typed).is_some() {
            // A tone without a syllable is a mistake.
            self.feed(typed);
            return Some(String::new());
        }
        let mark = on_zhuyin(typed).filter(|_| self.options.has_wide_punctuation)?;
        Some(self.finish() + mark)
    }
}

impl Engine for Zhuyin {
    fn key(&mut self, key: &Key) -> Option<String> {
        if self.is_english || key.ctrl {
            return None;
        }
        if self.is_open && self.key_open(key) {
            return Some(String::new());
        }
        match self.letters.is_empty() {
            true => self.key_typing(key),
            false => self.key_composing(key),
        }
    }

    fn tap_shift(&mut self) -> String {
        if !self.options.shift_switches {
            return String::new();
        }
        let done = self.finish();
        self.is_english = !self.is_english;
        done
    }

    fn finish(&mut self) -> String {
        let text = self.composition().text;
        self.clear();
        text
    }

    fn clear(&mut self) {
        self.letters.clear();
        self.chosen.clear();
        self.guess.clear();
        self.found.clear();
        self.current = 0;
        self.is_open = false;
    }

    fn composition(&self) -> Composition {
        let mut composition = Composition::default();
        for chosen in &self.chosen {
            composition.push(&chosen.text, Kind::Converted);
        }
        let current = self.found.get(self.current).filter(|_| self.is_open);
        match current {
            // What it would be, and the others as they were
            Some(current) => {
                composition.push(&current.text, Kind::Active);
                let count = current.text.chars().count();
                let after = &self.guess[byte(&self.guess, count)..];
                composition.push(after, Kind::Converted);
            }
            None => composition.push(&self.guess, Kind::Converted),
        }
        composition.push(self.rest().1, Kind::Raw);
        composition
    }

    fn choices(&self) -> Option<Choices> {
        let before = self.chosen.iter().map(|c| c.text.chars().count());
        let items = self.found.iter().map(|c| Item {
            text: c.text.clone(),
            note: None,
        });
        self.is_open.then(|| Choices {
            items: items.collect(),
            current: Some(self.current),
            size: PAGE,
            is_vertical: false,
            at: before.sum(),
        })
    }

    fn choose(&mut self, index: usize) -> String {
        let Some(candidate) = self.found.get(index).filter(|_| self.is_open).cloned() else {
            return String::new();
        };
        let whole = self.rest().0;
        let end = byte(whole, candidate.length.max(1));
        let letters = whole[..end].to_owned();
        if let (Some(words), true) = (&self.words, self.options.learns) {
            words.learn(&letters, &candidate.text);
        }
        self.chosen.push(Chosen {
            text: candidate.text,
            letters: letters.chars().count(),
        });
        // As long as there is something left, it goes on with that.
        self.look_up();
        String::new()
    }

    fn turn(&mut self, forwards: bool) {
        self.current = turn(self.current, self.found.len(), PAGE, forwards);
    }

    fn mode(&self) -> &'static Mode {
        &MODES[usize::from(self.is_english)]
    }

    fn modes(&self) -> &'static [Mode] {
        &MODES
    }

    fn set_mode(&mut self, id: &str) -> String {
        let done = self.finish();
        self.is_english = id == ENGLISH.id;
        done
    }

    fn misses_words(&self) -> bool {
        self.words.is_none() && !self.letters.is_empty()
    }

    fn set_words(&mut self, words: &Words) {
        self.words.clone_from(&words.traditional);
        self.look_up();
    }

    fn set_options(&mut self, options: &Options) {
        self.options = options.clone();
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::engine::tests::{offered, type_in};
    use crate::words::Chinese;

    struct Fake(Arc<Mutex<Vec<String>>>);

    impl Chinese for Fake {
        fn split(&self, _: &str) -> Vec<String> {
            Vec::new()
        }

        fn candidates(&self, typed: &str, limit: usize) -> Vec<Candidate> {
            const WORDS: [(&str, &str); 4] = [
                ("ㄋㄧˇㄏㄠˇ", "你好"),
                ("ㄋㄧˇ", "你 妳 擬"),
                ("ㄏㄠˇ", "好 郝"),
                ("ㄊㄚˉ", "他 她 它"),
            ];
            let fits = WORDS.iter().filter(|(said, _)| typed.starts_with(said));
            let all = fits.flat_map(|(said, all)| {
                all.split(' ').map(move |text| Candidate {
                    text: text.into(),
                    length: said.chars().count(),
                    note: None,
                })
            });
            all.take(limit).collect()
        }

        fn learn(&self, typed: &str, text: &str) {
            self.0.lock().unwrap().push(format!("{typed} {text}"));
        }
    }

    fn start() -> (Zhuyin, Arc<Mutex<Vec<String>>>) {
        let learned: Arc<Mutex<Vec<String>>> = Arc::default();
        let mut zhuyin = Zhuyin::new();
        zhuyin.set_words(&Words {
            traditional: Some(Rc::new(Fake(Arc::clone(&learned)))),
            ..Words::default()
        });
        (zhuyin, learned)
    }

    #[test]
    fn syllables_become_characters() {
        let (mut z, _) = start();
        type_in(&mut z, "su");
        assert_eq!(z.composition().text, "ㄋㄧ");
        type_in(&mut z, "3");
        assert_eq!(z.composition().text, "你");
        type_in(&mut z, "cl3w8");
        assert_eq!(z.composition().text, "你好ㄊㄚ");
        assert_eq!(z.composition().spans(), "0-2 converted, 2-4 raw");
        assert_eq!(z.choices(), None);
        // The space bar is the first tone.
        assert_eq!(type_in(&mut z, " <Enter>"), "你好他");
        assert_eq!(type_in(&mut z, " <Enter>"), " \n");
    }

    #[test]
    fn others_can_be_chosen() {
        let (mut z, learned) = start();
        type_in(&mut z, "su3cl3 ");
        assert_eq!(offered(&z), "[你好] 你 妳 擬");
        type_in(&mut z, "3");
        assert_eq!(z.composition().text, "妳好");
        assert_eq!(z.composition().spans(), "0-1 converted, 1-2 active");
        assert_eq!(
            (offered(&z).as_str(), z.choices().unwrap().at),
            ("[好] 郝", 1)
        );
        type_in(&mut z, "<Right><Enter>");
        assert_eq!((z.composition().text.as_str(), z.choices()), ("妳郝", None));
        assert_eq!(*learned.lock().unwrap(), ["ㄋㄧˇ 妳", "ㄏㄠˇ 郝"]);
        // One goes on after that.
        type_in(&mut z, "w8 ");
        assert_eq!(type_in(&mut z, "<S-.>"), "妳郝他。");
    }

    #[test]
    fn steps_back() {
        let (mut z, _) = start();
        type_in(&mut z, "su3cl3<Down><Escape>");
        assert_eq!((z.composition().text.as_str(), z.choices()), ("你好", None));
        type_in(&mut z, "<Down>2<Escape><Escape>");
        assert_eq!(z.composition().text, "你好");
        type_in(&mut z, "<Backspace>");
        assert_eq!(z.composition().text, "你ㄏㄠ");
        type_in(&mut z, "<Escape>");
        assert!(z.composition().is_empty());
    }

    #[test]
    fn punctuation_and_english() {
        let (mut z, _) = start();
        assert_eq!(type_in(&mut z, "su3?"), "你？");
        assert_eq!(type_in(&mut z, "[su3]"), "「你」");
        assert_eq!(type_in(&mut z, "su3<Shift>ok"), "你ok");
        assert_eq!(z.mode().mark, "英");
    }

    #[test]
    fn without_a_dictionary() {
        let mut z = Zhuyin::new();
        assert_eq!(type_in(&mut z, "su3cl"), "");
        assert!(z.misses_words());
        assert_eq!(type_in(&mut z, " <Enter>"), "ㄋㄧˇㄏㄠˉ");
    }
}

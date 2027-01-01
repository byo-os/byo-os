//! Chinese by how it is said: pinyin becomes characters, as many at a time as are right.

use crate::engine::{Choices, Composition, Engine, Item, Key, Kind, Mode, Options, turn};
use crate::punctuation::Punctuation;
use crate::words::{Candidate, ChineseWords, Words};
use byo_kit::tr_later;

static SIMPLIFIED: [Mode; 2] = [
    Mode {
        id: "chinese",
        name: tr_later!("Chinese"),
        mark: "简",
    },
    ENGLISH,
];

static TRADITIONAL: [Mode; 2] = [
    Mode {
        id: "chinese",
        name: tr_later!("Chinese"),
        mark: "繁",
    },
    ENGLISH,
];

pub const ENGLISH: Mode = Mode {
    id: "english",
    name: tr_later!("English"),
    mark: "英",
};

/// How many candidates are shown at once
pub const PAGE: usize = 9;

/// Nobody looks at more of them.
pub const MOST: usize = 200;

/// A part that is done, while there are others
#[derive(Debug, Clone, PartialEq)]
struct Chosen {
    typed: String,
    text: String,
}

pub struct Pinyin {
    words: Option<ChineseWords>,
    options: Options,
    punctuation: Punctuation,
    is_english: bool,
    chosen: Vec<Chosen>,
    /// The letters after that
    typed: String,
    found: Vec<Candidate>,
    current: usize,
}

impl Pinyin {
    pub fn new(is_traditional: bool) -> Self {
        Self {
            words: None,
            options: Options::default(),
            punctuation: Punctuation {
                is_traditional,
                ..Punctuation::default()
            },
            is_english: false,
            chosen: Vec::new(),
            typed: String::new(),
            found: Vec::new(),
            current: 0,
        }
    }

    /// Names and so on in the middle of something
    fn is_latin(&self) -> bool {
        self.typed.contains(|c: char| c.is_ascii_uppercase())
    }

    fn look_up(&mut self) {
        self.current = 0;
        self.found = match &self.words {
            _ if self.typed.is_empty() => Vec::new(),
            _ if self.is_latin() => vec![Candidate {
                text: self.typed.clone(),
                length: self.typed.len(),
                note: None,
            }],
            Some(words) => words.candidates(&self.typed, MOST),
            None => Vec::new(),
        };
    }

    fn key_first(&mut self, key: &Key) -> Option<String> {
        let was_after_digit = std::mem::take(&mut self.punctuation.is_after_digit);
        let typed = nine(key).or_else(|| key.typed())?;
        match typed {
            'a'..='z' | '②'..='⑨' => {
                self.typed.push(typed);
                self.look_up();
                Some(String::new())
            }
            '0'..='9' => {
                self.punctuation.is_after_digit = true;
                None
            }
            _ if self.options.has_wide_punctuation => {
                self.punctuation.is_after_digit = was_after_digit;
                self.punctuation.of(typed).map(str::to_owned)
            }
            _ => None,
        }
    }

    fn key_composing(&mut self, key: &Key) -> Option<String> {
        if let Some(number) = key.number() {
            let index = self.choices().and_then(|c| c.shown().nth(number));
            return Some(index.map_or(String::new(), |index| self.choose(index)));
        }
        let count = self.found.len();
        match key.key.as_str() {
            " " if count == 0 => return Some(self.finish()),
            " " => return Some(self.choose(self.current)),
            "Enter" => return Some(self.finish()),
            "Escape" => {
                if !self.choose_again() {
                    self.clear();
                }
            }
            "Backspace" => {
                self.typed.pop();
                if self.typed.is_empty() && !self.choose_again() {
                    self.clear();
                }
                self.look_up();
            }
            "ArrowRight" | "Tab" if !key.shift => {
                self.current = (self.current + 1).min(count.saturating_sub(1));
            }
            "ArrowLeft" | "Tab" => self.current = self.current.saturating_sub(1),
            "ArrowDown" | "PageDown" | "=" => self.turn(true),
            "ArrowUp" | "PageUp" | "-" => self.turn(false),
            "ArrowRight" | "Home" | "End" | "Delete" | "Insert" | "0" => {}
            _ => {
                let typed = nine(key).or_else(|| key.typed())?;
                let is_letter = typed.is_ascii_alphabetic() || nine(key).is_some();
                if is_letter || (typed == '\'' && !self.typed.ends_with('\'')) {
                    self.typed.push(typed);
                    self.look_up();
                } else if typed != '\'' {
                    let mut done = self.choose_all();
                    match self.key_first(key) {
                        Some(more) => done.push_str(&more),
                        None => done.push(typed),
                    }
                    return Some(done);
                }
            }
        }
        Some(String::new())
    }

    /// Take the last part that was chosen back. Returns whether there was one.
    fn choose_again(&mut self) -> bool {
        let Some(last) = self.chosen.pop() else {
            return false;
        };
        self.typed.insert_str(0, &last.typed);
        self.look_up();
        true
    }

    /// Choose what comes first for everything that is left.
    fn choose_all(&mut self) -> String {
        while !self.typed.is_empty() {
            if self.found.is_empty() {
                return self.finish();
            }
            let done = self.choose(self.current);
            if !done.is_empty() {
                return done;
            }
        }
        String::new()
    }

    fn learn(&self, typed: &str, text: &str) {
        if let (Some(words), true) = (&self.words, self.options.learns) {
            words.learn(typed, text);
        }
    }
}

/// A key with several letters, as `byo-keyboard` has them: from `②` for a, b and c to `⑨`
fn nine(key: &Key) -> Option<char> {
    let mut chars = key.key.chars();
    let one = chars.next().filter(|c| ('②'..='⑨').contains(c));
    one.filter(|_| chars.next().is_none())
}

impl Engine for Pinyin {
    fn key(&mut self, key: &Key) -> Option<String> {
        if self.is_english || key.ctrl {
            return None;
        }
        match self.typed.is_empty() {
            true => self.key_first(key),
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

    /// The letters that weren't converted stay letters.
    fn finish(&mut self) -> String {
        let chosen = self.chosen.iter().map(|c| c.text.as_str());
        let done = chosen.collect::<String>() + &self.typed;
        self.clear();
        done
    }

    fn clear(&mut self) {
        self.chosen.clear();
        self.typed.clear();
        self.found.clear();
        self.current = 0;
    }

    fn composition(&self) -> Composition {
        let mut composition = Composition::default();
        for chosen in &self.chosen {
            composition.push(&chosen.text, Kind::Converted);
        }
        let split = match &self.words {
            Some(words) if !self.is_latin() => words.split(&self.typed).join(" "),
            _ => String::new(),
        };
        let rest = if split.is_empty() {
            &self.typed
        } else {
            &split
        };
        composition.push(rest, Kind::Raw);
        composition
    }

    fn choices(&self) -> Option<Choices> {
        let items = self.found.iter().map(|c| Item {
            text: c.text.clone(),
            note: None,
        });
        let before = self.chosen.iter().map(|c| c.text.chars().count());
        (!self.found.is_empty()).then(|| Choices {
            items: items.collect(),
            current: Some(self.current),
            size: PAGE,
            is_vertical: false,
            at: before.sum(),
        })
    }

    fn choose(&mut self, index: usize) -> String {
        let Some(candidate) = self.found.get(index).cloned() else {
            return String::new();
        };
        let mut letters = self.typed.char_indices();
        // One that is for nothing would never end.
        let end = letters.nth(candidate.length.max(1));
        let end = end.map_or(self.typed.len(), |(i, _)| i);
        let rest = self.typed.split_off(end);
        let typed = std::mem::replace(&mut self.typed, rest);
        self.typed = self.typed.trim_start_matches('\'').to_owned();
        if !typed.contains(|c: char| c.is_ascii_uppercase()) {
            self.learn(&typed, &candidate.text);
        }
        self.chosen.push(Chosen {
            typed,
            text: candidate.text,
        });
        if !self.typed.is_empty() {
            self.look_up();
            return String::new();
        }
        if self.chosen.len() > 1 {
            // Next time, it comes at once.
            let typed: Vec<_> = self.chosen.iter().map(|c| c.typed.as_str()).collect();
            let text: String = self.chosen.iter().map(|c| c.text.as_str()).collect();
            let is_latin = |t: &&str| t.contains(|c: char| c.is_ascii_uppercase());
            if !typed.iter().any(is_latin) {
                self.learn(&typed.concat(), &text);
            }
        }
        self.finish()
    }

    fn turn(&mut self, forwards: bool) {
        self.current = turn(self.current, self.found.len(), PAGE, forwards);
    }

    fn mode(&self) -> &'static Mode {
        &self.modes()[usize::from(self.is_english)]
    }

    fn modes(&self) -> &'static [Mode] {
        match self.punctuation.is_traditional {
            true => &TRADITIONAL,
            false => &SIMPLIFIED,
        }
    }

    fn set_mode(&mut self, id: &str) -> String {
        let done = self.finish();
        self.is_english = id == ENGLISH.id;
        done
    }

    fn misses_words(&self) -> bool {
        self.words.is_none() && !self.typed.is_empty()
    }

    fn set_words(&mut self, words: &Words) {
        self.words = match self.punctuation.is_traditional {
            true => words.traditional.clone(),
            false => words.simplified.clone(),
        };
        self.look_up();
    }

    fn set_options(&mut self, options: &Options) {
        self.options = options.clone();
    }
}

#[cfg(test)]
pub mod tests {
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::engine::tests::{key, offered, type_in};
    use crate::words::Chinese;

    /// Knows how a few words are said. The longest come first.
    pub struct Fake(pub Arc<Mutex<Vec<String>>>);

    const WORDS: [(&str, &str); 7] = [
        ("ni'hao", "你好"),
        ("ni", "你 尼 泥 呢 拟 逆 倪 妮 腻 匿 昵"),
        ("hao", "好 号"),
        ("xi'an", "西安"),
        ("xian", "先 现"),
        ("xi", "西 系"),
        ("shi'jie", "世界"),
    ];

    fn plain(text: &str) -> String {
        text.replace('\'', "")
    }

    impl Chinese for Fake {
        fn split(&self, typed: &str) -> Vec<String> {
            const SYLLABLES: [&str; 6] = ["xian", "hao", "shi", "jie", "ni", "xi"];
            let mut parts = Vec::new();
            for part in typed.split('\'') {
                let mut rest = part;
                while !rest.is_empty() {
                    let known = SYLLABLES.iter().find(|s| rest.starts_with(**s));
                    let (first, others) = rest.split_at(known.map_or(rest.len(), |s| s.len()));
                    parts.push(first.to_owned());
                    rest = others;
                }
            }
            parts
        }

        fn candidates(&self, typed: &str, limit: usize) -> Vec<Candidate> {
            let mut found = Vec::new();
            for (said, all) in WORDS {
                // How much of what was typed it is for
                let length = (1..=typed.len()).find(|n| plain(&typed[..*n]) == plain(said));
                let is_other = typed.starts_with("xi'") && said == "xian";
                if let Some(length) = length.filter(|_| !is_other) {
                    found.extend(all.split(' ').map(|text| Candidate {
                        text: text.into(),
                        length,
                        note: None,
                    }));
                }
            }
            found.truncate(limit);
            found
        }

        fn learn(&self, typed: &str, text: &str) {
            self.0.lock().unwrap().push(format!("{typed} {text}"));
        }
    }

    fn start() -> (Pinyin, Arc<Mutex<Vec<String>>>) {
        let learned: Arc<Mutex<Vec<String>>> = Arc::default();
        let mut pinyin = Pinyin::new(false);
        pinyin.set_words(&Words {
            simplified: Some(Rc::new(Fake(Arc::clone(&learned)))),
            ..Words::default()
        });
        (pinyin, learned)
    }

    #[test]
    fn words() {
        let (mut p, learned) = start();
        assert_eq!(type_in(&mut p, "nihao"), "");
        assert_eq!(p.composition().text, "ni hao");
        assert_eq!(p.composition().cursor, 6);
        assert_eq!(offered(&p), "[你好] 你 尼 泥 呢 拟 逆 倪 妮");
        assert_eq!(type_in(&mut p, " shijie1"), "你好世界");
        assert_eq!(*learned.lock().unwrap(), ["nihao 你好", "shijie 世界"]);
        assert!(p.composition().is_empty());
        assert_eq!(type_in(&mut p, " <Enter>"), " \n");
        assert_eq!(p.key(&key("Backspace")), None);
    }

    #[test]
    fn a_part_at_a_time() {
        let (mut p, learned) = start();
        assert_eq!(type_in(&mut p, "nihao3"), "");
        assert_eq!(p.composition().text, "尼hao");
        assert_eq!(p.composition().spans(), "0-1 converted, 1-4 raw");
        assert_eq!(
            (offered(&p).as_str(), p.choices().unwrap().at),
            ("[好] 号", 1)
        );
        // One step back
        type_in(&mut p, "<Escape>");
        assert_eq!(p.composition().text, "ni hao");
        assert_eq!(type_in(&mut p, "32"), "尼号");
        let learned = learned.lock().unwrap();
        assert_eq!(learned.last().unwrap(), "nihao 尼号");
    }

    #[test]
    fn pages() {
        let (mut p, _) = start();
        type_in(&mut p, "ni=");
        assert_eq!(offered(&p), "[匿] 昵");
        assert_eq!(p.choices().unwrap().page(), (1, 2));
        type_in(&mut p, "=<Right><Right>");
        assert_eq!(offered(&p), "匿 [昵]");
        type_in(&mut p, "-<Right>");
        assert_eq!(offered(&p), "你 [尼] 泥 呢 拟 逆 倪 妮 腻");
        // There is no ninth one on the last page.
        assert_eq!(type_in(&mut p, "<Down>9"), "");
        assert_eq!(type_in(&mut p, "2"), "昵");
    }

    #[test]
    fn an_apostrophe_splits() {
        let (mut p, _) = start();
        type_in(&mut p, "xian");
        assert_eq!(p.composition().text, "xian");
        type_in(&mut p, "<Escape>xi''an");
        assert_eq!(p.composition().text, "xi an");
        assert_eq!(offered(&p), "[西安] 西 系");
        assert_eq!(type_in(&mut p, " "), "西安");
    }

    #[test]
    fn what_was_typed_can_stay() {
        let (mut p, learned) = start();
        assert_eq!(type_in(&mut p, "nihao<Enter>"), "nihao");
        assert_eq!(type_in(&mut p, "nihao2<Enter>"), "你hao");
        type_in(&mut p, "ni<Backspace><Backspace>");
        assert!(p.composition().is_empty());
        type_in(&mut p, "nihao2<Backspace><Backspace><Backspace>");
        assert_eq!(p.composition().text, "ni");
        type_in(&mut p, "<Escape>");
        learned.lock().unwrap().clear();
        assert_eq!(type_in(&mut p, "niHao "), "niHao");
        assert_eq!(type_in(&mut p, "Hi"), "H");
        assert!(learned.lock().unwrap().is_empty());
    }

    #[test]
    fn punctuation() {
        let (mut p, _) = start();
        assert_eq!(type_in(&mut p, "nihao,"), "你好，");
        assert_eq!(type_in(&mut p, "3.14."), "3.14.");
        assert_eq!(type_in(&mut p, "ni."), "你。");
        assert_eq!(type_in(&mut p, "\"ni\"@"), "“你”@");
        p.set_options(&Options {
            has_wide_punctuation: false,
            ..Options::default()
        });
        assert_eq!(type_in(&mut p, "ni,"), "你,");
    }

    #[test]
    fn shift_is_for_english() {
        let (mut p, _) = start();
        assert_eq!(type_in(&mut p, "ni<Shift>hi, "), "nihi, ");
        assert_eq!(p.mode().mark, "英");
        type_in(&mut p, "<Shift>");
        assert_eq!(type_in(&mut p, "ni "), "你");
        p.set_options(&Options {
            shift_switches: false,
            ..Options::default()
        });
        assert_eq!(type_in(&mut p, "<Shift>ni "), "你");
    }

    #[test]
    fn without_a_dictionary() {
        let mut p = Pinyin::new(true);
        assert!(!p.misses_words());
        type_in(&mut p, "nihao");
        assert!(p.misses_words());
        assert_eq!(
            (p.composition().text.as_str(), p.choices()),
            ("nihao", None)
        );
        // It can arrive in the meantime.
        p.set_words(&Words {
            traditional: Some(Rc::new(Fake(Arc::default()))),
            ..Words::default()
        });
        assert_eq!(type_in(&mut p, " ["), "你好「");
        p.set_words(&Words::default());
        assert_eq!(type_in(&mut p, "nihao ni, "), "nihaoni， ");
    }
}

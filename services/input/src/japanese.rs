//! Japanese: letters become kana, and those become words, a segment of the sentence at a time.
//!
//! The space bar converts all that was typed. Then it goes through what the current segment could be, the arrow keys
//! go to other segments, and with Shift they change how long it is. Enter is the end.

use crate::engine::{Choices, Composition, Engine, Item, Key, Kind, Mode, Options, step, turn};
use crate::reading::Reading;
use crate::words::{Candidate, JapaneseWords, Segment, Words};
use byo_kit::tr_later;

use byo_conversion::kana::{to_half_width, to_katakana, to_wide_latin};

static MODES: [Mode; 5] = [
    Mode {
        id: "hiragana",
        name: tr_later!("Hiragana"),
        mark: "あ",
    },
    Mode {
        id: "katakana",
        name: tr_later!("Katakana"),
        mark: "ア",
    },
    Mode {
        id: "half-katakana",
        name: tr_later!("Half-Width Katakana"),
        mark: "ｱ",
    },
    Mode {
        id: "wide-latin",
        name: tr_later!("Full-Width Latin"),
        mark: "Ａ",
    },
    Mode {
        id: "latin",
        // Translators: The mode of an input method that types Latin letters
        name: tr_later!("Latin"),
        mark: "A",
    },
];

/// How many candidates are shown at once
const PAGE: usize = 9;

/// Less doesn't say enough about what it will be.
const LEAST_TO_PREDICT: usize = 2;

/// Ways to write something without looking it up
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    Hiragana,
    Katakana,
    HalfKatakana,
    WideLatin,
    Latin,
}

impl Form {
    /// As dictionaries say it
    fn name(self) -> &'static str {
        match self {
            Self::Hiragana => "ひらがな",
            Self::Katakana => "カタカナ",
            Self::HalfKatakana => "半角カタカナ",
            Self::WideLatin => "全角",
            Self::Latin => "半角",
        }
    }
}

struct Choice {
    text: String,
    note: Option<String>,
    /// It isn't from the dictionary, which has nothing to learn from it.
    is_form: bool,
}

/// A segment, and what it could be, once someone wants to know
struct Part {
    reading: String,
    text: String,
    is_form: bool,
    choices: Vec<Choice>,
    at: usize,
}

struct Conversion {
    /// All that was typed, in kana
    reading: String,
    parts: Vec<Part>,
    current: usize,
    /// Its candidates are shown.
    is_open: bool,
}

pub struct Japanese {
    words: Option<JapaneseWords>,
    options: Options,
    mode: &'static Mode,
    reading: Reading,
    /// Latin letters stay what they are until this is finished, as it began with a capital one.
    is_latin: bool,
    offers: Vec<Candidate>,
    offered: Option<usize>,
    conversion: Option<Conversion>,
    misses_words: bool,
}

fn count(text: &str) -> usize {
    text.chars().count()
}

/// The first so many characters, and the others
fn split_at(text: &str, count: usize) -> (&str, &str) {
    let at = text
        .char_indices()
        .nth(count)
        .map_or(text.len(), |(i, _)| i);
    text.split_at(at)
}

/// What a key that isn't a letter or a digit types
fn kana_of(key: &Key) -> Option<char> {
    let mut chars = key.key.chars();
    let one = chars.next().filter(|_| chars.next().is_none())?;
    let is_kana = matches!(one, 'ぁ'..='ゖ' | 'ァ'..='ヺ' | 'ー' | '、' | '。' | '「' | '」');
    is_kana.then_some(one)
}

fn symbol(typed: char) -> String {
    match typed {
        ',' => "、".into(),
        '.' => "。".into(),
        '[' => "「".into(),
        ']' => "」".into(),
        '{' => "『".into(),
        '}' => "』".into(),
        '/' => "・".into(),
        '-' => "ー".into(),
        '~' => "〜".into(),
        '\\' => "￥".into(),
        '"' => "”".into(),
        '\'' => "’".into(),
        other => to_wide_latin(&other.to_string()),
    }
}

/// The mode that a key stands for
fn mode_of(key: &Key, now: &str) -> Option<&'static str> {
    if key.ctrl && key.shift {
        // As on a Mac
        return match key.code.as_str() {
            "KeyJ" => Some("hiragana"),
            "KeyK" => Some("katakana"),
            "KeyL" => Some("wide-latin"),
            "Semicolon" => Some("latin"),
            _ => None,
        };
    }
    Some(match (key.key.as_str(), key.code.as_str()) {
        ("Hiragana", _) => "hiragana",
        ("Katakana", _) => "katakana",
        ("Romaji" | "Eisu" | "Alphanumeric", _) | (_, "Lang2") => "latin",
        ("Hankaku" | "Zenkaku" | "ZenkakuHankaku", _) if now == "latin" => "hiragana",
        ("Hankaku" | "Zenkaku" | "ZenkakuHankaku", _) => "latin",
        // This one also has katakana on it.
        (_, "KanaMode") if now == "hiragana" => "katakana",
        ("KanaMode" | "HiraganaKatakana", _) | (_, "KanaMode" | "Lang1") => "hiragana",
        _ => return None,
    })
}

impl Japanese {
    pub fn new() -> Self {
        Self {
            words: None,
            options: Options::default(),
            mode: &MODES[0],
            reading: Reading::default(),
            is_latin: false,
            offers: Vec::new(),
            offered: None,
            conversion: None,
            misses_words: false,
        }
    }

    /// Kana as they are in this mode
    fn shown(&self, kana: &str) -> String {
        match self.mode.id {
            "katakana" => to_katakana(kana),
            "half-katakana" => to_half_width(&to_katakana(kana)),
            _ => kana.to_owned(),
        }
    }

    fn is_empty(&self) -> bool {
        self.reading.is_empty() && self.conversion.is_none()
    }

    // -- Typing ------------------------------------------------------------------

    fn key_first(&mut self, key: &Key) -> Option<String> {
        if let Some(kana) = kana_of(key) {
            self.put_kana(kana);
            return Some(String::new());
        }
        let typed = key.typed()?;
        let is_wide = self.mode.id == "wide-latin";
        match typed {
            ' ' if is_wide || (self.options.has_wide_spaces && !key.shift) => Some("　".into()),
            ' ' => None,
            _ if is_wide => Some(to_wide_latin(&typed.to_string())),
            '0'..='9' => None,
            // Caps Lock
            'A'..='Z' if !key.shift => None,
            'A'..='Z' | 'a'..='z' => {
                self.type_in(typed);
                Some(String::new())
            }
            _ => Some(self.shown(&symbol(typed))),
        }
    }

    /// Keyboards on a screen have kana on their keys.
    fn put_kana(&mut self, kana: char) {
        self.reading.put(&kana.to_string(), kana);
        self.predict();
    }

    fn type_in(&mut self, typed: char) {
        self.is_latin |= typed.is_ascii_uppercase();
        match typed {
            _ if self.is_latin => self.reading.put(&typed.to_string(), typed),
            'a'..='z' => self.reading.feed(typed),
            '0'..='9' => self.reading.put(&typed.to_string(), typed),
            '\'' if self.reading.is_after("n") => self.reading.settle(),
            // Arrows and so on
            '.' | ',' | '/' | '-' if self.reading.is_after("z") => self.reading.feed(typed),
            _ => self.reading.put(&symbol(typed), typed),
        }
        self.predict();
    }

    fn predict(&mut self) {
        self.offered = None;
        self.offers.clear();
        let (Some(words), true) = (&self.words, self.options.predicts) else {
            return;
        };
        let reading = self.reading.finished().unwrap_or_default();
        let length = count(&reading);
        if length >= LEAST_TO_PREDICT && !self.is_latin {
            self.offers = words.predict(&reading, PAGE);
            self.offers.retain(|o| o.length >= length);
        }
    }

    fn offer(&mut self, forwards: bool) {
        let count = self.offers.len();
        if count > 0 {
            let first = if forwards { 0 } else { count - 1 };
            self.offered = Some(self.offered.map_or(first, |at| step(at, count, forwards)));
        }
    }

    fn key_typing(&mut self, key: &Key) -> Option<String> {
        if let Some(number) = key.number().filter(|_| self.offered.is_some()) {
            return Some(self.choose(number));
        }
        match key.key.as_str() {
            "Enter" => return Some(self.finish()),
            "Escape" => {
                if self.offered.take().is_none() {
                    self.clear();
                }
            }
            "Backspace" => {
                if self.offered.take().is_none() {
                    self.reading.backspace();
                    self.predict();
                    if self.reading.is_empty() {
                        self.clear();
                    }
                }
            }
            "Delete" => {
                self.reading.delete();
                self.predict();
                if self.reading.is_empty() {
                    self.clear();
                }
            }
            "ArrowLeft" | "ArrowRight" | "Home" | "End" => {
                let forwards = matches!(key.key.as_str(), "ArrowRight" | "End");
                match key.key.starts_with("Arrow") {
                    true => self.reading.go(forwards),
                    false => self.reading.go_to_end(forwards),
                }
                self.predict();
            }
            "Tab" => self.offer(!key.shift),
            "ArrowDown" => self.offer(true),
            "ArrowUp" => self.offer(false),
            " " | "Convert" => self.convert(),
            "PageUp" | "PageDown" | "Insert" => {}
            _ => {
                let kana = kana_of(key);
                let typed = kana.or_else(|| key.typed())?;
                if self.offered.is_some() {
                    return self.finish_and(key, typed);
                }
                if let Some(kana) = kana {
                    self.put_kana(kana);
                    return Some(String::new());
                }
                self.type_in(typed);
            }
        }
        Some(String::new())
    }

    /// What was there is finished, and something new begins.
    fn finish_and(&mut self, key: &Key, typed: char) -> Option<String> {
        let mut done = self.finish();
        match self.key_first(key) {
            Some(more) => done.push_str(&more),
            None => done.push(typed),
        }
        Some(done)
    }

    // -- Converting --------------------------------------------------------------

    /// Segments of `reading`, the first of which are as long as `lengths` say
    fn segments(&self, reading: &str, lengths: &[usize]) -> Vec<Segment> {
        let found = self.words.as_ref().map(|w| w.convert(reading, lengths));
        let is_whole = |found: &Vec<Segment>| {
            let whole: String = found.iter().map(|s| s.reading.as_str()).collect();
            let mut starts = found.iter().zip(lengths);
            whole == reading
                && found.len() >= lengths.len()
                && starts.all(|(s, length)| count(&s.reading) == *length)
        };
        if let Some(found) = found.filter(is_whole) {
            return found
                .into_iter()
                .filter(|s| !s.reading.is_empty())
                .collect();
        }
        let mut rest = reading;
        let mut segments = Vec::new();
        for length in lengths.iter().chain([&usize::MAX]) {
            let (part, others) = split_at(rest, *length);
            rest = others;
            if !part.is_empty() {
                segments.push(Segment {
                    reading: part.to_owned(),
                    text: part.to_owned(),
                });
            }
        }
        segments
    }

    fn convert(&mut self) {
        self.reading.go_to_end(true);
        let reading = self.reading.text();
        self.misses_words = self.words.is_none();
        let segments = self.segments(&reading, &[]);
        let mut parts: Vec<Part> = segments.into_iter().map(Part::new).collect();
        if let Some(offer) = self.offered.take().and_then(|at| self.offers.get(at)) {
            // Someone has looked at the predictions first. Its reading is longer than what was typed, so nothing
            // can be learned from that.
            let mut part = Part::new(Segment {
                reading: reading.clone(),
                text: offer.text.clone(),
            });
            part.is_form = true;
            parts = vec![part];
        }
        self.offers.clear();
        self.conversion = Some(Conversion {
            reading,
            parts,
            current: 0,
            is_open: false,
        });
    }

    /// Some characters of the reading in another form
    fn form(&self, form: Form, start: usize, reading: &str) -> String {
        let typed = || self.reading.typed(start..start + count(reading));
        match form {
            Form::Hiragana => reading.to_owned(),
            Form::Katakana => to_katakana(reading),
            Form::HalfKatakana => to_half_width(&to_katakana(reading)),
            Form::WideLatin => to_wide_latin(&typed()),
            Form::Latin => typed(),
        }
    }

    /// Find out what the current segment could be.
    fn look_up(&mut self) {
        let Some(conversion) = &self.conversion else {
            return;
        };
        let current = conversion.current;
        let Some(part) = conversion
            .parts
            .get(current)
            .filter(|p| p.choices.is_empty())
        else {
            return;
        };
        let segments: Vec<Segment> = conversion.parts.iter().map(Part::segment).collect();
        let mut choices = vec![Choice {
            text: part.text.clone(),
            note: None,
            is_form: part.is_form,
        }];
        let found = self.words.as_ref();
        let found = found.map(|w| w.candidates(&segments, current));
        let length = count(&part.reading);
        for candidate in found.unwrap_or_default() {
            match choices.iter_mut().find(|c| c.text == candidate.text) {
                Some(same) => same.note = same.note.take().or(candidate.note),
                None if candidate.length == length => choices.push(Choice {
                    text: candidate.text,
                    note: candidate.note,
                    is_form: false,
                }),
                None => {}
            }
        }
        let start = conversion.start(current);
        for form in [
            Form::Hiragana,
            Form::Katakana,
            Form::HalfKatakana,
            Form::WideLatin,
            Form::Latin,
        ] {
            let text = self.form(form, start, &part.reading);
            let note = Some(form.name().to_owned());
            match choices.iter_mut().find(|c| c.text == text) {
                Some(same) => same.note = same.note.take().or(note),
                None => choices.push(Choice {
                    text,
                    note,
                    is_form: true,
                }),
            }
        }
        if let Some(conversion) = &mut self.conversion {
            let part = &mut conversion.parts[current];
            (part.choices, part.at) = (choices, 0);
        }
    }

    /// Have the current segment be another of its candidates.
    fn select(&mut self, choose: impl FnOnce(usize, usize) -> usize) {
        self.look_up();
        let Some(conversion) = &mut self.conversion else {
            return;
        };
        conversion.is_open = true;
        if let Some(part) = conversion.parts.get_mut(conversion.current) {
            part.select(choose(part.at, part.choices.len()));
        }
    }

    /// The current segment as it was typed, or in other kana. Latin letters change between small and capital ones if
    /// they are chosen again.
    fn change_form(&mut self, form: Form) {
        if self.conversion.is_none() {
            // All of it, as nobody has said that it has parts.
            self.reading.go_to_end(true);
            self.offers.clear();
            self.offered = None;
            let reading = self.reading.text();
            let part = Part::new(Segment {
                reading: reading.clone(),
                text: reading.clone(),
            });
            self.conversion = Some(Conversion {
                reading,
                parts: vec![part],
                current: 0,
                is_open: false,
            });
        }
        let Some(conversion) = &self.conversion else {
            return;
        };
        let start = conversion.start(conversion.current);
        let Some(part) = conversion.parts.get(conversion.current) else {
            return;
        };
        let mut text = self.form(form, start, &part.reading);
        if matches!(form, Form::Latin | Form::WideLatin) {
            let ways = [text.to_lowercase(), text.to_uppercase(), capitalized(&text)];
            if let Some(at) = ways.iter().position(|way| *way == part.text) {
                text.clone_from(&ways[(at + 1) % ways.len()]);
            }
        }
        if let Some(conversion) = &mut self.conversion {
            conversion.is_open = false;
            let part = &mut conversion.parts[conversion.current];
            (part.text, part.is_form) = (text, true);
            // It comes first if someone looks at them again.
            part.choices.clear();
        }
    }

    fn resize(&mut self, longer: bool) {
        let Some(conversion) = &self.conversion else {
            return;
        };
        let current = conversion.current;
        let lengths = conversion.parts.iter().map(|p| count(&p.reading));
        let mut lengths: Vec<usize> = lengths.take(current + 1).collect();
        let used: usize = lengths.iter().sum();
        match lengths.last_mut() {
            Some(last) if longer && used < count(&conversion.reading) => *last += 1,
            Some(last) if !longer && *last > 1 => *last -= 1,
            _ => return,
        }
        let segments = self.segments(&conversion.reading, &lengths);
        if let Some(conversion) = &mut self.conversion {
            // What was chosen before it stays.
            conversion.parts.truncate(current);
            let new = segments.into_iter().skip(current).map(Part::new);
            conversion.parts.extend(new);
            conversion.is_open = false;
        }
    }

    fn go(&mut self, to: impl FnOnce(usize, usize) -> usize) {
        if let Some(conversion) = &mut self.conversion {
            conversion.current = to(conversion.current, conversion.parts.len());
            conversion.is_open = false;
        }
    }

    fn key_converting(&mut self, key: &Key) -> Option<String> {
        let is_open = self.conversion.as_ref().is_some_and(|c| c.is_open);
        if let Some(number) = key.number().filter(|_| is_open) {
            let choices = self.choices()?;
            let index = choices.shown().nth(number);
            if let Some(index) = index {
                self.select(|_, _| index);
                self.go(|at, count| (at + 1).min(count - 1));
            }
            return Some(String::new());
        }
        let forwards = !key.shift;
        match key.key.as_str() {
            " " | "Convert" | "Tab" => self.select(|at, count| step(at, count, forwards)),
            "ArrowDown" => self.select(|at, count| step(at, count, true)),
            "ArrowUp" => self.select(|at, count| step(at, count, false)),
            "PageDown" => self.select(|at, count| turn(at, count, PAGE, true)),
            "PageUp" => self.select(|at, count| turn(at, count, PAGE, false)),
            "ArrowLeft" | "ArrowRight" if key.shift => self.resize(key.key == "ArrowRight"),
            "ArrowLeft" => self.go(|at, count| step(at, count, false)),
            "ArrowRight" => self.go(|at, count| step(at, count, true)),
            "Home" => self.go(|_, _| 0),
            "End" => self.go(|_, count| count - 1),
            "Enter" => return Some(self.finish()),
            // Back to the kana
            "Escape" | "Backspace" => self.conversion = None,
            "Delete" | "Insert" => {}
            _ => return self.finish_and(key, kana_of(key).or_else(|| key.typed())?),
        }
        Some(String::new())
    }

    fn form_of(&self, key: &Key) -> Option<Form> {
        let now = self.conversion.as_ref();
        let now = now.and_then(|c| c.parts.get(c.current));
        Some(match key.key.as_str() {
            "F6" => Form::Hiragana,
            "F7" => Form::Katakana,
            "F8" => Form::HalfKatakana,
            "F9" => Form::WideLatin,
            "F10" => Form::Latin,
            // It goes through them.
            "NonConvert" => match now {
                Some(part) if part.text == to_katakana(&part.reading) => Form::HalfKatakana,
                Some(part) if part.text != part.reading => Form::Hiragana,
                _ => Form::Katakana,
            },
            _ if key.ctrl => match key.code.as_str() {
                "KeyJ" => Form::Hiragana,
                "KeyK" => Form::Katakana,
                "KeyL" => Form::WideLatin,
                "Semicolon" => Form::HalfKatakana,
                "Quote" => Form::Latin,
                _ => return None,
            },
            _ => return None,
        })
    }

    fn learn(&self) {
        let (Some(words), Some(conversion), true) =
            (&self.words, &self.conversion, self.options.learns)
        else {
            return;
        };
        // What was typed is nobody's business if it isn't a word.
        let is_known = |p: &&Part| !p.is_form && p.text != p.reading;
        let known = conversion.parts.iter().filter(is_known).map(Part::segment);
        let known: Vec<Segment> = known.collect();
        if !known.is_empty() {
            words.learn(&known);
        }
    }
}

/// With a large letter at the start
fn capitalized(text: &str) -> String {
    let (first, rest) = split_at(text, 1);
    first.to_uppercase() + &rest.to_lowercase()
}

impl Part {
    fn new(segment: Segment) -> Self {
        Self {
            reading: segment.reading,
            text: segment.text,
            is_form: false,
            choices: Vec::new(),
            at: 0,
        }
    }

    fn segment(&self) -> Segment {
        Segment {
            reading: self.reading.clone(),
            text: self.text.clone(),
        }
    }

    fn select(&mut self, index: usize) {
        if let Some(choice) = self.choices.get(index) {
            self.at = index;
            self.text.clone_from(&choice.text);
            self.is_form = choice.is_form;
        }
    }
}

impl Conversion {
    /// The character of the reading that a segment starts at
    fn start(&self, index: usize) -> usize {
        self.parts[..index].iter().map(|p| count(&p.reading)).sum()
    }
}

impl Engine for Japanese {
    fn key(&mut self, key: &Key) -> Option<String> {
        self.misses_words = false;
        if let Some(mode) = mode_of(key, self.mode.id) {
            return Some(self.set_mode(mode));
        }
        if self.mode.id == "latin" {
            return None;
        }
        if let Some(form) = self.form_of(key).filter(|_| !self.is_empty()) {
            self.change_form(form);
            return Some(String::new());
        }
        if key.ctrl {
            return None;
        }
        if self.conversion.is_some() {
            self.key_converting(key)
        } else if self.reading.is_empty() {
            self.key_first(key)
        } else {
            self.key_typing(key)
        }
    }

    /// Go on with kana after a word in Latin letters.
    fn tap_shift(&mut self) -> String {
        self.is_latin = false;
        String::new()
    }

    fn finish(&mut self) -> String {
        self.reading.settle();
        let text = self.composition().text;
        self.learn();
        self.clear();
        text
    }

    fn clear(&mut self) {
        self.reading = Reading::default();
        self.is_latin = false;
        self.offers.clear();
        self.offered = None;
        self.conversion = None;
    }

    fn composition(&self) -> Composition {
        let mut composition = Composition::default();
        if let Some(conversion) = &self.conversion {
            let mut cursor = 0;
            for (i, part) in conversion.parts.iter().enumerate() {
                let is_active = i == conversion.current;
                let kind = if is_active {
                    Kind::Active
                } else {
                    Kind::Converted
                };
                composition.push(&part.text, kind);
                if is_active {
                    cursor = composition.cursor;
                }
            }
            composition.cursor = cursor;
        } else if let Some(offer) = self.offered.and_then(|at| self.offers.get(at)) {
            composition.push(&offer.text, Kind::Active);
        } else {
            let (before, after) = self.reading.parts();
            let (before, after) = (self.shown(&before), self.shown(&after));
            composition.push(&(before.clone() + &after), Kind::Raw);
            composition.cursor = count(&before);
        }
        composition
    }

    fn choices(&self) -> Option<Choices> {
        if let Some(conversion) = self.conversion.as_ref().filter(|c| c.is_open) {
            let part = conversion.parts.get(conversion.current)?;
            let before = conversion.parts[..conversion.current].iter();
            let items = part.choices.iter().map(|c| Item {
                text: c.text.clone(),
                note: c.note.clone(),
            });
            return Some(Choices {
                items: items.collect(),
                current: Some(part.at),
                size: PAGE,
                is_vertical: true,
                at: before.map(|p| count(&p.text)).sum(),
            });
        }
        let items = self.offers.iter().map(|o| Item {
            text: o.text.clone(),
            note: o.note.clone(),
        });
        let is_there = self.conversion.is_none() && !self.offers.is_empty();
        is_there.then(|| Choices {
            items: items.collect(),
            current: self.offered,
            size: PAGE,
            is_vertical: true,
            at: 0,
        })
    }

    fn choose(&mut self, index: usize) -> String {
        if self.conversion.is_none() {
            if index >= self.offers.len() {
                return String::new();
            }
            self.offered = Some(index);
            return self.finish();
        }
        self.select(|_, _| index);
        let is_last = |c: &Conversion| c.current + 1 == c.parts.len();
        if self.conversion.as_ref().is_some_and(is_last) {
            return self.finish();
        }
        self.go(|at, _| at + 1);
        String::new()
    }

    fn turn(&mut self, forwards: bool) {
        if self.conversion.as_ref().is_some_and(|c| c.is_open) {
            self.select(|at, count| turn(at, count, PAGE, forwards));
        }
    }

    fn mode(&self) -> &'static Mode {
        self.mode
    }

    fn modes(&self) -> &'static [Mode] {
        &MODES
    }

    fn set_mode(&mut self, id: &str) -> String {
        let done = self.finish();
        if let Some(mode) = MODES.iter().find(|m| m.id == id) {
            self.mode = mode;
        }
        done
    }

    fn misses_words(&self) -> bool {
        self.misses_words
    }

    fn set_words(&mut self, words: &Words) {
        self.words.clone_from(&words.japanese);
        self.misses_words &= self.words.is_none();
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
    use crate::engine::tests::{key, offered, type_in};
    use crate::words;

    /// The longest word that fits, from the start
    struct Fake(Arc<Mutex<Vec<String>>>);

    const WORDS: [(&str, &str); 9] = [
        ("わたし", "私 渡し"),
        ("わたしは", "私は"),
        ("は", "は 葉 歯"),
        ("にほん", "日本 二本"),
        ("にほんご", "日本語"),
        ("ご", "語 五 後"),
        ("きょう", "今日 京"),
        ("きょうと", "京都 教徒"),
        ("と", "と 戸"),
    ];

    fn look_up(reading: &str) -> Vec<&'static str> {
        let found = WORDS.iter().find(|(r, _)| *r == reading);
        found.map_or(Vec::new(), |(_, all)| all.split(' ').collect())
    }

    impl words::Japanese for Fake {
        fn convert(&self, reading: &str, lengths: &[usize]) -> Vec<Segment> {
            let mut rest = reading;
            let mut lengths = lengths.iter();
            let mut segments = Vec::new();
            while !rest.is_empty() {
                let all = 1..=count(rest);
                let known = |n: &usize| !look_up(split_at(rest, *n).0).is_empty();
                let length = lengths.next().copied();
                let length = length.or_else(|| all.rev().find(known)).unwrap_or(1);
                let (part, others) = split_at(rest, length);
                let text = look_up(part).first().copied().unwrap_or(part);
                segments.push(Segment {
                    reading: part.into(),
                    text: text.into(),
                });
                rest = others;
            }
            segments
        }

        fn candidates(&self, segments: &[Segment], index: usize) -> Vec<Candidate> {
            let reading = &segments[index].reading;
            let all = look_up(reading).into_iter().map(|text| Candidate {
                text: text.into(),
                length: count(reading),
                note: (text == "葉").then(|| "leaf".into()),
            });
            all.collect()
        }

        fn predict(&self, reading: &str, limit: usize) -> Vec<Candidate> {
            let all = WORDS.iter().filter(|(r, _)| r.starts_with(reading));
            let all = all.map(|(r, all)| Candidate {
                text: all.split(' ').next().unwrap_or_default().into(),
                length: count(r),
                note: None,
            });
            all.take(limit).collect()
        }

        fn learn(&self, segments: &[Segment]) {
            let texts = segments.iter().map(|s| s.text.as_str());
            self.0
                .lock()
                .unwrap()
                .push(texts.collect::<Vec<_>>().join(" "));
        }
    }

    fn start() -> (Japanese, Arc<Mutex<Vec<String>>>) {
        let learned = Arc::default();
        let mut japanese = Japanese::new();
        japanese.set_words(&Words {
            japanese: Some(Rc::new(Fake(Arc::clone(&learned)))),
            ..Words::default()
        });
        japanese.set_options(&Options {
            predicts: false,
            ..Options::default()
        });
        (japanese, learned)
    }

    fn shown(japanese: &Japanese) -> String {
        japanese.composition().text
    }

    #[test]
    fn kana() {
        let (mut j, _) = start();
        assert_eq!(type_in(&mut j, "nihon"), "");
        assert_eq!(shown(&j), "にほn");
        assert_eq!(j.composition().spans(), "0-3 raw");
        assert_eq!(type_in(&mut j, "<Enter>"), "にほん");
        assert_eq!(type_in(&mut j, "ka,[a]-!<Enter>"), "か、「あ」ー！");
        assert_eq!(type_in(&mut j, ".[ "), "。「　");
        assert_eq!(type_in(&mut j, "5<S-Space>"), "5 ");
        // Enter is the app's if nothing is being composed.
        assert_eq!(j.key(&key("Enter")), None);
        assert_eq!(j.key(&key("Backspace")), None);
    }

    #[test]
    fn kana_from_a_screen() {
        let (mut japanese, _) = start();
        let mut press = |name: &str| {
            let key = Key {
                key: name.to_owned(),
                ..Key::default()
            };
            japanese.key(&key)
        };
        for kana in ["に", "ほ", "ん", "か"] {
            assert_eq!(press(kana), Some(String::new()));
        }
        assert_eq!(press("Backspace"), Some(String::new()));
        press("が");
        assert_eq!(press("Enter"), Some("にほんが".to_owned()));
        // Without anything before it
        assert_eq!(press("、"), Some(String::new()));
    }

    #[test]
    fn converting() {
        let (mut j, learned) = start();
        type_in(&mut j, "watashihanihongo ");
        assert_eq!(shown(&j), "私は日本語");
        let composition = j.composition();
        assert_eq!(composition.spans(), "0-2 active, 2-5 converted");
        assert_eq!((composition.cursor, j.choices()), (2, None));
        // The next one shows what else there is.
        type_in(&mut j, "<Right> ");
        assert_eq!(
            offered(&j),
            "日本語 [にほんご] ニホンゴ ﾆﾎﾝｺﾞ ｎｉｈｏｎｇｏ nihongo"
        );
        assert_eq!(j.choices().unwrap().at, 2);
        type_in(&mut j, "<S-Space>");
        assert_eq!(type_in(&mut j, "<Enter>"), "私は日本語");
        assert_eq!(*learned.lock().unwrap(), ["私は 日本語"]);
        assert!(j.composition().is_empty());
    }

    #[test]
    fn segments_change_their_length() {
        let (mut j, _) = start();
        type_in(&mut j, "watashihanihongo <S-Left>");
        assert_eq!(
            j.composition().spans(),
            "0-1 active, 1-2 converted, 2-5 converted"
        );
        assert_eq!(shown(&j), "私は日本語");
        type_in(&mut j, "<Right><Right><S-Left>");
        assert_eq!(shown(&j), "私は日本語");
        assert_eq!(
            j.composition().spans(),
            "0-1 converted, 1-2 converted, 2-4 active, 4-5 converted"
        );
        type_in(&mut j, "<S-Right><S-Right>");
        assert_eq!(
            j.composition().spans(),
            "0-1 converted, 1-2 converted, 2-5 active"
        );
    }

    #[test]
    fn what_was_chosen_stays_if_others_change() {
        let (mut j, _) = start();
        type_in(&mut j, "watashihanihongo <S-Left><Right> ");
        assert_eq!(offered(&j), "は [葉] 歯 ハ ﾊ ｈａ ha");
        let notes = j.choices().unwrap().items;
        assert_eq!(notes[1].note.as_deref(), Some("leaf"));
        assert_eq!(notes[3].note.as_deref(), Some("カタカナ"));
        type_in(&mut j, "<Right><S-Left><Right>");
        assert_eq!(shown(&j), "私葉日本語");
        type_in(&mut j, " 2");
        assert_eq!(shown(&j), "私葉日本五");
    }

    #[test]
    fn steps_back() {
        let (mut j, _) = start();
        type_in(&mut j, "kyouto  <Escape>");
        assert_eq!((shown(&j), j.choices()), ("きょうと".into(), None));
        type_in(&mut j, " <Backspace><Backspace>");
        assert_eq!(shown(&j), "きょう");
        type_in(&mut j, "<Left><Left>a");
        assert_eq!(
            (shown(&j).as_str(), j.composition().cursor),
            ("あきょう", 1)
        );
        type_in(&mut j, "<Escape>");
        assert!(shown(&j).is_empty());
    }

    #[test]
    fn typing_goes_on() {
        let (mut j, _) = start();
        assert_eq!(type_in(&mut j, "kyouto wa"), "京都");
        assert_eq!(shown(&j), "わ");
        assert_eq!(type_in(&mut j, "<Enter>kyouto ."), "わ京都。");
        assert_eq!(type_in(&mut j, "kyouto 3"), "京都3");
    }

    #[test]
    fn forms() {
        let (mut j, learned) = start();
        type_in(&mut j, "nihon<F7>");
        assert_eq!(shown(&j), "ニホン");
        type_in(&mut j, "<C-;>");
        assert_eq!(shown(&j), "ﾆﾎﾝ");
        type_in(&mut j, "<C-j>");
        assert_eq!(shown(&j), "にほん");
        type_in(&mut j, "<F10>");
        assert_eq!(shown(&j), "nihon");
        type_in(&mut j, "<F10>");
        assert_eq!(shown(&j), "NIHON");
        type_in(&mut j, "<F10>");
        assert_eq!(shown(&j), "Nihon");
        type_in(&mut j, "<F9>");
        assert_eq!(type_in(&mut j, "<Enter>"), "ｎｉｈｏｎ");
        // What was typed isn't kept.
        assert!(learned.lock().unwrap().is_empty());
        assert_eq!(j.key(&key("F7")), None);
        assert_eq!(j.key(&key("C-k")), None);
    }

    #[test]
    fn modes() {
        let (mut j, _) = start();
        assert_eq!(type_in(&mut j, "ka<C-S-k>nihon<Enter>"), "かニホン");
        assert_eq!(j.mode().mark, "ア");
        assert_eq!(type_in(&mut j, "nihon "), "");
        assert_eq!(type_in(&mut j, "<Enter>"), "日本");
        j.set_mode("wide-latin");
        assert_eq!(type_in(&mut j, "a1 "), "ａ１　");
        j.set_mode("latin");
        assert_eq!(type_in(&mut j, "ab. "), "ab. ");
        let kana = Key {
            key: "Unidentified".into(),
            code: "Lang1".into(),
            ..Key::default()
        };
        assert_eq!(j.key(&kana), Some(String::new()));
        assert_eq!(j.mode().id, "hiragana");
    }

    #[test]
    fn latin_words_in_between() {
        let (mut j, _) = start();
        type_in(&mut j, "Mac");
        assert_eq!(shown(&j), "Mac");
        type_in(&mut j, "<Shift>to");
        assert_eq!(shown(&j), "Macと");
        let caps = Key {
            shift: false,
            ..key("A")
        };
        type_in(&mut j, "<Enter>");
        assert_eq!(j.key(&caps), None);
    }

    #[test]
    fn predictions() {
        let (mut j, _) = start();
        j.set_options(&Options::default());
        type_in(&mut j, "ni");
        assert_eq!(offered(&j), "");
        type_in(&mut j, "ho");
        assert_eq!(offered(&j), "日本 日本語");
        assert_eq!(shown(&j), "にほ");
        type_in(&mut j, "<Tab><Tab>");
        assert_eq!(
            (offered(&j).as_str(), shown(&j).as_str()),
            ("日本 [日本語]", "日本語")
        );
        type_in(&mut j, "<Escape>");
        assert_eq!(shown(&j), "にほ");
        assert_eq!(type_in(&mut j, "<Down>2"), "日本語");
        type_in(&mut j, "niho");
        assert_eq!(j.choose(0), "日本");
        assert_eq!(j.choose(0), "");
    }

    #[test]
    fn without_a_dictionary() {
        let mut j = Japanese::new();
        type_in(&mut j, "nihon");
        assert!(!j.misses_words());
        type_in(&mut j, " ");
        assert!(j.misses_words());
        assert_eq!(shown(&j), "にほん");
        type_in(&mut j, " ");
        assert_eq!(offered(&j), "にほん [ニホン] ﾆﾎﾝ ｎｉｈｏｎ nihon");
        type_in(&mut j, "<S-Left>");
        assert_eq!(j.composition().spans(), "0-2 active, 2-3 converted");
        assert_eq!(type_in(&mut j, "<Enter>"), "にほん");
    }
}

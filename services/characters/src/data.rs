//! What Unicode and CLDR know about characters: names, blocks, scripts, emoji and so on.
//!
//! The tables in `data` are made by `make.py` there:
//!
//! - `names.txt`: `@2190 Sm` is where characters of a category begin, and each line after that is the name of
//!   the next one. The digit (or letter, from 10) in front says how many words are those of the one before.
//!   `@4E00-9FFF Lo CJK Ideograph` is for many without names of their own.
//! - `blocks.txt` and `scripts.txt`: ranges.
//! - `emoji.txt`: `@` and a group, then with tabs between them the emoji, what it looks like with the lightest
//!   skin, the version that it is from, its name, and words to find it.
//! - `notes.txt`: a code, its abbreviation, its name in HTML, other names, those that are related, and words to
//!   find it.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::LazyLock;

pub static DATA: LazyLock<Data> = LazyLock::new(Data::read);

/// The five colors of skin, from light to dark
pub const TONES: [char; 5] = [
    '\u{1f3fb}',
    '\u{1f3fc}',
    '\u{1f3fd}',
    '\u{1f3fe}',
    '\u{1f3ff}',
];

/// Asks for a character to be shown as an emoji. People leave it out, so it doesn't count.
const AS_EMOJI: char = '\u{fe0f}';

/// The last code point that there can be
pub const LAST: u32 = 0x10_ffff;

/// Something that people choose
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Item {
    /// A code point, which may not be a character
    Char(u32),
    /// Its number in the table. It can have several characters.
    Emoji(u16),
}

/// Characters after each other of the same category
struct Run {
    first: u32,
    last: u32,
    category: &'static str,
    names: Names,
}

enum Names {
    /// Where the first one is in `Data::names`
    Each(usize),
    Same(&'static str),
}

#[derive(Debug, PartialEq)]
pub struct Block {
    pub first: u32,
    pub last: u32,
    pub name: &'static str,
}

pub struct Script {
    pub name: &'static str,
    pub spans: Vec<(u32, u32)>,
}

pub struct Emoji {
    pub text: &'static str,
    /// With the first of the tones, or empty
    toned: &'static str,
    pub version: &'static str,
    pub name: &'static str,
    /// With lines between them, as those of a [`Note`]
    pub words: &'static str,
}

#[derive(Default)]
pub struct Note {
    pub short: &'static str,
    pub entity: &'static str,
    /// With `|` between them
    pub names: &'static str,
    pub related: Vec<u32>,
    pub words: &'static str,
}

pub struct Data {
    runs: Vec<Run>,
    names: Vec<Range<usize>>,
    /// All names, one after the other
    text: String,
    pub blocks: Vec<Block>,
    pub scripts: Vec<Script>,
    /// All spans of the scripts, and whose they are
    spans: Vec<(u32, u32, usize)>,
    pub emoji: Vec<Emoji>,
    /// The groups of emoji, and which are in them
    pub groups: Vec<(&'static str, Range<u16>)>,
    /// Without [`AS_EMOJI`]
    by_text: HashMap<String, u16>,
    notes: HashMap<u32, Note>,
}

fn hex(text: &str) -> u32 {
    u32::from_str_radix(text, 16).unwrap_or(0)
}

/// `1F00-1FFF` or `1F00`
fn span(text: &str) -> (u32, u32) {
    let (first, last) = text.split_once('-').unwrap_or((text, text));
    (hex(first), hex(last))
}

/// Where the first words of a name end
fn end_of_words(name: &str, count: usize) -> usize {
    let mut ends = name.match_indices(' ').map(|(i, _)| i);
    let last = count.checked_sub(1);
    last.map_or(0, |last| ends.nth(last).unwrap_or(name.len()))
}

fn without_look(text: &str) -> String {
    text.chars().filter(|c| *c != AS_EMOJI).collect()
}

impl Data {
    fn read() -> Self {
        let mut data = Self {
            runs: Vec::new(),
            names: Vec::new(),
            text: String::new(),
            blocks: Vec::new(),
            scripts: Vec::new(),
            spans: Vec::new(),
            emoji: Vec::new(),
            groups: Vec::new(),
            by_text: HashMap::new(),
            notes: HashMap::new(),
        };
        data.read_names(include_str!("../data/names.txt"));
        data.read_emoji(include_str!("../data/emoji.txt"));
        for line in include_str!("../data/blocks.txt").lines() {
            let (range, name) = line.split_once(' ').unwrap_or_default();
            let (first, last) = span(range);
            data.blocks.push(Block { first, last, name });
        }
        for line in include_str!("../data/scripts.txt").lines() {
            let (name, spans) = line.split_once(": ").unwrap_or_default();
            let spans: Vec<_> = spans.split(' ').map(span).collect();
            let number = data.scripts.len();
            let all = spans.iter().map(|(first, last)| (*first, *last, number));
            data.spans.extend(all);
            data.scripts.push(Script { name, spans });
        }
        data.spans.sort_unstable();
        for line in include_str!("../data/notes.txt").lines() {
            let mut parts = line.split('\t');
            let mut next = || parts.next().unwrap_or_default();
            let code = hex(next());
            let note = Note {
                short: next(),
                entity: next(),
                names: next(),
                related: next().split_whitespace().map(hex).collect(),
                words: next(),
            };
            data.notes.insert(code, note);
        }
        data
    }

    fn read_names(&mut self, table: &'static str) {
        let mut next = 0;
        let mut before = 0..0;
        for line in table.lines() {
            if let Some(line) = line.strip_prefix('@') {
                let mut parts = line.splitn(3, ' ');
                let range = parts.next().unwrap_or_default();
                let (first, last) = span(range);
                let category = parts.next().unwrap_or_default();
                let names = match parts.next() {
                    Some(name) => Names::Same(name),
                    None => Names::Each(self.names.len()),
                };
                self.runs.push(Run {
                    first,
                    last,
                    category,
                    names,
                });
                next = first;
                continue;
            }
            let count = line.chars().next().and_then(|c| c.to_digit(36));
            let count = count.unwrap_or(0) as usize;
            let rest = line.get(1..).unwrap_or_default();
            let shared =
                before.start..before.start + end_of_words(&self.text[before.clone()], count);
            let start = self.text.len();
            self.text.extend_from_within(shared);
            if count > 0 && !rest.is_empty() {
                self.text.push(' ');
            }
            self.text.push_str(rest);
            before = start..self.text.len();
            self.names.push(before.clone());
            if let Some(run) = self.runs.last_mut() {
                run.last = next;
            }
            next += 1;
        }
    }

    fn read_emoji(&mut self, table: &'static str) {
        for line in table.lines() {
            let count = self.emoji.len() as u16;
            if let Some(name) = line.strip_prefix('@') {
                self.groups.push((name, count..count));
                continue;
            }
            let mut parts = line.split('\t');
            let mut next = || parts.next().unwrap_or_default();
            let emoji = Emoji {
                text: next(),
                toned: next(),
                version: next(),
                name: next(),
                words: next(),
            };
            self.by_text.insert(without_look(emoji.text), count);
            self.emoji.push(emoji);
            if let Some((_, range)) = self.groups.last_mut() {
                range.end = count + 1;
            }
        }
    }

    fn run(&self, code: u32) -> Option<&Run> {
        let at = self.runs.partition_point(|r| r.last < code);
        self.runs.get(at).filter(|r| r.first <= code)
    }

    /// The short name of its category, such as `Lu`. Those that aren't assigned are `Cn`.
    pub fn category(&self, code: u32) -> &'static str {
        self.run(code).map_or("Cn", |r| r.category)
    }

    /// The name that Unicode has given it
    pub fn name(&self, code: u32) -> Option<String> {
        let run = self.run(code)?;
        match run.names {
            Names::Each(first) => {
                let name = &self.text[self.names[first + (code - run.first) as usize].clone()];
                (!name.is_empty()).then(|| name.to_owned())
            }
            Names::Same("Hangul Syllable") => Some(hangul(code - run.first)),
            Names::Same(name) if name.starts_with("CJK") => {
                Some(format!("CJK UNIFIED IDEOGRAPH-{code:X}"))
            }
            Names::Same(name) if name.starts_with("Tangut") => {
                Some(format!("TANGUT IDEOGRAPH-{code:X}"))
            }
            Names::Same(_) => None,
        }
    }

    /// All that have a name of their own, with it
    pub fn named(&self) -> impl Iterator<Item = (u32, &str)> {
        let runs = self.runs.iter().filter_map(|r| match r.names {
            Names::Each(first) => Some((r, first)),
            Names::Same(_) => None,
        });
        let each = runs.flat_map(|(r, first)| {
            (r.first..=r.last).map(move |code| (code, first + (code - r.first) as usize))
        });
        each.map(move |(code, at)| (code, &self.text[self.names[at].clone()]))
    }

    pub fn block(&self, code: u32) -> Option<&Block> {
        let at = self.blocks.partition_point(|b| b.last < code);
        self.blocks.get(at).filter(|b| b.first <= code)
    }

    pub fn script(&self, code: u32) -> Option<&'static str> {
        let at = self.spans.partition_point(|s| s.1 < code);
        let (.., script) = self.spans.get(at).filter(|s| s.0 <= code)?;
        Some(self.scripts[*script].name)
    }

    pub fn note(&self, code: u32) -> Option<&Note> {
        self.notes.get(&code)
    }

    /// The code of something like `rarr`
    pub fn entity(&self, name: &str) -> Option<u32> {
        let mut all = self.notes.iter();
        all.find(|(_, n)| !name.is_empty() && n.entity == name)
            .map(|(code, _)| *code)
    }

    /// The text, with a color of the skin if it can have one. From 1 to 5, or 0 for none.
    pub fn text(&self, item: Item, tone: usize) -> String {
        match item {
            Item::Char(code) => char::from_u32(code).map(String::from).unwrap_or_default(),
            Item::Emoji(number) => {
                let emoji = &self.emoji[number as usize];
                match tone.checked_sub(1).and_then(|t| TONES.get(t)) {
                    Some(tone) if !emoji.toned.is_empty() => {
                        emoji.toned.replace(TONES[0], &tone.to_string())
                    }
                    _ => emoji.text.to_owned(),
                }
            }
        }
    }

    pub fn has_tones(&self, item: Item) -> bool {
        matches!(item, Item::Emoji(number) if !self.emoji[number as usize].toned.is_empty())
    }

    /// What a text is, if it is only one, and the tone that it has
    pub fn item(&self, text: &str) -> Option<(Item, usize)> {
        let mut chars = text.chars();
        let single = chars.next().filter(|_| chars.next().is_none());
        let plain = without_look(text);
        let found = self.by_text.get(&plain);
        // Something like © is an emoji only if that is what it asks for.
        let is_emoji =
            |n: &&u16| single.is_none() || !self.emoji[**n as usize].text.contains(AS_EMOJI);
        if let Some(number) = found.filter(is_emoji) {
            return Some((Item::Emoji(*number), 0));
        }
        if let Some(c) = single {
            return Some((Item::Char(c.into()), 0));
        }
        let tone = plain
            .chars()
            .find_map(|c| TONES.iter().position(|t| *t == c))?
            + 1;
        let bare: String = plain.chars().filter(|c| !TONES.contains(c)).collect();
        let item = Item::Emoji(*self.by_text.get(&bare)?);
        (without_look(&self.text(item, tone)) == plain).then_some((item, tone))
    }

    /// The emoji at the start of a text, and how many bytes of it that is
    pub fn emoji_at(&self, text: &str) -> Option<(Item, usize)> {
        // The longest are flags of regions and families.
        let ends = text.char_indices().map(|(i, c)| i + c.len_utf8()).take(16);
        let ends: Vec<_> = ends.collect();
        ends.into_iter()
            .rev()
            .find_map(|end| match self.item(&text[..end]) {
                Some((item @ Item::Emoji(_), _)) => Some((item, end)),
                _ => None,
            })
    }
}

/// They are made of two or three letters.
fn hangul(number: u32) -> String {
    const FIRST: [&str; 19] = [
        "G", "GG", "N", "D", "DD", "R", "M", "B", "BB", "S", "SS", "", "J", "JJ", "C", "K", "T",
        "P", "H",
    ];
    const VOWEL: [&str; 21] = [
        "A", "AE", "YA", "YAE", "EO", "E", "YEO", "YE", "O", "WA", "WAE", "OE", "YO", "U", "WEO",
        "WE", "WI", "YU", "EU", "YI", "I",
    ];
    const LAST: [&str; 28] = [
        "", "G", "GG", "GS", "N", "NJ", "NH", "D", "L", "LG", "LM", "LB", "LS", "LT", "LP", "LH",
        "M", "B", "BS", "S", "SS", "NG", "J", "C", "K", "T", "P", "H",
    ];
    let number = number as usize;
    let (first, rest) = (number / 588, number % 588);
    let first = FIRST.get(first).copied().unwrap_or_default();
    let (vowel, last) = (VOWEL[rest / 28], LAST[rest % 28]);
    format!("HANGUL SYLLABLE {first}{vowel}{last}")
}

/// `1F44B-1F3FD`, for what can't be written into every file and message as it is
pub fn codes(text: &str) -> String {
    let codes: Vec<_> = text
        .chars()
        .map(|c| format!("{:X}", u32::from(c)))
        .collect();
    codes.join("-")
}

/// The text of [`codes`]
pub fn from_codes(codes: &str) -> Option<String> {
    let code = |c| char::from_u32(u32::from_str_radix(c, 16).ok()?);
    let text: Option<String> = codes.split(['-', ' ']).map(code).collect();
    text.filter(|t| !t.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        let name = |c: char| DATA.name(c.into()).unwrap_or_default();
        assert_eq!(name('→'), "RIGHTWARDS ARROW");
        assert_eq!(name('9'), "DIGIT NINE");
        assert_eq!(name('é'), "LATIN SMALL LETTER E WITH ACUTE");
        assert_eq!(name('漢'), "CJK UNIFIED IDEOGRAPH-6F22");
        assert_eq!(name('각'), "HANGUL SYLLABLE GAG");
        assert_eq!(name('힣'), "HANGUL SYLLABLE HIH");
        assert_eq!(name('\u{10fffd}'), "");
        assert_eq!(name('\n'), "");
        assert_eq!(DATA.note(0xa).unwrap().short, "LF");
        assert_eq!(DATA.name(0x378), None);
        // The last one in the table
        assert_eq!(name('\u{e01ef}'), "VARIATION SELECTOR-256");
        assert!(DATA.named().count() > 40_000);
        assert!(DATA.named().any(|n| n == (0x41, "LATIN CAPITAL LETTER A")));
    }

    #[test]
    fn where_they_belong() {
        let all = |c: u32| {
            let block = DATA.block(c).map(|b| b.name);
            (DATA.category(c), block, DATA.script(c))
        };
        assert_eq!(all('a' as u32), ("Ll", Some("Basic Latin"), Some("Latin")));
        assert_eq!(
            all('∑' as u32),
            ("Sm", Some("Mathematical Operators"), Some("Common"))
        );
        assert_eq!(all('Ж' as u32), ("Lu", Some("Cyrillic"), Some("Cyrillic")));
        assert_eq!(all(0x378), ("Cn", Some("Greek and Coptic"), None));
        assert_eq!(all(0xd800).0, "Cs");
        assert_eq!(
            all(LAST),
            ("Cn", Some("Supplementary Private Use Area-B"), None)
        );
    }

    #[test]
    fn emoji_and_their_tones() {
        let wave = DATA.item("👋").unwrap();
        assert!(matches!(wave, (Item::Emoji(_), 0)));
        assert_eq!(DATA.text(wave.0, 3), "👋🏽");
        assert_eq!(DATA.item("👋🏽"), Some((wave.0, 3)));
        let (couple, tone) = DATA.item("🧑🏿‍🤝‍🧑🏿").unwrap();
        assert_eq!((DATA.text(couple, 0).as_str(), tone), ("🧑‍🤝‍🧑", 5));
        let (grin, _) = DATA.item("😀").unwrap();
        assert!(!DATA.has_tones(grin) && DATA.has_tones(wave.0));
        assert_eq!(DATA.text(grin, 3), "😀");
        // With and without the character that asks for color
        assert_eq!(DATA.item("©"), Some((Item::Char(0xa9), 0)));
        assert!(matches!(DATA.item("©\u{fe0f}"), Some((Item::Emoji(_), 0))));
        assert_eq!(DATA.item("🕵🏻‍♂"), DATA.item("🕵🏻‍♂️"));
        assert_eq!(DATA.item("ab"), None);
        assert_eq!(DATA.item(""), None);
        let (_, length) = DATA.emoji_at("👩‍🚒👋").unwrap();
        assert_eq!(length, "👩‍🚒".len());
        assert_eq!(DATA.groups.len(), 9);
        assert_eq!(DATA.groups[8].1.end as usize, DATA.emoji.len());
    }

    #[test]
    fn there_and_back() {
        assert_eq!(codes("👋🏽"), "1F44B-1F3FD");
        assert_eq!(from_codes("1F44B-1F3FD").as_deref(), Some("👋🏽"));
        for wrong in ["", "x", "D800", "110000", "41-"] {
            assert_eq!(from_codes(wrong), None, "{wrong}");
        }
        assert_eq!(DATA.entity("rarr"), Some(0x2192));
        assert_eq!(DATA.entity(""), None);
    }
}

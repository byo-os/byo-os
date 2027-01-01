//! Pinyin and zhuyin to hanzi. What was typed is divided into syllables in all ways that make sense, and all words that
//! these can be make a lattice. The best way through it is the most likely sequence of words: by how often each is used, and
//! how often it follows the one before it, if there is a file for that. Costs are -500 × ln(probability).

use crate::Candidate;
use crate::history::{Entries, History};
use crate::keys::Keys;
use crate::table::{Table, text_at, u16_at, u32_at};
use crate::zhuyin;
use std::collections::{HashMap, HashSet};
use std::io::{Error, ErrorKind, Result};
use std::ops::{Range, RangeInclusive};
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

/// How the files are laid out, for what writes them.
#[doc(hidden)]
pub mod layout {
    pub const SIMPLIFIED: &str = "chinese-simplified.dict";
    pub const TRADITIONAL: &str = "chinese-traditional.dict";
    pub const KIND: &[u8; 4] = b"zho1";

    // Sections of the words
    /// Readings, as numbers of syllables, plus 1
    pub const KEY_OFFSETS: usize = 0;
    pub const KEY_SYMBOLS: usize = 1;
    /// The first word of each reading, a u32, and how many words there are at the end
    pub const FIRST: usize = 2;
    /// The cost of the word, and what this reading and way to write it costs, as u16; its text and its number, as u32. Those
    /// of a reading are sorted by cost.
    pub const WORDS: usize = 3;
    /// Texts, and after each a byte for the tone of each character: the usual one in the lowest 3 bits, and all that
    /// there are, the first in bit 3
    pub const TEXTS: usize = 4;
    /// Names of the syllables, sorted, a line for each
    pub const SYLLABLES: usize = 5;
    pub const WORD: usize = 12;

    /// How words follow each other. This is a file of its own, as its data has another licence.
    pub const PAIRS: &str = "chinese-pairs.dict";
    pub const PAIRS_KIND: &[u8; 4] = b"zhp1";
    /// The index in the other sections for the number of each word, a u32
    pub const INDEX: usize = 0;
    /// The cost of a word, and what it costs more if it follows something that it isn't known to follow: u16 and i16
    pub const SINGLE: usize = 1;
    /// The first pair of each word, a u32, and how many there are at the end
    pub const PAIR_FIRST: usize = 2;
    /// 3 bytes: the index of the word that follows in the upper 17 bits, and the cost in steps
    pub const PAIR: usize = 3;
    pub const PAIR_STEP: i32 = 80;
    pub const PAIR_COST_BITS: u32 = 7;

    /// The number that stands for what is before a sentence. It is that of a comma, as how sentences begin isn't in the data.
    pub const BEGINNING: u32 = 0;
    pub const NONE: u32 = u32::MAX;
}
use layout::*;

/// Letters that begin a syllable which isn't typed as a whole
const INITIALS: [&str; 23] = [
    "b", "p", "m", "f", "d", "t", "n", "l", "g", "k", "h", "j", "q", "x", "zh", "ch", "sh", "r",
    "z", "c", "s", "y", "w",
];
/// Two that mean the same
const ALIASES: [(&str, &str); 2] = [("lve", "lue"), ("nve", "nue")];
const LONGEST_SYLLABLE: usize = 6;
/// Keys with several letters, as on old phones: from `②` for a, b and c to `⑨`. Plain digits are tones.
const NINE: [&str; 8] = ["abc", "def", "ghi", "jkl", "mno", "pqrs", "tuv", "wxyz"];
const LONGEST_WORD: usize = 16;

/// What it costs if only the beginning of a syllable was typed, and if nothing follows, as it may not be finished
const ABBREVIATED: i32 = 2500;
const UNFINISHED: i32 = 1500;
/// If the last syllable is one, but could also be the beginning of a longer one
const LONGER: i32 = 3000;
/// `xian` is rather one syllable than `xi'an`, unless that is written like this.
const VOWEL: i32 = 300;
const SIMILAR: i32 = 1500;
const OTHER_TONE: i32 = 500;
/// There are regional differences, which are only a few in a word.
const WRONG_TONE: i32 = 4000;
const WRONG_TONE_IN_WORD: i32 = 2500;
const LITERAL: i32 = 10_000;
/// So that longer words are preferred to more words. This is a bit better in tests.
const EACH_WORD: i32 = 400;
/// What a word costs that only the person knows
const OWN_WORD: i32 = 4000;
/// How much better something is than the best with its reading because it was chosen before, and if it was the last one chosen
const LEARNED: i32 = 1000;
const LEARNED_LAST: i32 = 1500;
/// How many words with the same place are looked at, and how many ways to each place
const MOST_WORDS: usize = 24;
const MOST_WAYS: usize = 12;
/// Steps for finding words, for each place
const MOST_STEPS: usize = 6_000;
/// More is converted only up to here.
const LONGEST: usize = 240;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Simplified,
    Traditional,
}

/// Sounds that many people don't distinguish. What is typed then also stands for the other one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fuzzy {
    /// z and zh, c and ch, s and sh
    pub retroflex: bool,
    /// an and ang, en and eng, in and ing
    pub nasal: bool,
    /// n and l
    pub n_l: bool,
    /// f and h
    pub f_h: bool,
}

/// A syllable that can be at a place of what was typed.
struct Edge {
    end: usize,
    syllables: RangeInclusive<u16>,
    tone: u8,
    cost: i32,
    /// Only as a part of a longer word
    inner: bool,
}

struct Typed {
    chars: Vec<char>,
    /// The first place that isn't an apostrophe
    begin: usize,
    edges: Vec<Vec<Edge>>,
}

struct Node {
    start: usize,
    end: usize,
    /// Of the word, without what is before it
    cost: i32,
    /// More for how it was typed
    extra: i32,
    /// `NONE` if it isn't a word of the dictionary
    number: u32,
    text: Text,
    /// Where its syllables end
    ends: Rc<[usize]>,
    total: i32,
    before: Option<usize>,
}

#[derive(Clone)]
enum Text {
    Pool(u32),
    Own(String),
}

struct Learned {
    syllables: Vec<u16>,
    text: String,
    /// The cost and number of the word, if it is one
    cost: i32,
    number: u32,
    extra: i32,
}

type LearnedWords = HashMap<u16, Vec<Learned>>;

pub struct Chinese {
    table: Table,
    pairs: Option<Table>,
    syllables: Vec<String>,
    /// Syllables that sound like each one
    similar: Vec<Vec<u16>>,
    variant: Variant,
    history: History,
    /// What is in the history, by the first syllable. `None` if it has to be read again.
    learned: Mutex<Option<Arc<LearnedWords>>>,
}

impl Chinese {
    /// Opens `chinese-simplified.dict` or `chinese-traditional.dict` of a folder, and `chinese-pairs.dict` if it is there.
    pub fn open(folder: &Path, variant: Variant) -> Result<Chinese> {
        let name = match variant {
            Variant::Simplified => SIMPLIFIED,
            Variant::Traditional => TRADITIONAL,
        };
        let table = Table::open(&folder.join(name), KIND)?;
        let pairs = Table::open(&folder.join(PAIRS), PAIRS_KIND).ok();
        Self::new(table, pairs, variant)
    }

    #[doc(hidden)]
    pub fn from_bytes(words: Vec<u8>, pairs: Option<Vec<u8>>, variant: Variant) -> Result<Chinese> {
        let pairs = pairs
            .map(|bytes| Table::from_bytes(bytes, PAIRS_KIND))
            .transpose()?;
        Self::new(Table::from_bytes(words, KIND)?, pairs, variant)
    }

    fn new(table: Table, pairs: Option<Table>, variant: Variant) -> Result<Chinese> {
        let syllables: Vec<String> = std::str::from_utf8(table.section(SYLLABLES))
            .unwrap_or("")
            .lines()
            .map(str::to_owned)
            .collect();
        if syllables.is_empty() || syllables.len() > 1000 || !syllables.is_sorted() {
            return Err(Error::new(ErrorKind::InvalidData, "a damaged dictionary"));
        }
        // The numbers of words only mean the same if the files were made together.
        let pairs = pairs.filter(|pairs| pairs.stamp() == table.stamp());
        Ok(Chinese {
            similar: vec![Vec::new(); syllables.len()],
            table,
            pairs,
            syllables,
            variant,
            history: History::default(),
            learned: Mutex::default(),
        })
    }

    /// Remembers what is chosen in `chinese-simplified.txt` or `chinese-traditional.txt` of a folder.
    pub fn with_history(mut self, folder: &Path) -> Chinese {
        self.history = History::open(folder.join(match self.variant {
            Variant::Simplified => "chinese-simplified.txt",
            Variant::Traditional => "chinese-traditional.txt",
        }));
        self.learned = Mutex::default();
        self
    }

    pub fn with_fuzzy(mut self, fuzzy: Fuzzy) -> Chinese {
        self.set_fuzzy(fuzzy);
        self
    }

    pub fn set_fuzzy(&mut self, fuzzy: Fuzzy) {
        self.similar = self
            .syllables
            .iter()
            .map(|syllable| {
                let mut others: Vec<u16> = similar(syllable, fuzzy)
                    .iter()
                    .filter_map(|other| self.syllable(other))
                    .collect();
                others.sort_unstable();
                others.dedup();
                others
            })
            .collect();
    }

    /// The syllables of what was typed, as it was typed: `xianshi` is `xian` and `shi`, and `nh` is `n` and `h`. Apostrophes
    /// divide them and are left out. What comes out depends on which words there are.
    pub fn split(&self, typed: &str) -> Vec<String> {
        // Keys with several letters are shown as what comes first was said.
        if typed.contains(|c| nine(c).is_some())
            && let Some(first) = self.candidates(typed, 1).first()
            && let Some(reading) = self.reading(typed, &first.text)
        {
            return reading.split(' ').map(str::to_owned).collect();
        }
        let typed = self.parse(typed);
        let nodes = self.nodes(&typed);
        let mut start = typed.begin;
        let mut out = Vec::new();
        for node in self.best(&typed, &nodes) {
            for &end in nodes[node].ends.iter() {
                let part: String = typed.chars[start..end]
                    .iter()
                    .filter(|&&char| char != '\'')
                    .collect();
                if !part.is_empty() {
                    out.push(part);
                }
                start = end;
            }
        }
        out
    }

    /// What pinyin or zhuyin can be: first the best sentence for all of it, then words for its beginning, the longest first,
    /// down to single characters. Tones can be typed, as numbers or as the signs of zhuyin, but don't have to be.
    ///
    /// The `length` of a candidate says how much of what was typed it covers, with an apostrophe after it. If that isn't all,
    /// the rest is converted in the same way after it was chosen.
    pub fn candidates(&self, typed: &str, limit: usize) -> Vec<Candidate> {
        let typed = self.parse(typed);
        let nodes = self.nodes(&typed);
        let mut texts = HashSet::new();
        let mut out = Vec::new();
        let mut add = |text: String, length: usize| {
            if out.len() < limit && !text.is_empty() && texts.insert(text.clone()) {
                out.push(Candidate {
                    text,
                    length,
                    note: None,
                });
            }
        };
        let sentence: String = self
            .best(&typed, &nodes)
            .iter()
            .map(|&node| self.text(&nodes[node].text))
            .collect();
        add(sentence, typed.chars.len());
        for node in self.words(&typed) {
            add(self.text(&node.text), node.end);
        }
        out
    }

    /// Remembers what was chosen for something that was typed, so that it comes first the next time. If somebody has put
    /// together a word out of parts, this should get all of it at once, as it becomes a word then.
    pub fn learn(&self, typed: &str, text: &str) {
        if let Some(reading) = self.reading(typed, text) {
            self.history.learn(&reading, text);
            self.forget_learned();
        }
    }

    pub fn forget(&self, typed: &str, text: &str) {
        if let Some(reading) = self.reading(typed, text) {
            self.history.forget(&reading, text);
            self.forget_learned();
        }
    }

    fn forget_learned(&self) {
        *self.learned.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    // Syllables

    fn syllable(&self, name: &str) -> Option<u16> {
        let name = ALIASES
            .iter()
            .find(|(alias, _)| *alias == name)
            .map_or(name, |(_, usual)| usual);
        self.syllables
            .binary_search_by(|other| other.as_str().cmp(name))
            .ok()
            .map(|index| index as u16)
    }

    /// Those that begin with these letters.
    fn beginning_with(&self, letters: &str) -> Option<RangeInclusive<u16>> {
        let start = self
            .syllables
            .partition_point(|syllable| syllable.as_str() < letters);
        let count = self.syllables[start..]
            .iter()
            .take_while(|syllable| syllable.starts_with(letters))
            .count();
        (count > 0).then(|| start as u16..=(start + count - 1) as u16)
    }

    fn parse(&self, typed: &str) -> Typed {
        let chars: Vec<char> = typed
            .chars()
            .take(LONGEST)
            .map(|char| match char {
                'ü' | 'Ü' => 'v',
                '’' => '\'',
                _ => char.to_ascii_lowercase(),
            })
            .collect();
        let begin = chars
            .iter()
            .position(|&char| char != '\'')
            .unwrap_or(chars.len());
        let edges = (0..chars.len())
            .map(|start| {
                let mut edges = Vec::new();
                if chars[start].is_ascii_lowercase() {
                    self.latin(&chars, start, begin, &mut edges);
                } else if zhuyin::place(chars[start]).is_some() {
                    self.zhuyin(&chars, start, &mut edges);
                } else if nine(chars[start]).is_some() {
                    self.nine(&chars, start, &mut edges);
                }
                edges
            })
            .collect();
        Typed {
            chars,
            begin,
            edges,
        }
    }

    /// All syllables that some keys with several letters can stand for
    fn nine(&self, chars: &[char], start: usize, edges: &mut Vec<Edge>) {
        let keys: Vec<&str> = chars[start..].iter().map_while(|c| nine(*c)).collect();
        for (index, name) in self.syllables.iter().enumerate() {
            let fits = name.chars().zip(&keys).all(|(c, key)| key.contains(c));
            let (length, count) = (name.len(), keys.len());
            let is_last = start + count == chars.len();
            if !fits || (length > count && !is_last) {
                continue;
            }
            let index = index as u16;
            if length <= count {
                self.whole(chars, start + length, index, 0, edges);
            } else {
                edges.push(Edge {
                    end: chars.len(),
                    syllables: index..=index,
                    tone: 0,
                    cost: UNFINISHED,
                    inner: false,
                });
            }
        }
    }

    fn latin(&self, chars: &[char], start: usize, begin: usize, edges: &mut Vec<Edge>) {
        let letters: String = chars[start..]
            .iter()
            .take(LONGEST_SYLLABLE)
            .take_while(|char| char.is_ascii_lowercase())
            .collect();
        for length in 1..=letters.len() {
            let Some(syllable) = self.syllable(&letters[..length]) else {
                continue;
            };
            let vowel = letters.starts_with(['a', 'e', 'o'])
                && start > begin
                && chars[start - 1].is_ascii_lowercase();
            self.whole(
                chars,
                start + length,
                syllable,
                if vowel { VOWEL } else { 0 },
                edges,
            );
        }
        // If something can begin here that is written out, it isn't an abbreviation.
        let is_whole = !edges.is_empty();
        for length in 1..=letters.len() {
            let part = &letters[..length];
            let end = start + length;
            let is_last = end == chars.len();
            let cost = match (is_last, self.syllable(part).is_some()) {
                (true, true) => LONGER,
                (true, false) => UNFINISHED,
                (false, _) if !is_whole && INITIALS.contains(&part) => ABBREVIATED,
                _ => continue,
            };
            if let Some(syllables) = self.beginning_with(part) {
                edges.push(Edge {
                    end: after_apostrophes(chars, end),
                    syllables,
                    tone: 0,
                    cost,
                    inner: cost == LONGER,
                });
            }
        }
    }

    /// Adds a syllable that ends somewhere, with the tone after it, and others that sound like it.
    fn whole(&self, chars: &[char], end: usize, syllable: u16, cost: i32, edges: &mut Vec<Edge>) {
        let tone = chars
            .get(end)
            .and_then(|char| char.to_digit(10))
            .filter(|tone| *tone <= 5);
        let end = after_apostrophes(chars, end + usize::from(tone.is_some()));
        let tone = tone.map_or(0, |tone| if tone == 0 { 5 } else { tone as u8 });
        self.add(end, syllable, tone, cost, edges);
    }

    fn add(&self, end: usize, syllable: u16, tone: u8, cost: i32, edges: &mut Vec<Edge>) {
        let mut add = |syllable: u16, cost: i32| {
            edges.push(Edge {
                end,
                syllables: syllable..=syllable,
                tone,
                cost,
                inner: false,
            });
        };
        add(syllable, cost);
        for &other in &self.similar[usize::from(syllable)] {
            add(other, cost + SIMILAR);
        }
    }

    fn zhuyin(&self, chars: &[char], start: usize, edges: &mut Vec<Edge>) {
        let mut last = None;
        let length = chars[start..]
            .iter()
            .take_while(|&&char| {
                let place = zhuyin::place(char);
                let goes_on = place.is_some() && place > last;
                last = place;
                goes_on
            })
            .count();
        for length in (1..=length).rev() {
            let letters: String = chars[start..start + length].iter().collect();
            let end = after_apostrophes(chars, start + length);
            if let Some(pinyin) = zhuyin::to_pinyin(&letters) {
                let tone = pinyin.chars().last().and_then(|last| last.to_digit(10));
                let name = pinyin.trim_end_matches(|char: char| char.is_ascii_digit());
                if let Some(syllable) = self.syllable(name) {
                    self.add(end, syllable, tone.unwrap_or(0) as u8, 0, edges);
                }
            }
            if length == 1
                && let Some(initial) = zhuyin::initial(chars[start])
                && let Some(syllables) = self.beginning_with(initial)
            {
                let is_last = end == chars.len();
                edges.push(Edge {
                    end,
                    syllables,
                    tone: 0,
                    cost: if is_last { UNFINISHED } else { ABBREVIATED },
                    inner: !edges.is_empty(),
                });
            }
            if !edges.is_empty() {
                break;
            }
        }
    }

    // Words

    fn keys(&self) -> Keys<'_> {
        Keys::new(
            self.table.section(KEY_OFFSETS),
            self.table.section(KEY_SYMBOLS),
            2,
        )
    }

    fn words_of(&self, key: usize) -> Range<usize> {
        let first = self.table.section(FIRST);
        let count = self.table.section(WORDS).len() / WORD;
        let start = u32_at(first, key * 4) as usize;
        start..(u32_at(first, key * 4 + 4) as usize).min(count)
    }

    /// Cost, share of the reading, place of the text and number of a word.
    fn word(&self, word: usize) -> (i32, i32, u32, u32) {
        let words = self.table.section(WORDS);
        let at = word * WORD;
        let number = u32_at(words, at + 8);
        let cost = self
            .index(number)
            .map_or(u16_at(words, at).into(), |index| self.single(index).0);
        (
            cost,
            u16_at(words, at + 2).into(),
            u32_at(words, at + 4),
            number,
        )
    }

    fn text(&self, text: &Text) -> String {
        match text {
            Text::Pool(place) => text_at(self.table.section(TEXTS), *place as usize).0.into(),
            Text::Own(text) => text.clone(),
        }
    }

    fn tones_cost(&self, text: u32, tones: &[u8]) -> i32 {
        if tones.iter().all(|&tone| tone == 0) {
            return 0;
        }
        let texts = self.table.section(TEXTS);
        let (_, after) = text_at(texts, text as usize);
        tones
            .iter()
            .enumerate()
            .filter(|(_, tone)| **tone != 0)
            .map(|(index, &tone)| {
                let known = texts.get(after + index).copied().unwrap_or(0);
                if known & 7 == tone {
                    0
                } else if known >> (tone + 2) & 1 == 1 {
                    OTHER_TONE
                } else if tones.len() == 1 {
                    WRONG_TONE
                } else {
                    WRONG_TONE_IN_WORD
                }
            })
            .sum()
    }

    /// Where a word is in the file with the pairs.
    fn index(&self, number: u32) -> Option<usize> {
        let index = u32_at(self.pairs.as_ref()?.section(INDEX), number as usize * 4);
        (number != NONE && index != NONE).then_some(index as usize)
    }

    fn single(&self, index: usize) -> (i32, i32) {
        let single = self
            .pairs
            .as_ref()
            .map_or(&[][..], |pairs| pairs.section(SINGLE));
        (
            u16_at(single, index * 4).into(),
            (u16_at(single, index * 4 + 2) as i16).into(),
        )
    }

    /// The cost of a word after another one. `cost` is what it costs by itself.
    fn follows(&self, before: Option<usize>, index: Option<usize>, cost: i32) -> i32 {
        let (Some(pairs), Some(before)) = (&self.pairs, before) else {
            return cost;
        };
        if let Some(index) = index {
            let first = pairs.section(PAIR_FIRST);
            let list = pairs.section(PAIR);
            let pair = |at: usize| match list.get(at * 3..at * 3 + 3) {
                Some(&[a, b, c]) => u32::from_le_bytes([a, b, c, 0]),
                _ => u32::MAX,
            };
            let mut start = u32_at(first, before * 4) as usize;
            let mut end = u32_at(first, before * 4 + 4) as usize;
            while start < end {
                let middle = start + (end - start) / 2;
                let pair = pair(middle);
                match ((pair >> PAIR_COST_BITS) as usize).cmp(&index) {
                    std::cmp::Ordering::Less => start = middle + 1,
                    std::cmp::Ordering::Greater => end = middle,
                    std::cmp::Ordering::Equal => {
                        return (pair & ((1 << PAIR_COST_BITS) - 1)) as i32 * PAIR_STEP;
                    }
                }
            }
        }
        cost + self.single(before).1
    }

    /// Everything that can be at each place, sorted by where it begins.
    fn nodes(&self, typed: &Typed) -> Vec<Node> {
        let learned = self.learned();
        let mut nodes = Vec::new();
        let mut reached = vec![false; typed.chars.len() + 1];
        reached[typed.begin] = true;
        for start in typed.begin..typed.chars.len() {
            if !reached[start] {
                continue;
            }
            let mut search = Search::new(self, typed, start, MOST_WORDS);
            search.run();
            let mut found = search.found;
            // Single characters are too often a part of something else to prefer one of them in sentences.
            let whole = |node: &Node| node.start == typed.begin && node.end == typed.chars.len();
            found.extend(
                self.own_words(typed, start, &learned)
                    .into_iter()
                    .filter(|node| node.ends.len() > 1 || whole(node)),
            );
            if found.is_empty() {
                found.push(Node {
                    start,
                    end: after_apostrophes(&typed.chars, start + 1),
                    cost: LITERAL,
                    extra: 0,
                    number: NONE,
                    text: Text::Own(match typed.chars[start] {
                        '\'' => String::new(),
                        char => char.into(),
                    }),
                    ends: [after_apostrophes(&typed.chars, start + 1)].into(),
                    total: i32::MAX,
                    before: None,
                });
            }
            found.sort_by_key(|node| (node.end, node.cost + node.extra));
            let mut same = (0, 0);
            found.retain(|node| {
                same = if node.end == same.0 {
                    (same.0, same.1 + 1)
                } else {
                    (node.end, 1)
                };
                same.1 <= MOST_WORDS
            });
            for node in &found {
                reached[node.end] = true;
            }
            nodes.append(&mut found);
        }
        self.solve(typed, &mut nodes);
        nodes
    }

    fn solve(&self, typed: &Typed, nodes: &mut [Node]) {
        let mut ending: Vec<Vec<usize>> = vec![Vec::new(); typed.chars.len() + 1];
        let mut sorted = vec![false; typed.chars.len() + 1];
        let indices: Vec<Option<usize>> =
            nodes.iter().map(|node| self.index(node.number)).collect();
        let beginning = self.index(BEGINNING);
        for current in 0..nodes.len() {
            let start = nodes[current].start;
            if !sorted[start] {
                sorted[start] = true;
                ending[start].sort_by_key(|&node: &usize| nodes[node].total);
                ending[start].truncate(MOST_WAYS);
            }
            let node = &nodes[current];
            let cost = |before| self.follows(before, indices[current], node.cost);
            let (total, before) = if start == typed.begin {
                (cost(beginning), None)
            } else {
                match ending[start]
                    .iter()
                    .map(|&before| (nodes[before].total + cost(indices[before]), before))
                    .min()
                {
                    Some((total, before)) => (total, Some(before)),
                    None => continue,
                }
            };
            let node = &mut nodes[current];
            node.total = total + node.extra + EACH_WORD;
            node.before = before;
            ending[node.end].push(current);
        }
    }

    fn best(&self, typed: &Typed, nodes: &[Node]) -> Vec<usize> {
        let mut at = (0..nodes.len())
            .filter(|&node| nodes[node].end == typed.chars.len())
            .min_by_key(|&node| nodes[node].total);
        let mut path = Vec::new();
        while let Some(node) = at {
            path.push(node);
            at = nodes[node].before;
        }
        path.reverse();
        path
    }

    /// All words that what was typed can begin with, best first.
    fn words(&self, typed: &Typed) -> Vec<Node> {
        if typed.begin == typed.chars.len() {
            return Vec::new();
        }
        let mut search = Search::new(self, typed, typed.begin, usize::MAX);
        search.run();
        let mut found = search.found;
        found.append(&mut search.longer);
        found.extend(self.own_words(typed, typed.begin, &self.learned()));
        found.sort_by_key(|node| (std::cmp::Reverse(node.end), node.cost + node.extra));
        found
    }

    // What was learned

    fn learned(&self) -> Arc<LearnedWords> {
        let mut learned = self.learned.lock().unwrap_or_else(PoisonError::into_inner);
        learned
            .get_or_insert_with(|| Arc::new(self.read_history(&self.history.entries())))
            .clone()
    }

    fn read_history(&self, entries: &Entries) -> LearnedWords {
        let mut out = LearnedWords::new();
        for (reading, entry) in entries.iter() {
            let Some(syllables) = reading
                .split(' ')
                .map(|name| self.syllable(name))
                .collect::<Option<Vec<u16>>>()
            else {
                continue;
            };
            let last = entries.get(reading).iter().map(|entry| entry.used).max();
            let words = self.with_reading(&syllables);
            let best = words.iter().map(|(cost, share, ..)| cost + share).min();
            let known = words.iter().find(|(.., text)| *text == entry.text);
            let (cost, share, number) = known
                .map_or((OWN_WORD, 0, NONE), |&(cost, share, number, _)| {
                    (cost, share, number)
                });
            let better = if last == Some(entry.used) {
                LEARNED_LAST
            } else {
                LEARNED
            };
            out.entry(syllables[0]).or_default().push(Learned {
                syllables,
                text: entry.text.clone(),
                cost,
                number,
                extra: share + best.map_or(0, |best| (best - cost - share).min(0)) - better,
            });
        }
        out
    }

    /// Costs, shares, numbers and texts of the words with a reading.
    fn with_reading(&self, syllables: &[u16]) -> Vec<(i32, i32, u32, &str)> {
        let keys = self.keys();
        let mut range = 0..keys.len();
        for (depth, syllable) in syllables.iter().enumerate() {
            range = keys.narrow(range, depth, syllable + 1, syllable + 1);
        }
        if range.is_empty() || keys.length(range.start) != syllables.len() {
            return Vec::new();
        }
        let texts = self.table.section(TEXTS);
        self.words_of(range.start)
            .map(|word| self.word(word))
            .map(|(cost, share, text, number)| {
                (cost, share, number, text_at(texts, text as usize).0)
            })
            .collect()
    }

    fn own_words(&self, typed: &Typed, start: usize, learned: &LearnedWords) -> Vec<Node> {
        let mut out = Vec::new();
        if learned.is_empty() {
            return out;
        }
        for edge in &typed.edges[start] {
            for first in edge.syllables.clone() {
                for own in learned.get(&first).into_iter().flatten() {
                    let mut ends = Vec::new();
                    let Some(extra) = follow(typed, start, &own.syllables, &mut ends) else {
                        continue;
                    };
                    out.push(Node {
                        start,
                        end: ends.last().copied().unwrap_or(start),
                        cost: own.cost,
                        extra: extra + own.extra,
                        number: own.number,
                        text: Text::Own(own.text.clone()),
                        ends: ends.into(),
                        total: i32::MAX,
                        before: None,
                    });
                }
            }
        }
        out
    }

    /// The syllables of a text, if it can be what was typed.
    fn reading(&self, typed: &str, text: &str) -> Option<String> {
        const LONGEST_OWN: usize = 12;
        let typed = self.parse(typed);
        let characters: Vec<char> = text.chars().collect();
        if characters.is_empty() || characters.len() > LONGEST_OWN {
            return None;
        }
        // For each place, the cheapest way to get there with as many characters
        let mut ways: Vec<HashMap<usize, (i32, Vec<u16>)>> =
            vec![HashMap::new(); typed.chars.len() + 1];
        ways[typed.begin].insert(0, (0, Vec::new()));
        for start in typed.begin..typed.chars.len() {
            for (count, (cost, way)) in std::mem::take(&mut ways[start]) {
                let Some(character) = characters.get(count) else {
                    continue;
                };
                for edge in &typed.edges[start] {
                    for syllable in edge.syllables.clone() {
                        let mut buffer = [0; 4];
                        let character: &str = character.encode_utf8(&mut buffer);
                        let words = self.with_reading(&[syllable]);
                        let Some((_, share, ..)) =
                            words.iter().find(|(.., text)| *text == character)
                        else {
                            continue;
                        };
                        let cost = cost + edge.cost + share;
                        let known = ways[edge.end].get(&(count + 1));
                        if known.is_none_or(|known| known.0 > cost) {
                            let mut way = way.clone();
                            way.push(syllable);
                            ways[edge.end].insert(count + 1, (cost, way));
                        }
                    }
                }
            }
        }
        let (_, way) = ways.last()?.get(&characters.len())?;
        let names: Vec<&str> = way
            .iter()
            .map(|&syllable| self.syllables[usize::from(syllable)].as_str())
            .collect();
        Some(names.join(" "))
    }
}

/// Finds the words that begin at a place.
struct Search<'a> {
    chinese: &'a Chinese,
    keys: Keys<'a>,
    typed: &'a Typed,
    start: usize,
    /// How many words of each reading
    most: usize,
    steps: usize,
    tones: Vec<u8>,
    ends: Vec<usize>,
    found: Vec<Node>,
    /// Those that go on after all that was typed
    longer: Vec<Node>,
}

impl<'a> Search<'a> {
    fn new(chinese: &'a Chinese, typed: &'a Typed, start: usize, most: usize) -> Self {
        Search {
            chinese,
            keys: chinese.keys(),
            typed,
            start,
            most,
            steps: MOST_STEPS,
            tones: Vec::new(),
            ends: Vec::new(),
            found: Vec::new(),
            longer: Vec::new(),
        }
    }

    fn run(&mut self) {
        self.go(self.start, 0..self.keys.len(), 0);
    }

    fn go(&mut self, at: usize, range: Range<usize>, cost: i32) {
        let depth = self.ends.len();
        if depth == LONGEST_WORD {
            return;
        }
        for edge in self.typed.edges.get(at).into_iter().flatten() {
            if edge.inner && depth == 0 {
                continue;
            }
            let (low, high) = (edge.syllables.start() + 1, edge.syllables.end() + 1);
            let mut rest = self.keys.narrow(range.clone(), depth, low, high);
            while !rest.is_empty() && self.steps > 0 {
                self.steps -= 1;
                let symbol = self.keys.symbol(rest.start, depth);
                let same = self.keys.narrow(rest.clone(), depth, symbol, symbol);
                rest.start = same.end.max(rest.start + 1);
                self.tones.push(edge.tone);
                self.ends.push(edge.end);
                self.add(&same, cost + edge.cost);
                self.go(edge.end, same, cost + edge.cost);
                self.tones.pop();
                self.ends.pop();
            }
        }
    }

    /// Adds the words that end here.
    fn add(&mut self, range: &Range<usize>, cost: i32) {
        let depth = self.ends.len();
        let end = self.ends[depth - 1];
        let mut next = range.start;
        if self.keys.length(range.start) == depth {
            next += 1;
            let words = self.chinese.words_of(range.start);
            let ends: Rc<[usize]> = self.ends.as_slice().into();
            for word in words.take(self.most) {
                let node = self.node(word, cost, end, ends.clone());
                self.found.push(node);
            }
        }
        // Long words are offered before they are typed as a whole.
        if self.most == usize::MAX && end == self.typed.chars.len() && depth >= 2 {
            const MOST: usize = 2;
            let ends: Rc<[usize]> = self.ends.as_slice().into();
            let mut longer: Vec<Node> = (next..range.end.min(next + 200))
                .filter_map(|key| self.chinese.words_of(key).next())
                .map(|word| self.node(word, cost + LONGER, end, ends.clone()))
                .collect();
            longer.sort_by_key(|node| node.cost + node.extra);
            longer.truncate(MOST);
            self.longer.append(&mut longer);
        }
    }

    fn node(&self, word: usize, extra: i32, end: usize, ends: Rc<[usize]>) -> Node {
        let (cost, share, text, number) = self.chinese.word(word);
        Node {
            start: self.start,
            end,
            cost,
            extra: extra + share + self.chinese.tones_cost(text, &self.tones),
            number,
            text: Text::Pool(text),
            ends,
            total: i32::MAX,
            before: None,
        }
    }
}

/// What it costs to read what was typed as these syllables, and where they end.
fn follow(typed: &Typed, at: usize, syllables: &[u16], ends: &mut Vec<usize>) -> Option<i32> {
    let Some((first, rest)) = syllables.split_first() else {
        return Some(0);
    };
    let mut edges: Vec<&Edge> = typed
        .edges
        .get(at)?
        .iter()
        .filter(|edge| edge.syllables.contains(first))
        .collect();
    edges.sort_by_key(|edge| edge.cost);
    for edge in edges {
        ends.push(edge.end);
        if let Some(cost) = follow(typed, edge.end, rest, ends) {
            return Some(cost + edge.cost);
        }
        ends.pop();
    }
    None
}

fn nine(key: char) -> Option<&'static str> {
    let index = u32::from(key).checked_sub(u32::from('②'))?;
    NINE.get(index as usize).copied()
}

fn after_apostrophes(chars: &[char], at: usize) -> usize {
    at + chars[at..].iter().take_while(|&&char| char == '\'').count()
}

/// Names that sound like one, some of which may not exist.
fn similar(syllable: &str, fuzzy: Fuzzy) -> Vec<String> {
    let mut all = vec![syllable.to_owned()];
    let mut starts: Vec<(&str, &str)> = Vec::new();
    if fuzzy.retroflex {
        starts.extend([("zh", "z"), ("ch", "c"), ("sh", "s")]);
    }
    if fuzzy.n_l {
        starts.push(("n", "l"));
    }
    if fuzzy.f_h {
        starts.push(("f", "h"));
    }
    for (long, short) in starts {
        // zh begins with z, so it has to be tried first.
        if let Some(rest) = syllable.strip_prefix(long) {
            all.push(format!("{short}{rest}"));
        } else if let Some(rest) = syllable.strip_prefix(short) {
            all.push(format!("{long}{rest}"));
        }
    }
    if fuzzy.nasal {
        for name in all.clone() {
            if let Some(rest) = name.strip_suffix("ng") {
                all.push(format!("{rest}n"));
            } else if name.ends_with('n') {
                all.push(format!("{name}g"));
            }
        }
    }
    all.remove(0);
    all
}

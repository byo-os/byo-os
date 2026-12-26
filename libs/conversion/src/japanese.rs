//! Kana to kanji. All words that a reading can consist of make a lattice, and the best way through it is the one with the
//! lowest sum of costs: those of the words, and those of what kinds of words follow each other. Costs are about
//! -500 × ln(probability). Which words belong to the same segment (a noun and its particles) also depends on their kinds.

use crate::history::{Entries, Entry, History};
use crate::keys::Keys;
use crate::table::{Table, text_at, u16_at, u32_at};
use crate::{Candidate, Segment, kana};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::io::Result;
use std::ops::Range;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

/// How `japanese.dict` is laid out, for what writes it.
#[doc(hidden)]
pub mod layout {
    pub const FILE: &str = "japanese.dict";
    pub const KIND: &[u8; 4] = b"jpn1";

    // The sections
    pub const KEY_OFFSETS: usize = 0;
    pub const KEY_SYMBOLS: usize = 1;
    /// The first word of each reading, a u32, and how many words there are at the end
    pub const FIRST: usize = 2;
    /// Left kind, right kind and cost as u16, and the text as u32. Those of a reading are sorted by cost.
    pub const WORDS: usize = 3;
    pub const TEXTS: usize = 4;
    /// A u16 for each right kind of a word, and left kind of the next
    pub const CONNECTIONS: usize = 5;
    /// A bit for the same, whether a segment ends between them
    pub const BOUNDARIES: usize = 6;
    /// Costs at the beginning and at the end, and flags, as u16 for each kind
    pub const KINDS: usize = 7;
    /// How many kinds there are, and those of unknown words and numbers, as u16
    pub const META: usize = 8;
    /// Kanji and signs that are only offered, but not used in sentences: readings as above, and texts with notes
    pub const MORE_OFFSETS: usize = 9;
    pub const MORE_SYMBOLS: usize = 10;
    pub const MORE_FIRST: usize = 11;
    pub const MORE_TEXTS: usize = 12;

    pub const WORD: usize = 10;
    /// Texts that are the reading, or the reading in katakana
    pub const SAME: u32 = u32::MAX;
    pub const KATAKANA: u32 = u32::MAX - 1;

    /// Particles, endings and so on, which follow a word with a meaning
    pub const FUNCTION: u16 = 1;

    /// The symbol of a character of a reading. 0 if there can't be a word with it.
    pub fn symbol(char: char) -> u16 {
        match crate::kana::hiragana(char) {
            char @ '!'..='~' => char as u16,
            char @ 'ぁ'..='ゖ' => char as u16 - 'ぁ' as u16 + 128,
            'ゝ' => 214,
            'ゞ' => 215,
            'ー' => 216,
            '・' => 217,
            '〜' => 218,
            '。' => 219,
            '、' => 220,
            '「' => 221,
            '」' => 222,
            _ => 0,
        }
    }
}
use layout::*;

/// The end of the sentence, and its beginning
const END: u16 = 0;
/// No word of the dictionary costs more, so something unknown is only used if there is nothing else.
const UNKNOWN: i32 = 20_000;
const LETTERS: i32 = 6_000;
const NUMBER: i32 = 3_000;
/// How much better something is than the best alternative because it was chosen before, and if it was the last one chosen
const LEARNED: i32 = 700;
const LEARNED_LAST: i32 = 1_000;
/// Longer sentences are converted in parts of this length.
const LONGEST: usize = 200;
/// Longer words don't exist.
const LONGEST_WORD: usize = 40;

#[derive(Clone, Copy)]
struct Kind {
    left: u16,
    right: u16,
    cost: i32,
}

#[derive(Clone)]
enum Text {
    /// A word of the dictionary
    Word(u32),
    /// The reading as it is
    Same,
    Other(String),
}

struct Node {
    start: usize,
    end: usize,
    kind: Kind,
    text: Text,
    /// Of the best way from the beginning to its end
    total: i32,
    before: Option<usize>,
}

struct Lattice<'a> {
    chars: &'a [char],
    nodes: Vec<Node>,
    /// Those that end at each place
    ending: Vec<Vec<usize>>,
    /// The kind before the beginning, and after the end
    before: Option<u16>,
    after: Option<u16>,
}

pub struct Japanese {
    table: Table,
    kinds: usize,
    unknown: u16,
    number: u16,
    history: History,
    /// The kinds of what was learned. They have to be worked out only once.
    learned: Mutex<HashMap<(String, String), Kind>>,
}

impl Japanese {
    /// Opens `japanese.dict` of a folder.
    pub fn open(folder: &Path) -> Result<Japanese> {
        Ok(Self::new(Table::open(&folder.join(FILE), KIND)?))
    }

    #[doc(hidden)]
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Japanese> {
        Ok(Self::new(Table::from_bytes(bytes, KIND)?))
    }

    fn new(table: Table) -> Japanese {
        let meta = |index: usize| u16_at(table.section(META), index * 2);
        Japanese {
            kinds: meta(0).into(),
            unknown: meta(1),
            number: meta(2),
            table,
            history: History::default(),
            learned: Mutex::default(),
        }
    }

    /// Remembers what is chosen in `japanese.txt` of a folder, which is made if there is none.
    pub fn with_history(mut self, folder: &Path) -> Japanese {
        self.history = History::open(folder.join("japanese.txt"));
        self
    }

    /// The best sentence for a reading in hiragana, in segments. Together, their readings are what was given.
    pub fn convert(&self, reading: &str) -> Vec<Segment> {
        self.convert_with(reading, &[])
    }

    /// The same, but the first segments have the lengths that are given, in characters. What is after them is divided as
    /// it seems right.
    pub fn convert_with(&self, reading: &str, boundaries: &[usize]) -> Vec<Segment> {
        let chars: Vec<char> = reading.chars().collect();
        let mut cuts = Vec::new();
        let mut at = 0;
        for &length in boundaries.iter().filter(|&&length| length > 0) {
            at += length;
            if at >= chars.len() {
                break;
            }
            cuts.push(at);
        }
        let mut set = cuts.len();
        if at >= chars.len() {
            set += 1;
        }
        // Whatever is too long is cut, so that it doesn't take more time than somebody waits.
        let mut out = Vec::new();
        let mut start = 0;
        while start < chars.len() {
            let mut end = (start + LONGEST).min(chars.len());
            if end < chars.len() {
                end = cuts
                    .iter()
                    .rfind(|&&cut| cut > start && cut <= end)
                    .copied()
                    .unwrap_or(end);
            }
            let inner: Vec<usize> = cuts
                .iter()
                .filter(|&&cut| cut > start && cut < end)
                .map(|cut| cut - start)
                .collect();
            let fixed = set.saturating_sub(out.len());
            out.extend(self.convert_part(&chars[start..end], &inner, fixed));
            start = end;
        }
        out
    }

    /// `cuts` are where words can't go across, and the first `fixed` parts between them are segments.
    fn convert_part(&self, chars: &[char], cuts: &[usize], fixed: usize) -> Vec<Segment> {
        let entries = self.history.entries();
        let mut lattice = self.lattice(chars, cuts, false, Some(&entries), (Some(END), Some(END)));
        drop(entries);
        self.solve(&mut lattice);
        let fixed_end = match fixed {
            0 => 0,
            _ => cuts.get(fixed - 1).copied().unwrap_or(chars.len()),
        };
        let mut out: Vec<Segment> = Vec::new();
        let mut last: Option<u16> = None;
        for node in self.best(&lattice) {
            let node = &lattice.nodes[node];
            let new = match last {
                None => true,
                Some(_) if cuts.contains(&node.start) => true,
                Some(_) if node.start < fixed_end => false,
                Some(right) => self.is_boundary(right, node.kind.left),
            };
            if new {
                out.push(Segment {
                    reading: String::new(),
                    text: String::new(),
                });
            }
            if let Some(segment) = out.last_mut() {
                segment.reading.extend(&chars[node.start..node.end]);
                segment.text += &self.text(chars, node);
            }
            last = Some(node.kind.right);
        }
        out
    }

    /// What else one of the segments could be, best first, with its kana forms, single kanji and signs.
    pub fn candidates(&self, segments: &[Segment], index: usize) -> Vec<Candidate> {
        let Some(segment) = segments.get(index) else {
            return Vec::new();
        };
        let chars: Vec<char> = segment.reading.chars().take(LONGEST).collect();
        if chars.is_empty() {
            return Vec::new();
        }
        // What is next to it changes what fits.
        let left = match index.checked_sub(1).map(|index| &segments[index]) {
            Some(before) => self.trace(before).last().map(|kind| kind.right),
            None => Some(END),
        };
        let right = match segments.get(index + 1) {
            Some(after) => self.trace(after).first().map(|kind| kind.left),
            None => Some(END),
        };
        let entries = self.history.entries();
        let mut lattice = self.lattice(&chars, &[], true, Some(&entries), (left, right));
        drop(entries);
        self.solve(&mut lattice);
        let mut list = List::new(chars.len());
        let ways = self.ways(&lattice, 60);
        let limit = ways.first().map_or(0, |(cost, _)| cost + 9_000);
        let mut later = Vec::new();
        for (cost, text) in ways {
            if list.list.is_empty() {
                list.add(text.clone(), None);
                for number in numbers(&text) {
                    list.add(number, Some("数字"));
                }
            } else if list.list.len() < 8 {
                list.add(text, None);
            } else if cost < limit {
                later.push(text);
            }
        }
        let reading = kana::to_hiragana(&segment.reading);
        let is_kana = reading.contains(|char: char| matches!(char, 'ぁ'..='ゖ'));
        if is_kana {
            list.add(reading.clone(), Some("ひらがな"));
            list.add(kana::to_katakana(&reading), Some("カタカナ"));
        }
        for text in later {
            list.add(text, None);
        }
        // Words that aren't likely in this place
        if let Some(key) = self.key(&chars) {
            for word in self.words(key) {
                list.add(self.word_text(&chars, self.word(word).1), None);
            }
        }
        self.add_more(&chars, &mut list);
        if is_kana {
            list.add(kana::to_half_width(&reading), Some("半角カタカナ"));
        } else {
            list.add(segment.reading.clone(), None);
            list.add(kana::to_wide_latin(&reading), Some("全角"));
            list.add(reading, Some("半角"));
        }
        list.finish()
    }

    /// Words that begin with a reading and go on, first those that were chosen before.
    pub fn predict(&self, reading: &str, limit: usize) -> Vec<Candidate> {
        let chars: Vec<char> = reading.chars().map(kana::hiragana).collect();
        if chars.is_empty() || limit == 0 {
            return Vec::new();
        }
        let mut list = List::new(chars.len());
        {
            let entries = self.history.entries();
            let mut known: Vec<&Entry> = entries
                .starting_with(reading)
                .filter(|(whole, _)| whole.chars().count() > 1)
                .map(|(_, entry)| entry)
                .collect();
            known.sort_by_key(|entry| Reverse(entry.used));
            for entry in known.into_iter().take(limit.div_ceil(2)) {
                list.add(entry.text.clone(), None);
            }
        }
        // The best so far, the worst of them on top
        let mut best: BinaryHeap<(i32, usize, usize)> = BinaryHeap::new();
        for key in self.range(&chars) {
            let extra = self.keys().length(key).saturating_sub(chars.len());
            if extra == 0 {
                continue;
            }
            for word in self.words(key).take(2) {
                let (kind, _) = self.word(word);
                if self.flags(kind.left) & FUNCTION != 0 {
                    continue;
                }
                let cost = kind.cost + 200 * extra as i32;
                if best.len() == limit * 2 {
                    if best.peek().is_some_and(|worst| worst.0 <= cost) {
                        continue;
                    }
                    best.pop();
                }
                best.push((cost, key, word));
            }
        }
        for (_, key, word) in best.into_sorted_vec() {
            let whole: Vec<char> = self.reading_of(key);
            list.add(self.word_text(&whole, self.word(word).1), None);
        }
        let mut out = list.finish();
        out.truncate(limit);
        out
    }

    /// Remembers what was chosen, so that it comes first the next time. This is for what somebody has finished.
    pub fn learn(&self, segments: &[Segment]) {
        for segment in segments {
            let reading = kana::to_hiragana(&segment.reading);
            if !reading.contains(|char: char| matches!(char, 'ぁ'..='ゖ')) {
                continue;
            }
            // Also the word without its particles, as the next time it has others
            let path = self.trace_nodes(&reading, &segment.text);
            let content = path
                .iter()
                .position(|node| self.flags(node.kind.left) & FUNCTION != 0)
                .unwrap_or(path.len());
            if content > 0 && content < path.len() {
                let chars: Vec<char> = reading.chars().collect();
                let word: String = chars[..path[content - 1].end].iter().collect();
                let text: String = path[..content]
                    .iter()
                    .map(|node| self.text(&chars, node))
                    .collect();
                self.history.learn(&word, &text);
            }
            self.history.learn(&reading, &segment.text);
        }
    }

    /// Forgets what was learned about a segment.
    pub fn forget(&self, segment: &Segment) {
        self.history
            .forget(&kana::to_hiragana(&segment.reading), &segment.text);
    }

    // The dictionary

    fn keys(&self) -> Keys<'_> {
        Keys::new(
            self.table.section(KEY_OFFSETS),
            self.table.section(KEY_SYMBOLS),
            1,
        )
    }

    /// All readings that begin with these characters.
    fn range(&self, chars: &[char]) -> Range<usize> {
        let keys = self.keys();
        let mut range = 0..keys.len();
        for (depth, &char) in chars.iter().enumerate() {
            let symbol = symbol(char);
            if symbol == 0 {
                return 0..0;
            }
            range = keys.narrow(range, depth, symbol, symbol);
        }
        range
    }

    fn key(&self, chars: &[char]) -> Option<usize> {
        let range = self.range(chars);
        (!range.is_empty() && self.keys().length(range.start) == chars.len()).then_some(range.start)
    }

    fn reading_of(&self, key: usize) -> Vec<char> {
        let keys = self.keys();
        (0..keys.length(key))
            .map(|at| match keys.symbol(key, at) {
                symbol @ 128..=213 => {
                    char::from_u32(u32::from(symbol) - 128 + 'ぁ' as u32).unwrap_or(' ')
                }
                symbol @ 214..=222 => "ゝゞー・〜。、「」"
                    .chars()
                    .nth(usize::from(symbol) - 214)
                    .unwrap_or(' '),
                symbol => char::from_u32(symbol.into()).unwrap_or(' '),
            })
            .collect()
    }

    fn words(&self, key: usize) -> Range<usize> {
        let first = self.table.section(FIRST);
        let count = self.table.section(WORDS).len() / WORD;
        let start = u32_at(first, key * 4) as usize;
        start..(u32_at(first, key * 4 + 4) as usize).min(count)
    }

    fn word(&self, word: usize) -> (Kind, u32) {
        let words = self.table.section(WORDS);
        let at = word * WORD;
        let kind = Kind {
            left: u16_at(words, at),
            right: u16_at(words, at + 2),
            cost: u16_at(words, at + 4).into(),
        };
        (kind, u32_at(words, at + 6))
    }

    fn word_text(&self, reading: &[char], text: u32) -> String {
        match text {
            SAME => reading.iter().copied().map(as_typed).collect(),
            KATAKANA => kana::to_katakana(&reading.iter().collect::<String>()),
            _ => text_at(self.table.section(TEXTS), text as usize).0.into(),
        }
    }

    fn text(&self, chars: &[char], node: &Node) -> String {
        match &node.text {
            Text::Word(text) => self.word_text(&chars[node.start..node.end], *text),
            Text::Same => chars[node.start..node.end].iter().collect(),
            Text::Other(text) => text.clone(),
        }
    }

    fn connection(&self, right: u16, left: u16) -> i32 {
        let at = usize::from(right) * self.kinds + usize::from(left);
        u16_at(self.table.section(CONNECTIONS), at * 2).into()
    }

    fn is_boundary(&self, right: u16, left: u16) -> bool {
        let at = usize::from(right) * self.kinds + usize::from(left);
        self.table
            .section(BOUNDARIES)
            .get(at / 8)
            .is_some_and(|byte| byte >> (at % 8) & 1 == 1)
    }

    fn of_kind(&self, kind: u16, which: usize) -> u16 {
        u16_at(
            self.table.section(KINDS),
            (usize::from(kind) * 3 + which) * 2,
        )
    }

    fn flags(&self, kind: u16) -> u16 {
        self.of_kind(kind, 2)
    }

    /// Adds the kanji and signs that only have this reading as something to look them up with.
    fn add_more(&self, chars: &[char], list: &mut List) {
        let keys = Keys::new(
            self.table.section(MORE_OFFSETS),
            self.table.section(MORE_SYMBOLS),
            1,
        );
        let mut range = 0..keys.len();
        for (depth, &char) in chars.iter().enumerate() {
            let symbol = symbol(char);
            if symbol == 0 {
                return;
            }
            range = keys.narrow(range, depth, symbol, symbol);
        }
        if range.is_empty() || keys.length(range.start) != chars.len() {
            return;
        }
        let first = self.table.section(MORE_FIRST);
        let texts = self.table.section(MORE_TEXTS);
        let mut at = u32_at(first, range.start * 4) as usize;
        let end = (u32_at(first, range.start * 4 + 4) as usize).min(texts.len());
        while at < end {
            let (text, next) = text_at(texts, at);
            let (note, next) = text_at(texts, next);
            list.add(text.to_owned(), (!note.is_empty()).then_some(note));
            at = next;
        }
    }

    // The lattice

    /// With `all`, it has every word. Otherwise only those that can be the best, as of words of the same kinds and reading,
    /// it is always the cheapest.
    fn lattice<'a>(
        &self,
        chars: &'a [char],
        cuts: &[usize],
        all: bool,
        learned: Option<&Entries>,
        (before, after): (Option<u16>, Option<u16>),
    ) -> Lattice<'a> {
        let mut nodes = Vec::new();
        let symbols: Vec<u16> = chars.iter().map(|&char| symbol(char)).collect();
        let keys = self.keys();
        let mut seen: Vec<(u16, u16)> = Vec::new();
        for start in 0..chars.len() {
            let limit = cuts
                .iter()
                .copied()
                .find(|&cut| cut > start)
                .unwrap_or(chars.len())
                .min(start + LONGEST_WORD);
            let mut range = 0..keys.len();
            for end in start + 1..=limit {
                let symbol = symbols[end - 1];
                if symbol == 0 {
                    break;
                }
                range = keys.narrow(range, end - start - 1, symbol, symbol);
                if range.is_empty() {
                    break;
                }
                if keys.length(range.start) != end - start {
                    continue;
                }
                seen.clear();
                for word in self.words(range.start) {
                    let (kind, text) = self.word(word);
                    if !all {
                        if seen.contains(&(kind.left, kind.right)) {
                            continue;
                        }
                        seen.push((kind.left, kind.right));
                    }
                    nodes.push(Node::new(start, end, kind, Text::Word(text)));
                }
            }
            self.add_others(chars, start, limit, &mut nodes);
            if let Some(entries) = learned.filter(|entries| !entries.is_empty()) {
                let mut reading = String::new();
                for end in start + 1..=limit {
                    reading.push(kana::hiragana(chars[end - 1]));
                    // Single kana are too often a part of something else.
                    if end == start + 1 && chars.len() > 1 {
                        continue;
                    }
                    let list = entries.get(&reading);
                    let last = list.iter().map(|entry| entry.used).max();
                    for entry in list {
                        let mut kind = self.learned_kind(&reading, &entry.text);
                        kind.cost -= if Some(entry.used) == last {
                            LEARNED_LAST
                        } else {
                            LEARNED
                        };
                        nodes.push(Node::new(start, end, kind, Text::Other(entry.text.clone())));
                    }
                }
            }
        }
        let mut ending = vec![Vec::new(); chars.len() + 1];
        for (index, node) in nodes.iter().enumerate() {
            ending[node.end].push(index);
        }
        Lattice {
            chars,
            nodes,
            ending,
            before,
            after,
        }
    }

    /// What isn't in the dictionary: numbers, latin letters, and whatever is unknown, one character after the other.
    fn add_others(&self, chars: &[char], start: usize, limit: usize, nodes: &mut Vec<Node>) {
        let group: fn(&char) -> bool = match kana::hiragana(chars[start]) {
            '0'..='9' => |char| kana::hiragana(*char).is_ascii_digit(),
            'a'..='z' | 'A'..='Z' => |char| kana::hiragana(*char).is_ascii_alphabetic(),
            _ => |_| false,
        };
        // Not only a part of a number, but its first digits can belong to something else
        let length = chars[start..limit]
            .iter()
            .take_while(|char| group(char))
            .count();
        let is_number = kana::hiragana(chars[start]).is_ascii_digit();
        let begins = start == 0 || !group(&chars[start - 1]);
        if length > 0 && begins {
            let kind = match is_number {
                true => (self.number, NUMBER),
                false => (self.unknown, LETTERS),
            };
            nodes.push(Node::new(
                start,
                start + length,
                Kind::new(kind),
                Text::Same,
            ));
        }
        nodes.push(Node::new(
            start,
            start + 1,
            Kind::new((self.unknown, UNKNOWN)),
            Text::Same,
        ));
    }

    /// Finds the best way to each node.
    fn solve(&self, lattice: &mut Lattice) {
        let last = lattice.chars.len();
        // Nodes are sorted by where they start, so all that end there are done.
        for index in 0..lattice.nodes.len() {
            let node = &lattice.nodes[index];
            let left = node.kind.left;
            let (mut total, mut before) = (i32::MAX, None);
            if node.start == 0 {
                total = lattice.before.map_or(0, |right| {
                    self.connection(right, left) + i32::from(self.of_kind(left, 0))
                });
            } else {
                for &other in &lattice.ending[node.start] {
                    let other_node = &lattice.nodes[other];
                    if other_node.total == i32::MAX {
                        continue;
                    }
                    let cost = other_node.total + self.connection(other_node.kind.right, left);
                    if cost < total {
                        (total, before) = (cost, Some(other));
                    }
                }
            }
            let node = &mut lattice.nodes[index];
            if total != i32::MAX {
                total += node.kind.cost;
                if node.end == last {
                    total += self.after(lattice.after, node.kind.right);
                }
            }
            node.total = total;
            node.before = before;
        }
    }

    fn after(&self, after: Option<u16>, right: u16) -> i32 {
        after.map_or(0, |left| {
            self.connection(right, left) + i32::from(self.of_kind(right, 1))
        })
    }

    /// The nodes of the best way.
    fn best(&self, lattice: &Lattice) -> Vec<usize> {
        let mut at = lattice.ending[lattice.chars.len()]
            .iter()
            .copied()
            .min_by_key(|&node| lattice.nodes[node].total);
        let mut path = Vec::new();
        while let Some(node) = at {
            path.push(node);
            at = lattice.nodes[node].before;
        }
        path.reverse();
        path
    }

    /// Different texts for all of it, best first. This goes back from the end, and as the best way from the beginning to
    /// each node is known, it never has to look at those that are worse than what is found.
    fn ways(&self, lattice: &Lattice, limit: usize) -> Vec<(i32, String)> {
        struct Way {
            node: usize,
            /// From this node to the end, without it
            cost: i32,
            next: Option<usize>,
        }
        const MOST: usize = 20_000;
        /// So that a segment is rather one word than several
        const SPLIT: i32 = 1_500;
        let mut ways: Vec<Way> = Vec::new();
        let mut queue = BinaryHeap::new();
        for &node in &lattice.ending[lattice.chars.len()] {
            queue.push(Reverse((lattice.nodes[node].total, ways.len())));
            ways.push(Way {
                node,
                cost: 0,
                next: None,
            });
        }
        let mut found: Vec<(i32, String)> = Vec::new();
        let mut texts = HashSet::new();
        while let Some(Reverse((total, index))) = queue.pop() {
            let (node, cost) = (ways[index].node, ways[index].cost);
            let start = lattice.nodes[node].start;
            if start == 0 {
                let mut text = String::new();
                let mut at = Some(index);
                while let Some(way) = at {
                    text += &self.text(lattice.chars, &lattice.nodes[ways[way].node]);
                    at = ways[way].next;
                }
                if texts.insert(text.clone()) {
                    found.push((total, text));
                    if found.len() == limit {
                        break;
                    }
                }
                continue;
            }
            if ways.len() > MOST {
                continue;
            }
            let this = &lattice.nodes[node].kind;
            for &other in &lattice.ending[start] {
                let before = &lattice.nodes[other];
                if before.total == i32::MAX {
                    continue;
                }
                let mut cost = cost + this.cost + self.connection(before.kind.right, this.left);
                if self.is_boundary(before.kind.right, this.left) {
                    cost += SPLIT;
                }
                if lattice.nodes[node].end == lattice.chars.len() {
                    cost += self.after(lattice.after, this.right);
                }
                queue.push(Reverse((before.total + cost, ways.len())));
                ways.push(Way {
                    node: other,
                    cost,
                    next: Some(index),
                });
            }
        }
        found
    }

    // What is known about texts that somebody chose

    /// The words that a segment most likely consists of. Empty if they aren't in the dictionary.
    fn trace_nodes(&self, reading: &str, text: &str) -> Vec<Node> {
        let chars: Vec<char> = reading.chars().collect();
        if chars.len() > LONGEST {
            return Vec::new();
        }
        let mut lattice = self.lattice(&chars, &[], true, None, (None, None));
        // Only those that fit to the text, at places where others that fit end
        let mut ends: Vec<Vec<usize>> = vec![Vec::new(); chars.len() + 1];
        ends[0].push(0);
        let mut nodes = Vec::new();
        for node in std::mem::take(&mut lattice.nodes) {
            let part = self.text(&chars, &node);
            let places: Vec<usize> = ends[node.start]
                .iter()
                .filter(|&&at| text[at..].starts_with(&part))
                .map(|at| at + part.len())
                .collect();
            for place in places {
                if !ends[node.end].contains(&place) {
                    ends[node.end].push(place);
                }
                nodes.push((
                    place,
                    Node::new(node.start, node.end, node.kind, node.text.clone()),
                ));
            }
        }
        // The same as `solve`, but words also have to follow each other in the text
        let mut best: Option<(i32, usize)> = None;
        for index in 0..nodes.len() {
            let (place, node) = &nodes[index];
            let from = place - self.text(&chars, node).len();
            let (mut total, mut before) = (i32::MAX, None);
            if node.start == 0 {
                // As if it was a sentence, or else kinds that never begin one could be cheaper
                total = self.connection(END, node.kind.left)
                    + i32::from(self.of_kind(node.kind.left, 0));
            } else {
                for (other, (end, other_node)) in nodes[..index].iter().enumerate() {
                    if other_node.end == node.start && *end == from && other_node.total != i32::MAX
                    {
                        let cost = other_node.total
                            + self.connection(other_node.kind.right, node.kind.left);
                        if cost < total {
                            (total, before) = (cost, Some(other));
                        }
                    }
                }
            }
            let is_last = node.end == chars.len() && *place == text.len();
            let node = &mut nodes[index].1;
            node.total = total.saturating_add(node.kind.cost);
            node.before = before;
            let total = node
                .total
                .saturating_add(self.after(Some(END), node.kind.right));
            if is_last && best.is_none_or(|(least, _)| total < least) {
                best = Some((total, index));
            }
        }
        let mut path = Vec::new();
        let mut at = best.map(|(_, index)| index);
        while let Some(index) = at {
            at = nodes[index].1.before;
            path.push(index);
        }
        let mut nodes: Vec<Option<Node>> = nodes.into_iter().map(|(_, node)| Some(node)).collect();
        path.into_iter()
            .rev()
            .filter_map(|index| nodes[index].take())
            .collect()
    }

    fn trace(&self, segment: &Segment) -> Vec<Kind> {
        self.trace_nodes(&kana::to_hiragana(&segment.reading), &segment.text)
            .iter()
            .map(|node| node.kind)
            .collect()
    }

    /// The kinds of something that was learned, and a cost like that of the best there is for its reading.
    fn learned_kind(&self, reading: &str, text: &str) -> Kind {
        let key = (reading.to_owned(), text.to_owned());
        let mut learned = self.learned.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(kind) = learned.get(&key) {
            return *kind;
        }
        let path = self.without_history(reading, text);
        learned.insert(key, path);
        path
    }

    fn without_history(&self, reading: &str, text: &str) -> Kind {
        let chars: Vec<char> = reading.chars().collect();
        let mut lattice = self.lattice(&chars, &[], false, None, (Some(END), Some(END)));
        self.solve(&mut lattice);
        let best = lattice.ending[chars.len()]
            .iter()
            .map(|&node| lattice.nodes[node].total)
            .min()
            .unwrap_or(UNKNOWN);
        let path = self.trace_nodes(reading, text);
        let mut kind = Kind::new((self.unknown, 0));
        if let (Some(first), Some(last)) = (path.first(), path.last()) {
            kind.left = first.kind.left;
            kind.right = last.kind.right;
        }
        // As a whole sentence, it costs as much as the best one.
        kind.cost = best
            - self.connection(END, kind.left)
            - i32::from(self.of_kind(kind.left, 0))
            - self.after(Some(END), kind.right);
        kind.cost = kind.cost.max(0);
        kind
    }
}

impl Kind {
    fn new((kind, cost): (u16, i32)) -> Kind {
        Kind {
            left: kind,
            right: kind,
            cost,
        }
    }
}

impl Node {
    fn new(start: usize, end: usize, kind: Kind, text: Text) -> Node {
        Node {
            start,
            end,
            kind,
            text,
            total: i32::MAX,
            before: None,
        }
    }
}

/// Hiragana for katakana, but wide signs stay wide.
fn as_typed(char: char) -> char {
    match kana::hiragana(char) {
        narrow if narrow.is_ascii() => char,
        kana => kana,
    }
}

/// Candidates without those that are there already.
struct List {
    length: usize,
    list: Vec<Candidate>,
    texts: HashSet<String>,
}

impl List {
    fn new(length: usize) -> List {
        List {
            length,
            list: Vec::new(),
            texts: HashSet::new(),
        }
    }

    fn add(&mut self, text: String, note: Option<&str>) {
        if text.is_empty() {
            return;
        }
        if self.texts.insert(text.clone()) {
            self.list.push(Candidate {
                text,
                length: self.length,
                note: note.map(str::to_owned),
            });
        } else if note.is_some()
            && let Some(known) = self.list.iter_mut().find(|known| known.text == text)
        {
            known.note = known.note.take().or(note.map(str::to_owned));
        }
    }

    fn finish(self) -> Vec<Candidate> {
        self.list
    }
}

const DIGITS: &str = "〇一二三四五六七八九";
const UNITS: [(char, u64); 3] = [('十', 10), ('百', 100), ('千', 1000)];
const GROUPS: [(char, u64); 3] = [
    ('万', 10_000),
    ('億', 100_000_000),
    ('兆', 1_000_000_000_000),
];

/// Other ways to write the number at the beginning of a text: 十二月 is also 12月 and １２月, and the other way around.
fn numbers(text: &str) -> Vec<String> {
    let digits: String = text
        .chars()
        .map_while(|char| Some(kana::hiragana(char)).filter(char::is_ascii_digit))
        .collect();
    if !digits.is_empty() {
        let rest: String = text.chars().skip(digits.len()).collect();
        let single: String = digits
            .bytes()
            .filter_map(|digit| DIGITS.chars().nth((digit - b'0').into()))
            .collect();
        let mut out = vec![
            format!("{digits}{rest}"),
            format!("{}{rest}", kana::to_wide_latin(&digits)),
        ];
        out.extend(kanji_number(&digits).map(|number| format!("{number}{rest}")));
        out.push(format!("{single}{rest}"));
        return out;
    }
    let is_number = |char: &char| {
        DIGITS.contains(*char) || UNITS.iter().chain(&GROUPS).any(|(unit, _)| unit == char)
    };
    let number: String = text.chars().take_while(is_number).collect();
    let rest = &text[number.len()..];
    // 一 is in many words that aren't about numbers.
    match read_number(&number) {
        Some(value) if !rest.is_empty() || number.chars().count() > 1 => vec![
            format!("{value}{rest}"),
            format!("{}{rest}", kana::to_wide_latin(&value.to_string())),
        ],
        _ => Vec::new(),
    }
}

fn read_number(kanji: &str) -> Option<u64> {
    if kanji.is_empty() || kanji.chars().count() > 20 {
        return None;
    }
    let (mut sum, mut group, mut digit) = (0u64, 0u64, None::<u64>);
    for char in kanji.chars() {
        if let Some(value) = DIGITS.chars().position(|digit| digit == char) {
            digit = Some(
                digit
                    .unwrap_or(0)
                    .checked_mul(10)?
                    .checked_add(value as u64)?,
            );
        } else if let Some((_, unit)) = UNITS.iter().find(|(unit, _)| *unit == char) {
            group = group.checked_add(digit.take().unwrap_or(1).checked_mul(*unit)?)?;
        } else {
            let (_, unit) = GROUPS.iter().find(|(unit, _)| *unit == char)?;
            let value = group.checked_add(digit.take().unwrap_or(0))?;
            sum = sum.checked_add(value.checked_mul(*unit)?)?;
            group = 0;
        }
    }
    sum.checked_add(group)?.checked_add(digit.unwrap_or(0))
}

fn kanji_number(digits: &str) -> Option<String> {
    let mut value: u64 = digits
        .parse()
        .ok()
        .filter(|value| *value < 10_000_000_000_000_000)?;
    if value == 0 {
        return Some("〇".into());
    }
    let mut out = String::new();
    for (name, size) in GROUPS
        .iter()
        .rev()
        .map(|(name, size)| (Some(name), *size))
        .chain([(None, 1)])
    {
        let mut group = value / size;
        value %= size;
        if group == 0 {
            continue;
        }
        for (unit, size) in UNITS.iter().rev() {
            let digit = group / size;
            group %= size;
            if digit > 1 {
                out.extend(DIGITS.chars().nth(digit as usize));
            }
            if digit > 0 {
                out.push(*unit);
            }
        }
        if group > 0 {
            out.extend(DIGITS.chars().nth(group as usize));
        }
        out.extend(name);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_in_other_ways() {
        assert_eq!(numbers("12月"), ["12月", "１２月", "十二月", "一二月"]);
        assert_eq!(numbers("十二月"), ["12月", "１２月"]);
        assert_eq!(numbers("二〇二六年")[0], "2026年");
        assert!(numbers("一").is_empty());
        assert!(numbers("月").is_empty());
        assert_eq!(kanji_number("10203040").unwrap(), "千二十万三千四十");
        assert_eq!(read_number("千二十万三千四十"), Some(10_203_040));
        assert_eq!(kanji_number("99999999999999999999"), None);
        assert_eq!(
            read_number("九九九九九九九九九九九九九九九九九九九九"),
            None
        );
    }

    #[test]
    fn every_symbol_has_its_character() {
        for char in ('!'..='~')
            .chain('ぁ'..='ゖ')
            .chain("ゝゞー・〜。、「」".chars())
        {
            assert_ne!(symbol(char), 0, "{char}");
        }
        assert_eq!(symbol('ア'), symbol('あ'));
        assert_eq!(symbol('漢'), 0);
    }
}

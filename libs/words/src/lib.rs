//! What someone probably wants to type: finishing and correcting words, finding those that fingers draw over the keys, and
//! those of keys with several letters. All of it is the same search in a sorted list of words with how common they are.
//! Nothing here reads files or knows what keys look like. See [`WORDS.md`](../WORDS.md).

mod affixes;
mod emoji;
mod guess;
mod learned;
pub mod packed;
mod swipe;

pub use affixes::expand;
pub use emoji::emoji_for;
pub use guess::{Guess, How, LONGER, Touch};
pub use learned::Learned;

use std::collections::HashMap;
use std::ops::Range;

use unicode_normalization::UnicodeNormalization;

/// So many words are enough for any language, also for those that have endless forms.
const MOST: usize = 400_000;

/// What a word counts that is only in a dictionary for spelling, which doesn't say how common it is
const RARE: f64 = 0.4;
/// One that isn't in there can be a name, but also a mistake.
const DOUBTFUL: f64 = 0.05;

/// The letters of a word as keys have them: small, and without accents where these can be left out
pub fn fold(text: &str) -> Vec<char> {
    let mut all = Vec::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            'ß' => all.extend(['s', 's']),
            'æ' => all.extend(['a', 'e']),
            'œ' => all.extend(['o', 'e']),
            'ĳ' => all.extend(['i', 'j']),
            'ø' => all.push('o'),
            'ł' => all.push('l'),
            'đ' | 'ð' => all.push('d'),
            'ı' => all.push('i'),
            'þ' => all.extend(['t', 'h']),
            'ё' => all.push('е'),
            'ς' => all.push('σ'),
            '\'' | '’' | '-' | '\u{307}' => {}
            c => {
                // й is a letter of its own, but é isn't.
                let first = c.nfd().next().unwrap_or(c);
                let is_close = first.is_ascii_alphabetic() || ('α'..='ω').contains(&first);
                let first = if first == 'ς' { 'σ' } else { first };
                all.push(if is_close { first } else { c });
            }
        }
    }
    all
}

/// A language: sorted words, and how common they are
#[derive(Debug, Default)]
pub struct Words {
    /// One after the other, by their folded letters
    keys: Vec<char>,
    key_starts: Vec<u32>,
    texts: String,
    text_starts: Vec<u32>,
    /// The logarithm of how often one comes among all of them
    weights: Vec<f32>,
    /// The sum of how often all before it come
    sums: Vec<f64>,
    /// All that there are
    letters: Vec<char>,
    /// The most common one of each half, half of a half and so on
    tree: Vec<u32>,
}

impl Words {
    /// `counts` has a word and how often it was seen in each line. `dictionary` are all words that are right, with their capital
    /// letters. Each of them can be empty.
    pub fn new(counts: &str, dictionary: &[String]) -> Self {
        let mut known: HashMap<String, &str> = HashMap::with_capacity(dictionary.len());
        for word in dictionary {
            let small = word.to_lowercase();
            let is_small = small == *word;
            // “may” counts more than “May”.
            if is_small || !known.contains_key(&small) {
                known.insert(small, word);
            }
        }
        let has_dictionary = !known.is_empty();
        let mut all: Vec<(Vec<char>, String, f64)> = Vec::new();
        for line in counts.lines() {
            let Some((word, count)) = line.rsplit_once([' ', '\t']) else {
                continue;
            };
            let (word, Ok(count)) = (word.trim(), count.trim().parse::<f64>()) else {
                continue;
            };
            let small = word.to_lowercase();
            let (text, count) = match known.remove(&small) {
                Some(right) if right != small && word != small => (word.to_owned(), count),
                Some(right) => (right.to_owned(), count),
                // Parts of words, and digits
                None if !is_word(word) => continue,
                None if small == "i" => ("I".to_owned(), count),
                None if has_dictionary => (word.to_owned(), count * DOUBTFUL),
                None => (word.to_owned(), count),
            };
            all.push((fold(&text), text, count));
            if all.len() >= MOST {
                break;
            }
        }
        let rest = known.into_values().filter(|w| is_word(w));
        let rest = rest.take(MOST.saturating_sub(all.len()));
        all.extend(rest.map(|w| (fold(w), w.to_owned(), RARE)));
        all.retain(|(key, _, count)| !key.is_empty() && *count > 0.0);
        all.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        Self::of_sorted(all)
    }

    fn of_sorted(all: Vec<(Vec<char>, String, f64)>) -> Self {
        let total: f64 = all.iter().map(|(.., count)| count).sum::<f64>().max(1.0);
        let mut words = Self::default();
        words.sums.push(0.0);
        let mut sum = 0.0;
        for (key, text, count) in &all {
            words.key_starts.push(words.keys.len() as u32);
            words.keys.extend(key);
            words.text_starts.push(words.texts.len() as u32);
            words.texts.push_str(text);
            words.weights.push((count / total).ln() as f32);
            sum += count / total;
            words.sums.push(sum);
        }
        words.key_starts.push(words.keys.len() as u32);
        words.text_starts.push(words.texts.len() as u32);
        words.letters = words.keys.clone();
        words.letters.sort_unstable();
        words.letters.dedup();
        words.build_tree();
        words
    }

    pub fn len(&self) -> usize {
        self.weights.len()
    }

    pub fn is_empty(&self) -> bool {
        self.weights.is_empty()
    }

    pub fn text(&self, index: usize) -> &str {
        &self.texts[self.text_starts[index] as usize..self.text_starts[index + 1] as usize]
    }

    fn key(&self, index: usize) -> &[char] {
        &self.keys[self.key_starts[index] as usize..self.key_starts[index + 1] as usize]
    }

    fn weight(&self, index: usize) -> f32 {
        self.weights[index]
    }

    /// Those of a range, which begin alike for `depth` letters, that go on with `letter`
    fn narrow(&self, range: Range<usize>, depth: usize, letter: char) -> Range<usize> {
        // Nothing comes before what has ended.
        let at = |index: usize| self.key(index).get(depth).copied();
        let bound = |is_before: &dyn Fn(Option<char>) -> bool, range: Range<usize>| {
            let (mut start, mut end) = (range.start, range.end);
            while start < end {
                let middle = start + (end - start) / 2;
                if is_before(at(middle)) {
                    start = middle + 1;
                } else {
                    end = middle;
                }
            }
            start
        };
        let start = bound(&|c| c < Some(letter), range.clone());
        let end = bound(&|c| c <= Some(letter), start..range.end);
        start..end
    }

    /// The same for all of the letters
    fn narrow_all(&self, letters: &[char]) -> Range<usize> {
        let all = 0..self.len();
        letters.iter().enumerate().fold(all, |range, (depth, c)| {
            if range.is_empty() {
                range
            } else {
                self.narrow(range, depth, *c)
            }
        })
    }

    /// The letters that words of a range go on with, each with where these words are
    fn next(&self, range: Range<usize>, depth: usize) -> Vec<(char, Range<usize>)> {
        let mut all = Vec::new();
        let mut at = range.start;
        while at < range.end {
            let Some(letter) = self.key(at).get(depth).copied() else {
                at += 1;
                continue;
            };
            let found = self.narrow(at..range.end, depth, letter);
            at = found.end;
            all.push((letter, found));
        }
        all
    }

    fn share(&self, range: &Range<usize>) -> f64 {
        self.sums[range.end] - self.sums[range.start]
    }

    /// How likely each letter is after those before it in the same word, from 0 to 1 together
    pub fn next_letters(&self, before: &str) -> HashMap<char, f64> {
        let key = fold(before);
        let range = self.narrow_all(&key);
        let all = self.next(range, key.len());
        let sum: f64 = all.iter().map(|(_, r)| self.share(r)).sum();
        let all = all
            .into_iter()
            .map(|(c, r)| (c, self.share(&r) / sum.max(1e-12)));
        all.collect()
    }

    /// How common a word is, as a logarithm, as in the scores of guesses
    pub fn common(&self, word: &str) -> Option<f32> {
        self.find(word).map(|i| self.weight(i))
    }

    /// Whether it is exactly like that, or with a capital letter as at the start of a sentence
    pub fn has(&self, word: &str) -> bool {
        self.find(word).is_some()
    }

    fn find(&self, word: &str) -> Option<usize> {
        let key = fold(word);
        let small = word.to_lowercase();
        let range = self.narrow_all(&key);
        let mut same = range.take_while(|i| self.key(*i).len() == key.len());
        same.find(|i| {
            let text = self.text(*i);
            text == word || text == small || text.replace('\'', "’") == word.replace('\'', "’")
        })
    }

    // -- The most common ones -------------------------------------------------------------

    fn heavier(&self, a: u32, b: u32) -> u32 {
        let weight = |i: u32| self.weights.get(i as usize).copied().unwrap_or(f32::MIN);
        if weight(b) > weight(a) { b } else { a }
    }

    fn build_tree(&mut self) {
        let count = self.len();
        let mut tree = vec![u32::MAX; count];
        tree.extend(0..count as u32);
        for i in (1..count).rev() {
            tree[i] = self.heavier(tree[2 * i], tree[2 * i + 1]);
        }
        self.tree = tree;
    }

    fn most_common(&self, range: &Range<usize>) -> Option<usize> {
        let count = self.len();
        let (mut start, mut end) = (range.start + count, range.end + count);
        let mut best = u32::MAX;
        while start < end {
            if start % 2 == 1 {
                best = self.heavier(best, self.tree[start]);
                start += 1;
            }
            if end % 2 == 1 {
                end -= 1;
                best = self.heavier(best, self.tree[end]);
            }
            (start, end) = (start / 2, end / 2);
        }
        (best != u32::MAX).then_some(best as usize)
    }

    /// The most common ones of a range, the first one first
    fn top(&self, range: Range<usize>, count: usize) -> Vec<usize> {
        let mut parts = vec![range];
        let mut found = Vec::new();
        while found.len() < count {
            let best = parts.iter().enumerate();
            let best = best.filter_map(|(at, r)| Some((at, self.most_common(r)?)));
            let best = best.max_by(|a, b| self.weight(a.1).total_cmp(&self.weight(b.1)));
            let Some((at, index)) = best else { break };
            let part = parts.swap_remove(at);
            parts.extend([part.start..index, index + 1..part.end]);
            found.push(index);
        }
        found
    }
}

fn is_word(text: &str) -> bool {
    let is_part = |c: char| c.is_alphabetic() || is_mark(c) || matches!(c, '\'' | '’' | '-');
    text.chars().all(is_part)
        && text.chars().next().is_some_and(|c| c != '-' && c != '\'')
        && text.chars().count() <= 40
}

/// What belongs to a letter in scripts that write vowels around others
fn is_mark(c: char) -> bool {
    matches!(c, '\u{64b}'..='\u{65f}' | '\u{670}' | '\u{200c}' | '\u{200d}' | '\u{591}'..='\u{5c7}'
        | '\u{900}'..='\u{963}' | '\u{e31}'..='\u{e4e}' | '\u{300}'..='\u{36f}')
}

/// The word that someone is typing, at the end of a text
pub fn last_word(before: &str) -> &str {
    let is_part = |c: char| c.is_alphabetic() || is_mark(c) || matches!(c, '\'' | '’' | '-');
    let start = before
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_part(*c))
        .last();
    start.map_or("", |(at, _)| {
        before[at..].trim_start_matches(['\'', '’', '-'])
    })
}

/// The word before that, if it is in the same sentence
pub fn word_before(before: &str) -> &str {
    let rest =
        before[..before.len() - last_word(before).len()].trim_end_matches([' ', '\u{a0}', ',']);
    last_word(rest)
}

/// A word as it has to look where something was typed like that: with a capital letter, or only those
pub fn in_case(word: &str, typed: &str, starts: bool) -> String {
    let letters = || typed.chars().filter(|c| c.is_alphabetic());
    if letters().count() > 1 && letters().all(char::is_uppercase) {
        return word.to_uppercase();
    }
    let mut chars = word.chars();
    let is_large = starts || letters().next().is_some_and(char::is_uppercase);
    match chars.next().filter(|_| is_large) {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => word.to_owned(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn english() -> Words {
        let counts = "the 1000\nto 900\nthis 400\nthat 420\ni 800\nit 500\nis 450\nhello 100\nhelp 120\n\
                      helped 20\nworld 90\nwould 200\nwork 180\nword 60\nwords 40\ndon't 150\nthere 140\ntheir 110\n\
                      receive 30\nbecause 130\ngood 210\ngone 90\nhome 160\nmonday 20\nquite 40\nquiet 30\nteh 2\n\
                      café 5\nin 480\non 440\nhi 100\n's 999\n12 5";
        let dictionary = "the to this that I it is hello help helped world would work word words don't there their \
                          receive because good gone home Monday quite quiet café in on zyzzyva hi";
        let dictionary: Vec<String> = dictionary.split(' ').map(str::to_owned).collect();
        Words::new(counts, &dictionary)
    }

    #[test]
    fn words_are_found() {
        let words = english();
        assert!(words.has("hello") && words.has("Hello") && words.has("Monday"));
        // It isn't a word, but someone has written it. Parts of words aren't even that.
        assert!(words.has("teh") && !words.has("'s") && !words.has("monday1"));
        assert!(words.has("don’t") && words.has("don't") && !words.has("dont"));
        assert!(words.has("zyzzyva"));
        let top: Vec<&str> = words
            .top(0..words.len(), 3)
            .into_iter()
            .map(|i| words.text(i))
            .collect();
        assert_eq!(top, ["the", "to", "I"]);
        assert_eq!(words.narrow_all(&['h', 'e']).len(), 3);
    }

    #[test]
    fn letters_that_come_next() {
        let words = english();
        let next = words.next_letters("th");
        assert!(next[&'e'] > next[&'a'] && next[&'a'] > next[&'i']);
        assert!((next.values().sum::<f64>() - 1.0).abs() < 1e-6);
        assert!(words.next_letters("xq").is_empty());
    }

    #[test]
    fn parts_of_a_text() {
        assert_eq!(last_word("I don’t kn"), "kn");
        assert_eq!(last_word("well, don’t"), "don’t");
        assert_eq!(last_word("one "), "");
        assert_eq!(last_word("a 'quo"), "quo");
        assert_eq!(word_before("I like th"), "like");
        assert_eq!(word_before("No. Th"), "");
        assert_eq!(in_case("hello", "He", false), "Hello");
        assert_eq!(in_case("hello", "HE", false), "HELLO");
        assert_eq!(in_case("Monday", "mon", false), "Monday");
        assert_eq!(in_case("it", "", true), "It");
    }

    #[test]
    fn letters_without_accents() {
        let of = |text| fold(text).into_iter().collect::<String>();
        assert_eq!(of("Don’t"), "dont");
        assert_eq!(of("Straße"), "strasse");
        assert_eq!(of("Ёй"), "ей");
        assert_eq!(of("Ελλάς"), "ελλασ");
        assert_eq!(of("İyi"), "iyi");
    }
}

//! Finding words among many: the exact one, those that start with something, and those that someone may have meant.

/// More than this isn't a word that someone wants to look up.
pub const LONGEST: usize = 80;

/// Where something about a word is
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    /// If a dictionary has several files with words
    pub file: u8,
    /// Where its line starts in there, in bytes
    pub at: u32,
}

/// In `keys`
#[derive(Debug, Clone, Copy)]
struct Item {
    start: u32,
    len: u16,
    place: Place,
}

/// Words as [`key`] makes them, in order. There can be half a million, so they are all in one text.
#[derive(Debug, Default)]
pub struct Index {
    keys: String,
    items: Vec<Item>,
}

/// A word without what doesn't matter for finding it: large letters, and how spaces and apostrophes are written
pub fn key(word: &str) -> String {
    let word = word.replace('_', " ").replace('’', "'").to_lowercase();
    word.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The same without hyphens, dots and so on, as the programs that make files for dictd leave them out
pub fn bare_key(word: &str) -> String {
    let is_wanted = |c: &char| c.is_alphanumeric() || c.is_whitespace();
    key(&word
        .replace('_', " ")
        .chars()
        .filter(is_wanted)
        .collect::<String>())
}

impl Index {
    /// Add a word. It can only be found after `finish`.
    pub fn add(&mut self, key: &str, place: Place) {
        let (Ok(start), Ok(len)) = (u32::try_from(self.keys.len()), u16::try_from(key.len()))
        else {
            return;
        };
        if len > 0 {
            self.keys += key;
            self.items.push(Item { start, len, place });
        }
    }

    pub fn finish(&mut self) {
        let keys = std::mem::take(&mut self.keys);
        // Those of the same word stay in their order.
        self.items
            .sort_by(|a, b| text(&keys, a).cmp(text(&keys, b)));
        self.keys = keys;
        self.keys.shrink_to_fit();
        self.items.shrink_to_fit();
    }

    pub fn find(&self, key: &str) -> Vec<Place> {
        let start = self.items.partition_point(|i| text(&self.keys, i) < key);
        let same = self.items[start..].iter();
        let same = same.take_while(|i| text(&self.keys, i) == key);
        same.map(|i| i.place).collect()
    }

    /// Up to so many different words that start with `start`, and the first place of each
    pub fn starting(&self, start: &str, most: usize) -> Vec<(&str, Place)> {
        let from = self.items.partition_point(|i| text(&self.keys, i) < start);
        let mut all: Vec<(&str, Place)> = Vec::new();
        for item in &self.items[from..] {
            let key = text(&self.keys, item);
            if all.len() >= most || !key.starts_with(start) {
                break;
            }
            if all.last().is_none_or(|(last, _)| *last != key) {
                all.push((key, item.place));
            }
        }
        all
    }

    /// Words that differ from `word` in one or two letters, the closest first
    pub fn near(&self, word: &str, most: usize) -> Vec<(usize, &str, Place)> {
        let word: Vec<char> = word.chars().collect();
        // With more than that, short words are close to everything.
        let far = match word.len() {
            0..=2 => return Vec::new(),
            3..=5 => 1,
            _ => 2,
        };
        let mut all: Vec<(usize, &str, Place)> = Vec::new();
        for item in &self.items {
            let key = text(&self.keys, item);
            // Hardly anyone gets the first letter wrong, and most words are out by that.
            if !key.starts_with(word[0]) || key.chars().count().abs_diff(word.len()) > far {
                continue;
            }
            if all.last().is_some_and(|(_, last, _)| *last == key) {
                continue;
            }
            let distance = distance(&word, &key.chars().collect::<Vec<_>>());
            if (1..=far).contains(&distance) {
                all.push((distance, key, item.place));
            }
        }
        all.sort_by_key(|(distance, ..)| *distance);
        all.truncate(most);
        all
    }
}

fn text<'a>(keys: &'a str, item: &Item) -> &'a str {
    let start = item.start as usize;
    &keys[start..start + usize::from(item.len)]
}

/// How many letters have to be added, left out, changed, or swapped with the next one
fn distance(a: &[char], b: &[char]) -> usize {
    let mut before: Vec<usize> = Vec::new();
    let mut last: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let is_other = usize::from(a[i - 1] != b[j - 1]);
            let mut least = (last[j] + 1)
                .min(row[j - 1] + 1)
                .min(last[j - 1] + is_other);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                least = least.min(before[j - 2] + 1);
            }
            row[j] = least;
        }
        before = std::mem::replace(&mut last, row);
    }
    last[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index(words: &[&str]) -> Index {
        let mut index = Index::default();
        for (i, word) in words.iter().enumerate() {
            let at = i as u32;
            index.add(&key(word), Place { file: 0, at });
        }
        index.finish();
        index
    }

    #[test]
    fn keys() {
        assert_eq!(key(" Ice_cream  Cone "), "ice cream cone");
        assert_eq!(key("Don’t"), "don't");
        assert_eq!(bare_key("0,2-Liter-Flasche"), "02literflasche");
        assert_eq!(bare_key("Schöne Grüße!"), "schöne grüße");
    }

    #[test]
    fn finding() {
        let index = index(&["dog", "Zebra", "do", "dog", "Döner", "dogma", ""]);
        let at = |word: &str| -> Vec<u32> { index.find(word).iter().map(|p| p.at).collect() };
        assert_eq!(at("dog"), [0, 3]);
        assert_eq!(at("zebra"), [1]);
        assert!(at("d").is_empty());
        assert!(at("zz").is_empty());
        let start = |text: &str, most| -> Vec<&str> {
            index.starting(text, most).iter().map(|(k, _)| *k).collect()
        };
        assert_eq!(start("do", 9), ["do", "dog", "dogma"]);
        assert_eq!(start("do", 2), ["do", "dog"]);
        assert!(start("x", 9).is_empty());
    }

    #[test]
    fn what_was_meant() {
        let index = index(&["friend", "fiend", "trend", "receive", "friend", "café"]);
        let near =
            |text: &str| -> Vec<&str> { index.near(text, 9).iter().map(|(_, k, _)| *k).collect() };
        assert_eq!(near("freind"), ["friend", "fiend"]);
        assert_eq!(near("recieve"), ["receive"]);
        assert_eq!(near("cafe"), ["café"]);
        assert!(near("ab").is_empty());
        assert!(near("elephant").is_empty());
    }

    #[test]
    fn distances() {
        let distance = |a: &str, b: &str| {
            let chars = |t: &str| t.chars().collect::<Vec<_>>();
            distance(&chars(a), &chars(b))
        };
        assert_eq!(distance("abc", "abc"), 0);
        assert_eq!(distance("abc", "acb"), 1);
        assert_eq!(distance("abc", "ab"), 1);
        assert_eq!(distance("", "ab"), 2);
        assert_eq!(distance("kitten", "sitting"), 3);
    }
}

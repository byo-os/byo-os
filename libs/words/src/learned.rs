//! What someone types themselves: words that no dictionary has, and which one comes after which. It stays on the computer.

use std::collections::HashMap;
use std::fmt::Write;

/// Older ones go once there are more.
const MOST_WORDS: usize = 6000;
const MOST_PAIRS: usize = 20_000;
/// A new word is offered once it was typed that often, as the first time could have been a mistake.
const TWICE: u32 = 2;

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Learned {
    words: HashMap<String, Seen>,
    pairs: HashMap<(String, String), Seen>,
    /// What people don't want to see again
    never: Vec<String>,
    time: u32,
    /// It isn't saved yet.
    pub has_changed: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Seen {
    count: u32,
    last: u32,
}

impl Learned {
    /// Someone has typed a word, after another one or at the start of a sentence, where that is empty.
    pub fn see(&mut self, before: &str, word: &str) {
        let count = word.chars().count();
        if count == 0 || count > 30 || self.is_never(word) {
            return;
        }
        self.time += 1;
        let time = self.time;
        let more = |seen: &mut Seen| {
            seen.count = seen.count.saturating_add(1);
            seen.last = time;
        };
        more(self.words.entry(word.to_owned()).or_default());
        let pair = (before.to_lowercase(), word.to_owned());
        more(self.pairs.entry(pair).or_default());
        forget(&mut self.words, MOST_WORDS);
        forget(&mut self.pairs, MOST_PAIRS);
        self.has_changed = true;
    }

    /// Words that someone uses a lot count more. It is added to how common one is otherwise.
    pub fn bonus(&self, before: &str, word: &str) -> f32 {
        let of_word = self.words.get(word).map_or(0, |s| s.count);
        let pair = (before.to_lowercase(), word.to_owned());
        let of_pair = self.pairs.get(&pair).map_or(0, |s| s.count);
        (1.0 + of_word as f32).ln() * 0.5 + (1.0 + of_pair as f32).ln() * 1.5
    }

    /// Words of their own that begin with something, the most used ones first
    pub fn starting(&self, start: &str, count: usize) -> Vec<(String, u32)> {
        let key = crate::fold(start);
        let all = self.words.iter().filter(|(_, seen)| seen.count >= TWICE);
        let mut found: Vec<(String, u32)> = all
            .filter(|(word, _)| crate::fold(word).starts_with(&key))
            .map(|(word, seen)| (word.clone(), seen.count))
            .collect();
        found.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        found.truncate(count);
        found
    }

    pub fn knows(&self, word: &str) -> bool {
        self.words.get(word).is_some_and(|s| s.count >= TWICE)
    }

    /// What usually comes after a word, or at the start of a sentence
    pub fn after(&self, before: &str, count: usize) -> Vec<String> {
        let before = before.to_lowercase();
        let all = self.pairs.iter().filter(|((one, _), _)| *one == before);
        let mut found: Vec<(&str, Seen)> = all
            .filter(|((_, word), seen)| seen.count >= TWICE && !self.is_never(word))
            .map(|((_, word), seen)| (word.as_str(), *seen))
            .collect();
        found.sort_by(|a, b| b.1.count.cmp(&a.1.count).then(b.1.last.cmp(&a.1.last)));
        found
            .into_iter()
            .take(count)
            .map(|(word, _)| word.to_owned())
            .collect()
    }

    // -- What is never offered ---------------------------------------------------------

    pub fn set_never(&mut self, words: &str) {
        self.never = words.lines().map(|w| w.trim().to_lowercase()).collect();
    }

    pub fn is_never(&self, word: &str) -> bool {
        let small = word.to_lowercase();
        self.never.contains(&small)
    }

    pub fn forget_word(&mut self, word: &str) {
        self.words.remove(word);
        self.pairs.retain(|(_, one), _| one != word);
        self.has_changed = true;
    }

    // -- As a file ---------------------------------------------------------------------

    /// One line for each: `word`, or `word` after another one, with how often and when
    pub fn write(&self) -> String {
        let mut lines: Vec<String> = Vec::new();
        let count = |seen: &Seen| format!("{}\t{}", seen.count, seen.last);
        lines.extend(
            self.words
                .iter()
                .map(|(word, seen)| format!("w\t{word}\t{}", count(seen))),
        );
        let pairs = self.pairs.iter();
        lines.extend(pairs.map(|((one, two), seen)| format!("p\t{one}\t{two}\t{}", count(seen))));
        lines.sort_unstable();
        lines.iter().fold(String::new(), |mut all, line| {
            let _ = writeln!(all, "{line}");
            all
        })
    }

    pub fn read(text: &str) -> Self {
        let mut learned = Self::default();
        for line in text.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            let (count, last) = match parts[..] {
                [.., count, last] => (count.parse().unwrap_or(0), last.parse().unwrap_or(0)),
                _ => continue,
            };
            let seen = Seen { count, last };
            learned.time = learned.time.max(last);
            match parts[..] {
                ["w", word, _, _] => drop(learned.words.insert(word.to_owned(), seen)),
                ["p", one, two, _, _] => {
                    learned.pairs.insert((one.to_owned(), two.to_owned()), seen);
                }
                _ => {}
            }
        }
        learned
    }
}

/// Drop what was used least lately, a tenth at once.
fn forget<K: std::hash::Hash + Eq + Clone>(all: &mut HashMap<K, Seen>, most: usize) {
    if all.len() <= most {
        return;
    }
    let mut times: Vec<u32> = all.values().map(|s| s.last).collect();
    times.sort_unstable();
    let old = times[most / 10];
    all.retain(|_, seen| seen.last > old);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_comes_after() {
        let mut learned = Learned::default();
        for _ in 0..3 {
            learned.see("", "Hello");
            learned.see("Hello", "Zoë");
        }
        learned.see("hello", "world");
        assert_eq!(learned.after("hello", 3), ["Zoë"]);
        assert_eq!(learned.after("", 3), ["Hello"]);
        assert_eq!(learned.starting("zo", 3), [("Zoë".to_owned(), 3)]);
        assert!(learned.bonus("Hello", "Zoë") > learned.bonus("", "Zoë"));
        assert!(learned.knows("Zoë") && !learned.knows("world"));
        let same = Learned::read(&learned.write());
        assert_eq!(same.after("hello", 3), ["Zoë"]);
        learned.set_never("zoë\n");
        assert!(learned.after("hello", 3).is_empty());
        learned.forget_word("Hello");
        assert!(!learned.write().contains("w\tHello"));
    }

    #[test]
    fn it_forgets() {
        let mut learned = Learned::default();
        for i in 0..MOST_WORDS + 10 {
            learned.see("", &format!("word{i}"));
        }
        assert!(learned.words.len() <= MOST_WORDS && learned.words.len() > MOST_WORDS / 2);
        assert!(
            learned
                .words
                .contains_key(&format!("word{}", MOST_WORDS + 9))
        );
    }
}

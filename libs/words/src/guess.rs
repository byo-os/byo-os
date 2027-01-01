//! Which words were probably meant, for keys that were pressed next to the right ones, left out or swapped.

use std::ops::Range;

use crate::{Words, fold};

/// What mistakes cost, as logarithms of how unlikely they are
const OTHER: f32 = 5.2;
const EXTRA: f32 = 4.6;
const MISSING: f32 = 4.0;
const SWAPPED: f32 = 3.6;
/// The same letter twice, or only once, is a smaller one.
const TWICE: f32 = 2.8;
/// An accent was left out, or one was typed that the word doesn't have.
const NO_ACCENT: f32 = 0.35;
const WRONG_ACCENT: f32 = 3.0;
/// For each letter that is still to be typed
pub const LONGER: f32 = 0.35;

/// How many ways to read the keys are looked at
const BEAM: usize = 260;

/// A press: the letters that it could have been, and what each costs, 0 for the best one
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Touch {
    pub letters: Vec<(char, f32)>,
}

impl Touch {
    /// A letter that is known for sure, such as from a real keyboard
    pub fn sure(letter: char) -> Self {
        Self {
            letters: vec![(letter, 0.0)],
        }
    }

    /// Any of a few, as on a key with several
    pub fn any(letters: &str) -> Self {
        Self {
            letters: letters.chars().map(|c| (c, 0.0)).collect(),
        }
    }

    fn cost(&self, letter: char) -> Option<f32> {
        let found = self.letters.iter().find(|(c, _)| *c == letter);
        found.map(|(_, cost)| *cost)
    }

    fn best(&self) -> Option<char> {
        let found = self.letters.iter().min_by(|a, b| a.1.total_cmp(&b.1));
        found.map(|(c, _)| *c)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum How {
    /// Just what was typed, but for accents and the apostrophe
    Same,
    /// It goes on.
    Longer,
    /// Something was typed wrong.
    Corrected,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Guess {
    pub text: String,
    /// The higher, the more likely. They are logarithms.
    pub score: f32,
    pub how: How,
}

#[derive(Debug, Clone)]
struct State {
    range: Range<usize>,
    depth: usize,
    cost: f32,
    mistakes: usize,
}

impl Words {
    /// What the keys can have been for, the most likely first. `typed` is what it looks like now, with its accents.
    pub fn guess(
        &self,
        touches: &[Touch],
        typed: &str,
        most_mistakes: usize,
        count: usize,
    ) -> Vec<Guess> {
        if touches.is_empty() || self.is_empty() {
            return Vec::new();
        }
        let few = match touches.len() {
            0..=2 => 0,
            3..=5 => 1,
            _ => 2,
        };
        let most = few.min(most_mistakes);
        let ends = self.read(touches, most);
        let accents = accents(typed);
        let mut found: Vec<Guess> = Vec::new();
        let mut add = |index: usize, state: &State| {
            let text = self.text(index);
            let more = self.key(index).len() - state.depth;
            let how = match (state.mistakes, more) {
                (0, 0) if state.cost < 0.01 => How::Same,
                (0, _) if state.cost < 0.01 => How::Longer,
                _ => How::Corrected,
            };
            let cost = state.cost + LONGER * more as f32 + accent_cost(&accents, text);
            let score = self.weight(index) - cost;
            match found.iter_mut().find(|g| g.text == text) {
                Some(old) if old.score >= score => {}
                Some(old) => (old.score, old.how) = (score, how),
                None => found.push(Guess {
                    text: text.to_owned(),
                    score,
                    how,
                }),
            }
        };
        for state in &ends {
            let whole = state
                .range
                .clone()
                .take_while(|i| self.key(*i).len() == state.depth);
            whole.for_each(|i| add(i, state));
            // A word that is still wrong isn't finished for anyone.
            if state.mistakes < 2 {
                let longer = self.top(state.range.clone(), count + 1);
                longer.into_iter().for_each(|i| add(i, state));
            }
        }
        found.sort_by(|a, b| b.score.total_cmp(&a.score));
        found.truncate(count);
        found
    }

    /// Follow all keys through the words, with a few mistakes. Returns where that ends.
    fn read(&self, touches: &[Touch], most: usize) -> Vec<State> {
        let start = State {
            range: 0..self.len(),
            depth: 0,
            cost: 0.0,
            mistakes: 0,
        };
        let count = touches.len();
        let mut steps: Vec<Vec<State>> = vec![Vec::new(); count + 1];
        steps[0].push(start);
        for at in 0..=count {
            let mut states = std::mem::take(&mut steps[at]);
            // Letters that are missing go on at the same place.
            let mut more = Vec::new();
            for state in states.iter().filter(|s| s.mistakes < most) {
                let last = at.checked_sub(1).and_then(|i| touches[i].best());
                for (letter, range) in self.next(state.range.clone(), state.depth) {
                    more.push(State {
                        range,
                        depth: state.depth + 1,
                        cost: state.cost + if last == Some(letter) { TWICE } else { MISSING },
                        mistakes: state.mistakes + 1,
                    });
                }
            }
            states.extend(more);
            tidy(&mut states);
            if at == count {
                return states;
            }
            let touch = &touches[at];
            for state in &states {
                let narrowed = |letter: char, cost: f32, mistakes: usize| {
                    let range = self.narrow(state.range.clone(), state.depth, letter);
                    (!range.is_empty()).then_some(State {
                        range,
                        depth: state.depth + 1,
                        cost: state.cost + cost,
                        mistakes: state.mistakes + mistakes,
                    })
                };
                let read = touch.letters.iter();
                steps[at + 1].extend(read.filter_map(|(c, cost)| narrowed(*c, *cost, 0)));
                if state.mistakes >= most {
                    continue;
                }
                // Another letter, one too many, or two in the wrong order
                for (letter, range) in self.next(state.range.clone(), state.depth) {
                    if touch.cost(letter).is_none() {
                        steps[at + 1].push(State {
                            range,
                            depth: state.depth + 1,
                            cost: state.cost + OTHER,
                            mistakes: state.mistakes + 1,
                        });
                    }
                }
                let is_twice = at > 0 && touches[at - 1].best() == touch.best();
                steps[at + 1].push(State {
                    cost: state.cost + if is_twice { TWICE } else { EXTRA },
                    mistakes: state.mistakes + 1,
                    ..state.clone()
                });
                if let Some(next) = touches.get(at + 1)
                    && let (Some(one), Some(two)) = (touch.best(), next.best())
                    && one != two
                {
                    let range = self.narrow(state.range.clone(), state.depth, two);
                    let range = self.narrow(range, state.depth + 1, one);
                    if !range.is_empty() {
                        steps[at + 2].push(State {
                            range,
                            depth: state.depth + 2,
                            cost: state.cost + SWAPPED,
                            mistakes: state.mistakes + 1,
                        });
                    }
                }
            }
        }
        Vec::new()
    }

    /// The same for letters that are known for sure
    pub fn guess_text(&self, typed: &str, most_mistakes: usize, count: usize) -> Vec<Guess> {
        let touches: Vec<Touch> = fold(typed).into_iter().map(Touch::sure).collect();
        self.guess(&touches, typed, most_mistakes, count)
    }
}

/// Keep only the best way to each place, and the best places.
fn tidy(states: &mut Vec<State>) {
    states.sort_by(|a, b| {
        let place = |s: &State| (s.range.start, s.range.end, s.depth);
        place(a).cmp(&place(b)).then(a.cost.total_cmp(&b.cost))
    });
    states.dedup_by(|b, a| a.range == b.range && a.depth == b.depth);
    if states.len() > BEAM {
        states.sort_by(|a, b| a.cost.total_cmp(&b.cost));
        states.truncate(BEAM);
    }
}

/// The letters of a word that have an accent, with where they are
fn accents(word: &str) -> Vec<(usize, char)> {
    let small = word.chars().flat_map(char::to_lowercase);
    let all = small.filter(|c| !matches!(c, '\'' | '’' | '-')).enumerate();
    all.filter(|(_, c)| fold(&c.to_string()) != [*c]).collect()
}

fn accent_cost(typed: &[(usize, char)], word: &str) -> f32 {
    let has = accents(word);
    // Someone who types an accent means it.
    let wrong = typed.iter().filter(|a| !has.contains(a)).count();
    let missing = has.iter().filter(|a| !typed.contains(a)).count();
    wrong as f32 * WRONG_ACCENT + missing as f32 * NO_ACCENT
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::english;

    fn best(typed: &str) -> (String, How) {
        let words = english();
        let found = words.guess_text(typed, 2, 5);
        let first = found
            .first()
            .unwrap_or_else(|| panic!("nothing for {typed}"));
        (first.text.clone(), first.how)
    }

    #[test]
    fn words_go_on() {
        assert_eq!(best("hel"), ("help".into(), How::Longer));
        assert_eq!(best("bec"), ("because".into(), How::Longer));
        assert_eq!(best("mon"), ("Monday".into(), How::Longer));
        assert_eq!(best("the").0, "the");
        assert_eq!(best("dont"), ("don't".into(), How::Same));
        assert_eq!(best("cafe"), ("café".into(), How::Same));
    }

    #[test]
    fn mistakes() {
        for (typed, right) in [
            ("recieve", "receive"),
            ("wrold", "world"),
            ("helo", "hello"),
            ("becuase", "because"),
            ("thhis", "this"),
            ("goof", "good"),
            ("wprds", "words"),
        ] {
            assert_eq!(best(typed), (right.into(), How::Corrected), "{typed}");
        }
        // Too short to say anything
        let found = english().guess_text("zx", 2, 5);
        assert_eq!(found, []);
    }

    #[test]
    fn fingers_that_are_a_bit_off() {
        let words = english();
        // Between “g” and “h” each time
        let touch = |letters: &[(char, f32)]| Touch {
            letters: letters.to_vec(),
        };
        let touches = [
            touch(&[('g', 0.0), ('h', 0.4)]),
            touch(&[('o', 0.0), ('i', 1.0)]),
            touch(&[('n', 0.0), ('m', 0.1)]),
            touch(&[('e', 0.0)]),
        ];
        let found = words.guess(&touches, "gone", 0, 3);
        let texts: Vec<&str> = found.iter().map(|g| g.text.as_str()).collect();
        assert_eq!(texts, ["home", "gone"]);
    }

    #[test]
    fn keys_with_several_letters() {
        // 4663, which is the best known one
        let keys = ["ghi", "mno", "mno", "def"].map(Touch::any);
        let found = english().guess(&keys, "", 0, 5);
        let mut texts: Vec<&str> = found.iter().map(|g| g.text.as_str()).collect();
        assert_eq!(texts[0], "good");
        texts.sort_unstable();
        assert_eq!(texts, ["gone", "good", "home"]);
    }
}

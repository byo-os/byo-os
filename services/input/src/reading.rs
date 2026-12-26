//! Kana that are typed with Latin letters. They can be changed at the caret until they are converted, and what was
//! typed for them is still known.

use std::ops::Range;

use byo_conversion::kana::Romaji;

/// What came from a few letters
#[derive(Debug, Clone, PartialEq)]
struct Unit {
    kana: String,
    typed: String,
}

#[derive(Default)]
pub struct Reading {
    /// Before and after the caret
    before: Vec<Unit>,
    after: Vec<Unit>,
    /// Letters at the caret that aren't kana yet
    romaji: Romaji,
}

fn join(units: &[Unit]) -> String {
    units.iter().map(|u| u.kana.as_str()).collect()
}

impl Reading {
    pub fn is_empty(&self) -> bool {
        self.before.is_empty() && self.after.is_empty() && self.romaji.pending().is_empty()
    }

    /// A letter from `a` to `z`, or something that follows one
    pub fn feed(&mut self, letter: char) {
        let mut typed = self.romaji.pending().to_owned();
        typed.push(letter);
        self.romaji.feed(letter);
        let kana = self.romaji.kana().to_owned();
        if kana.is_empty() {
            return;
        }
        // Only what isn't finished stays there.
        let rest = self.romaji.pending().to_owned();
        let typed = typed.strip_suffix(rest.as_str()).unwrap_or(&typed);
        let typed = typed.to_owned();
        self.before.push(Unit { kana, typed });
        self.romaji.clear();
        rest.chars().for_each(|c| self.romaji.feed(c));
    }

    /// Something that is no letter
    pub fn put(&mut self, text: &str, typed: char) {
        self.settle();
        self.before.push(Unit {
            kana: text.to_owned(),
            typed: typed.to_string(),
        });
    }

    /// Nothing else belongs to the letters any more, so an `n` is ん.
    pub fn settle(&mut self) {
        let typed = self.romaji.pending().to_owned();
        if !typed.is_empty() {
            let kana = resolved(&typed).to_owned();
            self.before.push(Unit { kana, typed });
            self.romaji.clear();
        }
    }

    /// Whether these letters are waiting for the next one
    pub fn is_after(&self, letters: &str) -> bool {
        self.romaji.pending() == letters
    }

    pub fn backspace(&mut self) {
        if !self.romaji.pending().is_empty() {
            let mut rest: Vec<char> = self.romaji.pending().chars().collect();
            rest.pop();
            self.romaji.clear();
            rest.into_iter().for_each(|c| self.romaji.feed(c));
            return;
        }
        let Some(mut unit) = self.before.pop() else {
            return;
        };
        unit.kana.pop();
        if !unit.kana.is_empty() {
            unit.typed = without_small(&unit.typed);
            self.before.push(unit);
        }
    }

    /// What is after the caret
    pub fn delete(&mut self) {
        self.settle();
        if !self.after.is_empty() {
            self.after.remove(0);
        }
    }

    pub fn go(&mut self, forwards: bool) {
        self.settle();
        if forwards && !self.after.is_empty() {
            self.before.push(self.after.remove(0));
        } else if !forwards && let Some(unit) = self.before.pop() {
            self.after.insert(0, unit);
        }
    }

    pub fn go_to_end(&mut self, forwards: bool) {
        self.settle();
        self.before.append(&mut self.after);
        if !forwards {
            std::mem::swap(&mut self.before, &mut self.after);
        }
    }

    /// What is before and after the caret, with the letters as they are
    pub fn parts(&self) -> (String, String) {
        let before = join(&self.before) + self.romaji.pending();
        (before, join(&self.after))
    }

    /// Kana without letters that aren't finished, if the caret is at the end
    pub fn finished(&self) -> Option<String> {
        self.after.is_empty().then(|| join(&self.before))
    }

    pub fn text(&self) -> String {
        join(&self.before) + resolved(self.romaji.pending()) + &join(&self.after)
    }

    /// The letters that were typed for some characters of [`Self::text`], once it is settled
    pub fn typed(&self, range: Range<usize>) -> String {
        let mut at = 0;
        let units = self.before.iter().chain(&self.after);
        let inside = units.filter(|unit| {
            let start = at;
            at += unit.kana.chars().count();
            range.contains(&start)
        });
        inside.map(|u| u.typed.as_str()).collect()
    }
}

/// What letters are if nothing comes after them
fn resolved(letters: &str) -> &str {
    match letters {
        "n" => "ん",
        other => other,
    }
}

/// What someone would have typed for き if they typed `kya`
fn without_small(typed: &str) -> String {
    let start = typed.trim_end_matches(['a', 'i', 'u', 'e', 'o']);
    let vowel = match start.chars().next() {
        Some('f' | 'v' | 'w') => 'u',
        Some('t' | 'd') if start.ends_with('h') => 'e',
        _ => 'i',
    };
    let start = match start {
        "th" => "t",
        "dh" => "d",
        other => other.strip_suffix('y').unwrap_or(other),
    };
    format!("{start}{vowel}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn type_in(text: &str) -> Reading {
        let mut reading = Reading::default();
        for c in text.chars() {
            match c {
                '<' => reading.go(false),
                '>' => reading.go(true),
                '#' => reading.backspace(),
                'a'..='z' => reading.feed(c),
                other => reading.put(&other.to_string(), other),
            }
        }
        reading
    }

    #[test]
    fn letters_become_kana() {
        assert_eq!(type_in("nihongo").text(), "にほんご");
        assert_eq!(type_in("kitte").text(), "きって");
        assert_eq!(type_in("kyouto").text(), "きょうと");
        assert_eq!(type_in("hon").text(), "ほん");
        assert_eq!(type_in("hon").parts().0, "ほn");
        assert_eq!(type_in("hon1").text(), "ほん1");
    }

    #[test]
    fn changes_at_the_caret() {
        assert_eq!(type_in("kaki<sa").text(), "かさき");
        assert_eq!(type_in("kaki<<sa>>to").text(), "さかきと");
        assert_eq!(type_in("kaki#").text(), "か");
        assert_eq!(type_in("kak#").text(), "か");
        assert_eq!(type_in("kya#").text(), "き");
        let mut reading = type_in("kaki<");
        reading.delete();
        assert_eq!(reading.text(), "か");
        reading.go_to_end(false);
        reading.feed('a');
        assert_eq!(reading.parts(), ("あ".into(), "か".into()));
        assert!(type_in("ka#").is_empty());
    }

    #[test]
    fn what_was_typed() {
        let mut reading = type_in("kittenihon");
        reading.settle();
        assert_eq!(reading.text(), "きってにほん");
        assert_eq!(reading.typed(0..6), "kittenihon");
        assert_eq!(reading.typed(3..6), "nihon");
        let reading = type_in("kya#");
        assert_eq!(reading.typed(0..1), "ki");
        assert_eq!(type_in("sha#").typed(0..1), "shi");
        assert_eq!(type_in("fa#").typed(0..1), "fu");
    }
}

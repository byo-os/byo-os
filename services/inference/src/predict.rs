//! Which words fit a text, and what may come next. Nothing here remembers what someone has written for longer than it is asked about it.

use candle_core::Result;

use crate::model::Model;

/// How much of the text matters, in tokens. It is looked at again each time something before that changes.
const MOST_BEFORE: usize = 96;

/// How likely a phrase has to be as a whole to be offered, among all that begin with what was typed
const SURE: f32 = 0.25;
/// What saves fewer letters is typed as fast as it is read.
const LEAST_SAVED: usize = 6;
const MOST_WORDS: usize = 6;
/// Tokens of a phrase, as one that isn't a word yet could go on forever
const MOST_STEPS: usize = 14;

/// What someone has written, and what they may be about to write
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Question {
    /// The text before the word that is being typed
    pub before: String,
    /// The word so far
    pub typed: String,
    /// Words that it could be, as they would be written
    pub words: Vec<String>,
    /// How many others to find
    pub next: usize,
    /// Whether to go on after the best one
    pub wants_phrase: bool,
}

/// How likely is what, as logarithms
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Answer {
    pub scores: Vec<f32>,
    pub next: Vec<(String, f32)>,
    pub phrase: Option<String>,
}

/// What a text has to begin with for the model. Granite needs something before the first word, and its own sign for that confuses it.
const START: &str = "\n";

/// Capital letters and accents don't matter for whether a word begins with what was typed.
fn begins(word: &str, typed: &str) -> bool {
    let mut letters = word.chars();
    typed.chars().all(|c| {
        letters.next().is_some_and(|l| {
            l == c
                || byo_kit::find::simplify(&l.to_string())
                    == byo_kit::find::simplify(&c.to_string())
        })
    })
}

fn is_in_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '\'' | '’' | '-')
}

/// A word comes after a space, which belongs to its token, but not at the start of a line or after a quote.
fn needs_space(before: &str) -> bool {
    before.ends_with([' ', '\u{a0}'])
}

pub struct Predictor {
    model: Model,
}

impl Predictor {
    pub fn new(model: Model) -> Self {
        Self { model }
    }

    /// The tokens of the text, without the space at its end
    fn text(&self, before: &str) -> Vec<u32> {
        let before = before.trim_end_matches([' ', '\u{a0}']);
        let mut all = self.model.tokens(&format!("{START}{before}"));
        if all.len() > MOST_BEFORE {
            // Cut it in large steps, as all has to be computed again whenever the start moves.
            let step = MOST_BEFORE / 2;
            let cut = (all.len() - MOST_BEFORE).div_ceil(step) * step;
            all.drain(..cut);
        }
        all
    }

    /// Answer a question, unless `stops` says that nobody wants to know any more.
    pub fn answer(
        &mut self,
        question: &Question,
        stops: &dyn Fn() -> bool,
    ) -> Result<Option<Answer>> {
        let text = self.text(&question.before);
        if text.is_empty() {
            return Ok(Some(Answer::default()));
        }
        let space = if needs_space(&question.before) {
            " "
        } else {
            ""
        };
        self.model.after(&text)?;
        if stops() {
            return Ok(None);
        }
        let tokens: Vec<Vec<u32>> = { question.words.iter() }
            .map(|word| self.model.tokens(&format!("{space}{word}")))
            .collect();
        let scores = self.model.score(&text, &tokens)?;
        let next = self.next(&text, space, question)?;
        let mut answer = Answer {
            scores,
            next,
            phrase: None,
        };
        if question.wants_phrase {
            if stops() {
                return Ok(None);
            }
            let best = self.best(question, &answer);
            if let Some((word, likely)) = best {
                let typed = question.typed.chars().count();
                answer.phrase = match self.phrase(&text, space, &word, likely, stops)? {
                    Some(phrase) => phrase.filter(|p| p.chars().count() >= typed + LEAST_SAVED),
                    None => return Ok(None),
                };
            }
        }
        Ok(Some(answer))
    }

    /// The likeliest words that are a single token, which common ones are
    fn next(
        &mut self,
        text: &[u32],
        space: &str,
        question: &Question,
    ) -> Result<Vec<(String, f32)>> {
        if question.next == 0 {
            return Ok(Vec::new());
        }
        let after = self.model.after(text)?.to_vec();
        let pieces = self.model.pieces();
        let mut best: Vec<(u32, f32)> = (0..).zip(after).filter(|(_, v)| *v > -12.0).collect();
        best.sort_by(|a, b| b.1.total_cmp(&a.1));
        let word = |token: u32| {
            let piece = std::str::from_utf8(pieces.get(token as usize)?).ok()?;
            let word = piece.strip_prefix(space)?;
            let is_word = word.chars().next()?.is_alphabetic() && word.chars().all(is_in_word);
            (is_word && begins(word, &question.typed)).then(|| word.to_owned())
        };
        let found = best.into_iter().filter_map(|(t, v)| Some((word(t)?, v)));
        Ok(found.take(question.next).collect())
    }

    /// The word to go on after, if it is likely enough, and the logarithm of how likely it is
    fn best(&self, question: &Question, answer: &Answer) -> Option<(String, f32)> {
        let words = question.words.iter().zip(&answer.scores);
        let words = words.map(|(w, s)| (w.as_str(), *s));
        let more = answer.next.iter().map(|(w, s)| (w.as_str(), *s));
        let mut all: Vec<(&str, f32)> = words.chain(more).collect();
        all.sort_by(|a, b| a.0.cmp(b.0).then(b.1.total_cmp(&a.1)));
        all.dedup_by(|a, b| a.0 == b.0);
        all.retain(|(word, _)| begins(word, &question.typed));
        let sum: f32 = match question.typed.is_empty() {
            true => 1.0,
            false => all.iter().map(|(_, s)| s.exp()).sum(),
        };
        let (word, score) = all.into_iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
        let likely = score - sum.max(f32::MIN_POSITIVE).ln();
        (likely.exp() > SURE).then(|| (word.to_owned(), likely))
    }

    /// Go on after a word, as far as that is likely. Returns `None` if nobody wants to know any more.
    #[expect(clippy::option_option)]
    fn phrase(
        &mut self,
        text: &[u32],
        space: &str,
        word: &str,
        mut likely: f32,
        stops: &dyn Fn() -> bool,
    ) -> Result<Option<Option<String>>> {
        let mut tokens = text.to_vec();
        tokens.extend(self.model.tokens(&format!("{space}{word}")));
        let mut bytes = Vec::new();
        // Up to where all words are whole
        let mut whole = 0;
        for _ in 0..MOST_STEPS {
            if stops() {
                return Ok(None);
            }
            let after = self.model.after(&tokens)?;
            let best = (0u32..).zip(after).max_by(|a, b| a.1.total_cmp(b.1));
            let Some((token, score)) = best.map(|(t, s)| (t, *s)) else {
                break;
            };
            let piece = &self.model.pieces()[token as usize];
            let is_word_char =
                |b: &u8| b.is_ascii_alphanumeric() || *b >= 0x80 || matches!(b, b'\'' | b'-');
            // What was there is a whole word if this doesn't go on with it.
            let ends = self.model.is_end(token) || !piece.first().is_some_and(is_word_char);
            if ends {
                whole = bytes.len();
            }
            let (first, rest) = piece.split_first().unwrap_or((&b'\n', &[]));
            let fits = (is_word_char(first) || *first == b' ') && rest.iter().all(is_word_char);
            likely += score;
            let count = bytes.iter().filter(|b| **b == b' ').count();
            if !fits
                || self.model.is_end(token)
                || likely.exp() < SURE
                || (ends && count + 1 >= MOST_WORDS)
            {
                break;
            }
            bytes.extend_from_slice(piece);
            tokens.push(token);
        }
        bytes.truncate(whole);
        let more = String::from_utf8(bytes).unwrap_or_default();
        let more = more.trim_end();
        // Otherwise, it is only the word itself.
        let goes_on = more.starts_with(' ');
        Ok(Some(goes_on.then(|| format!("{word}{more}"))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_word_begins_with() {
        assert!(begins("über", "ub"));
        assert!(begins("Monday", "mon"));
        assert!(begins("the", ""));
        assert!(!begins("the", "thx"));
        assert!(!begins("the", "them"));
    }

    #[test]
    fn spaces_before_words() {
        assert!(needs_space("Hello "));
        assert!(!needs_space(""));
        assert!(!needs_space("Hello\n"));
        assert!(!needs_space("He said “"));
    }
}

//! What fits a sentence. A small language model on this computer says that, if there is one (`services/inference`). The words themselves
//! are still from our lists, and all works without it: it only changes their order a moment later.

use byo_words::{Guess, How, LONGER, fold};

use super::writing::Offer;
use super::*;

/// How much of the text it gets to know, in characters
const MOST: usize = 200;
/// Words that it is asked about, and those that it can add
pub(super) const ASKED: usize = 12;
/// How long those from before stay above the keys, so that they don't change twice for each letter
const HELD: Duration = Duration::from_millis(90);
/// What it says nothing about is less likely than this.
const UNSAID: f32 = -14.0;
/// What is less likely than that isn't offered before someone has typed a letter of it.
const LEAST: f32 = -4.6;
/// Longer ones don't fit above the keys.
const MOST_PHRASE: usize = 28;

/// What words are sorted for
#[derive(Debug, Clone, Copy)]
pub(super) enum Use {
    Offered,
    /// What someone has hit counts more than what fits.
    Corrected,
    Drawn,
}

impl Use {
    /// How much it counts what fits. This was measured with real sentences, see INFERENCE.md. The model knows English best.
    fn weight(self, is_english: bool) -> f32 {
        match (self, is_english) {
            (Self::Offered, true) => 1.5,
            (Self::Offered, false) | (Self::Drawn, true) => 1.0,
            (Self::Drawn, false) | (Self::Corrected, true) => 0.5,
            (Self::Corrected, false) => 0.25,
        }
    }
}

/// A model that can be asked
#[derive(Debug)]
struct Model {
    id: String,
    languages: Vec<String>,
}

/// The text before a word, and what there is of the word
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct About {
    pub start: String,
    pub typed: String,
}

#[derive(Debug, Default)]
pub(super) struct Answer {
    scores: HashMap<String, f32>,
    /// Words that it has thought of itself
    next: Vec<String>,
    phrase: Option<String>,
}

#[derive(Debug, Default)]
pub(super) struct Fitting {
    model: Option<Model>,
    /// What it was asked about last, and the number of that question while there is no answer
    about: Option<About>,
    asked: Option<u64>,
    answer: Option<Answer>,
    /// What is shown until there is an answer
    held: Option<(Vec<Offer>, Instant)>,
    /// The last one of so many places above the keys is wide, for a phrase.
    pub wide: Option<usize>,
}

impl Fitting {
    pub fn held_until(&self) -> Option<Instant> {
        self.held.as_ref().map(|(_, until)| *until)
    }

    pub fn wait(&mut self, now: Instant) {
        self.held.take_if(|(_, until)| *until <= now);
    }

    /// It is about something else now.
    pub fn clear(&mut self) {
        (self.about, self.asked, self.answer, self.held) = (None, None, None, None);
    }

    /// What was said about exactly this
    fn about(&self, about: &About) -> Option<&Answer> {
        self.answer
            .as_ref()
            .filter(|_| self.about.as_ref() == Some(about))
    }
}

/// The part of the text that matters. It begins with a sentence, so that it stays the same while someone types on.
fn last_part(before: &str) -> &str {
    let Some((cut, _)) = before.char_indices().rev().nth(MOST - 1) else {
        return before;
    };
    let last = &before[cut..];
    let sentence = last.char_indices().find(|(i, c)| {
        let next = last[i + c.len_utf8()..].chars().next();
        *c == '\n' || ".!?…".contains(*c) && next == Some(' ')
    });
    let space = || last.char_indices().find(|(_, c)| c.is_whitespace());
    let end = sentence.or_else(space).map_or(0, |(i, c)| i + c.len_utf8());
    last[end..].trim_start_matches(' ')
}

/// Without the last words if all are too long
fn short(phrase: &str) -> Option<&str> {
    let mut phrase = phrase;
    while phrase.chars().count() > MOST_PHRASE {
        phrase = phrase.rsplit_once(' ')?.0;
    }
    phrase.contains(' ').then_some(phrase)
}

impl Service {
    /// There is a model, or not any more.
    pub(super) fn hear_model(&mut self, id: &str, props: Option<&[Prop]>) {
        let old = self.fitting.model.take();
        self.fitting.clear();
        self.fitting.model = match props {
            Some(props) => Some(Model {
                id: id.to_owned(),
                languages: { get(props, "languages").unwrap_or_default() }
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect(),
            }),
            None => old.filter(|m| m.id != id),
        };
        self.update_words();
    }

    /// It knows the language of the keys.
    pub(super) fn can_fit(&self) -> bool {
        let language = words::language_of(self.layout().id);
        let language = language.split('-').next().unwrap_or_default();
        let model = self.fitting.model.as_ref();
        let is_wanted = self.options.suggests || self.options.corrects;
        is_wanted && model.is_some_and(|m| m.languages.iter().any(|l| l == language))
    }

    fn is_english(&self) -> bool {
        words::language_of(self.layout().id).starts_with("en")
    }

    /// What the word that is being typed is about. `typed` is at the end of the text.
    pub(super) fn about(&self, typed: &str) -> About {
        let before = self.field().and_then(|f| f.before.as_deref());
        let before = last_part(before.unwrap_or_default());
        About {
            start: before.strip_suffix(typed).unwrap_or(before).to_owned(),
            typed: typed.to_owned(),
        }
    }

    /// Ask what fits, unless it was asked already. What there is without an answer is shown only if that takes too long.
    pub(super) fn ask_fitting(&mut self, about: About, typed: &str, words: &[String], more: usize) {
        if self.fitting.about.as_ref() == Some(&about) || !self.can_fit() {
            return;
        }
        let Some(model) = self.fitting.model.as_ref().map(|m| m.id.clone()) else {
            return;
        };
        self.seq += 1;
        let mut props = vec![val("before", &*about.start), val("typed", typed)];
        props.push(byo_kit::out::lines("words", words, String::clone));
        props.push(val("next", more.to_string()));
        flag_if(
            &mut props,
            "phrase",
            self.options.suggests_phrases && more > 0,
        );
        let seq = self.seq;
        self.out
            .batch(|em| em.request("predict", seq, &model, &props));
        self.fitting.asked = Some(seq);
        self.fitting.about = Some(about);
        self.fitting.answer = None;
    }

    /// Keep what is above the keys for a moment, as it is about to be another one again.
    pub(super) fn hold_offers(&mut self, old: Vec<Offer>, old_about: Option<&About>) {
        let is_same_word = |about: &About| {
            let now = self.fitting.about.as_ref();
            now.is_some_and(|now| now.start == about.start && !now.typed.is_empty())
                && !about.typed.is_empty()
        };
        if self.fitting.asked.is_none() || !old_about.is_some_and(is_same_word) {
            self.fitting.held = None;
        } else if self.fitting.held.is_none() && !old.is_empty() {
            self.fitting.held = Some((old, self.now + HELD));
        }
    }

    pub(super) fn last_about(&self) -> Option<About> {
        self.fitting.about.clone()
    }

    /// Returns whether the answer was about this.
    pub(super) fn hear_fitting(&mut self, seq: u64, props: &[Prop]) {
        if self.fitting.asked != Some(seq) {
            return;
        }
        self.fitting.asked = None;
        self.fitting.held = None;
        if has(props, "error") {
            return;
        }
        let pairs = |words, scores| {
            let words = get(props, words).unwrap_or_default().lines();
            let scores = get(props, scores).unwrap_or_default().split(' ');
            let scores = scores.map(|s| s.parse().ok().filter(|s: &f32| s.is_finite()));
            let pairs = words.zip(scores);
            pairs.filter_map(|(w, s)| Some((w.to_owned(), s?)))
        };
        let more: Vec<(String, f32)> = pairs("next", "next-scores").take(ASKED).collect();
        self.fitting.answer = Some(Answer {
            next: more.iter().map(|(w, _)| w.clone()).collect(),
            scores: more.into_iter().chain(pairs("words", "scores")).collect(),
            phrase: get(props, "phrase").map(|p| byo_kit::plain::line(p, 100)),
        });
        match () {
            () if !self.nine.is_empty() => self.sort_nine(),
            () if self.is_just_drawn() => self.sort_drawn(),
            () => self.update_words(),
        }
    }

    // -- Using what it said ------------------------------------------------------------

    /// Words that it has thought of, if they are in our lists, too
    pub(super) fn add_fitting(&self, about: &About, before: &str, found: &mut Vec<Guess>) {
        let Some(answer) = self.fitting.about(about) else {
            return;
        };
        let length = fold(&about.typed).len();
        for text in &answer.next {
            let small = text.to_lowercase();
            let is_there = found.iter().any(|g| g.text.to_lowercase() == small);
            let Some(common) = self.library.common(text).filter(|_| !is_there) else {
                continue;
            };
            let more = fold(text).len().saturating_sub(length);
            if more > 0 && !self.library.learned.is_never(text) {
                let bonus = self.library.learned.bonus(before, text);
                found.push(Guess {
                    score: common + bonus - LONGER * more as f32,
                    how: How::Longer,
                    text: text.clone(),
                });
            }
        }
    }

    /// The most fitting ones first. `shown` is how a word was asked about.
    pub(super) fn sort_by_fit(
        &self,
        about: &About,
        found: &mut [Guess],
        used: Use,
        shown: &dyn Fn(&Guess) -> String,
    ) {
        let Some(answer) = self.fitting.about(about) else {
            return;
        };
        let weight = used.weight(self.is_english());
        let score = |guess: &Guess| {
            let said = answer.scores.get(&shown(guess));
            let said = said.or_else(|| answer.scores.get(&guess.text));
            guess.score + weight * said.copied().unwrap_or(UNSAID).max(UNSAID)
        };
        found.sort_by(|a, b| score(b).total_cmp(&score(a)));
    }

    /// What may come after a space, together with what someone usually writes there
    pub(super) fn next_words(&self, about: &About, before: &str, own: Vec<String>) -> Vec<String> {
        let Some(answer) = self.fitting.about(about) else {
            return own;
        };
        let learned = &self.library.learned;
        let score = |word: &String| {
            let said = answer.scores.get(word).copied().unwrap_or(UNSAID);
            said.max(UNSAID) + learned.bonus(before, word)
        };
        let more = answer.next.iter().filter(|word| {
            let is_likely = answer.scores.get(*word).is_some_and(|s| *s > LEAST);
            is_likely && self.library.has(word) && !learned.is_never(word)
        });
        let mut all: Vec<(String, f32)> = { own.iter().chain(more) }
            .map(|word| (word.clone(), score(word)))
            .collect();
        all.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut words: Vec<String> = Vec::new();
        for (word, _) in all {
            let small = word.to_lowercase();
            if !words.iter().any(|w| w.to_lowercase() == small) {
                words.push(word);
            }
        }
        words
    }

    /// Several words at once, if someone wants that
    pub(super) fn next_phrase(&self, about: &About) -> Option<String> {
        let answer = self.fitting.about(about)?;
        let phrase = short(answer.phrase.as_deref()?)?;
        let learned = &self.library.learned;
        let is_never = learned.is_never(phrase) || phrase.split(' ').any(|w| learned.is_never(w));
        (self.options.suggests_phrases && !is_never).then(|| phrase.to_owned())
    }

    /// What is above the keys now
    pub(super) fn shown_offers(&self) -> &[Offer] {
        match &self.fitting.held {
            Some((old, _)) => old,
            None => &self.offers,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_it_gets_to_know_begins_with_a_sentence() {
        assert_eq!(last_part("Hello there "), "Hello there ");
        let long = format!("{}end. Then this. And ", "word ".repeat(40));
        assert_eq!(last_part(&long), "Then this. And ");
        // It is the same for a while.
        assert_eq!(last_part(&format!("{long}more ")), "Then this. And more ");
        let one = "é".repeat(150) + " " + &"a".repeat(100);
        assert_eq!(last_part(&one), "a".repeat(100));
    }

    #[test]
    fn long_phrases_lose_words() {
        assert_eq!(short("looking forward to"), Some("looking forward to"));
        assert_eq!(
            short("looking forward to seeing everyone"),
            Some("looking forward to seeing")
        );
        assert_eq!(short(&"a".repeat(40)), None);
        assert_eq!(short("one"), None);
    }
}

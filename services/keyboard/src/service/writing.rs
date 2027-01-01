//! Words: what is offered above the keys, what is corrected, and words that are drawn or typed with a few keys.

use byo_words::{Guess, How, Touch, fold, in_case, last_word, word_before};

use super::*;

/// How many words are above the keys
pub(super) const OFFERED: usize = 3;
const OFFERED_LARGE: usize = 5;

/// How much likelier another word has to be to be put there instead of what was typed
const SURE: f32 = 2.2;
/// What a word costs that isn't in any dictionary, for comparing it with one that is
const UNKNOWN: f32 = -19.0;

/// What is offered
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Offer {
    pub text: String,
    pub kind: Kind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// Just what was typed, for whoever doesn't want it to be corrected
    Typed,
    /// A space makes this of what was typed.
    Correction,
    Word,
    /// Instead of the last word, or after it
    Emoji,
    /// More than a word, which an app has offered
    Phrase,
}

/// The word that is being typed
#[derive(Debug, Default)]
pub(super) struct Word {
    /// Where fingers were, as what the keys can have meant
    touches: Vec<Touch>,
    /// It was drawn, or chosen, so the next one needs a space before it.
    is_whole: bool,
    /// Our own space is after it, which a comma doesn't want before it.
    has_space: bool,
    /// What was typed before the last correction, what became of it, and what is after that
    corrected: Option<(String, String, String)>,
    /// Someone wanted this as it is.
    declined: Option<String>,
}

impl Word {
    /// Another place in the text, or another field
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn deleted(&mut self) {
        self.touches.pop();
        self.is_whole = false;
        self.has_space = false;
        self.corrected = None;
    }
}

/// A word that is typed with a few keys
#[derive(Debug, Default)]
pub(super) struct Nine {
    keys: Vec<Touch>,
    /// What these can be, and which one it is now
    found: Vec<String>,
    pub chosen: usize,
    is_large: bool,
}

impl Nine {
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    fn text(&self) -> String {
        let count = self.found.len().max(1);
        let found = self.found.get(self.chosen % count).cloned();
        // No word has these letters.
        let first = |t: &Touch| t.letters.first().map(|(c, _)| *c);
        found.unwrap_or_else(|| self.keys.iter().filter_map(first).collect())
    }
}

impl Service {
    /// The languages whose words count: that of the keys, and all others that someone writes in with the same letters
    pub(super) fn update_languages(&mut self) {
        let now = self.layout();
        let mut wanted = vec![words::language_of(now.id).to_owned()];
        if self.options.is_multilingual {
            let is_same = |l: &&'static Layout| l.is_plain() && l.has_latin() == now.has_latin();
            let others = self.choices.iter().map(|c| c.layout).filter(is_same);
            for layout in others.filter(|_| now.has_latin()) {
                let name = words::language_of(layout.id).to_owned();
                if !wanted.contains(&name) {
                    wanted.push(name);
                }
            }
        }
        let needs_any = self.options.suggests || self.options.corrects || self.options.can_swipe;
        if !now.is_plain() || !needs_any || !self.has_frame {
            wanted.clear();
        }
        self.library.want(wanted);
    }

    pub(super) fn has_words(&self) -> bool {
        !self.library.is_empty()
    }

    /// Words are written here, and may be looked at.
    fn is_writing(&self) -> bool {
        let is_text = self
            .field()
            .is_some_and(|f| f.purpose.has_words() && f.spells);
        is_text && self.choice().is_plain()
    }

    pub(super) fn offered(&self) -> usize {
        let is_wide = self.screen.0 >= 700.0 && self.board.is_large;
        if is_wide { OFFERED_LARGE } else { OFFERED }
    }

    /// There is a bar for words, also while there are none.
    pub(super) fn has_bar(&self) -> bool {
        let is_text = self.field().is_some_and(|f| f.purpose.has_words());
        let has_any = self.has_words() || !self.hints.is_empty();
        self.options.suggests && is_text && has_any && self.choice().is_plain()
    }

    /// What is before the caret: the word that is being typed, and the one before it
    fn around_word(&self) -> Option<(String, String, bool)> {
        let field = self.field()?;
        let before = field.before.as_deref()?;
        let word = last_word(before).to_owned();
        let is_start = {
            let mut start = field.clone();
            start.before = Some(before[..before.len() - word.len()].to_owned());
            start.is_at_start()
        };
        Some((word, word_before(before).to_owned(), is_start))
    }

    /// What the keys can have meant that a finger was on
    pub(super) fn touch_letter(&mut self, sign: &Sign, at: (f64, f64)) {
        let Some(letter) = fold(&sign.text).first().copied() else {
            return;
        };
        let touch = self.board.letters_near(at.0, at.1, letter);
        self.word.touches.push(Touch { letters: touch });
    }

    /// Find what to offer for what is there now.
    pub(super) fn update_words(&mut self) {
        self.offers.clear();
        if !self.is_writing() || !self.nine.is_empty() {
            return self.offer_nine();
        }
        let Some((word, before, is_start)) = self.around_word() else {
            self.word.touches.clear();
            return;
        };
        let length = fold(&word).len();
        let count = self.offered();
        let hints = self.hints_for(&word, before.is_empty());
        if word.is_empty() {
            self.word.touches.clear();
            let after = self.library.learned.after(&before, count);
            let after = after.into_iter().map(|w| in_case(&w, "", is_start));
            let emoji = self.emoji_of(&before);
            let emoji = emoji.into_iter().filter(|_| !before.is_empty());
            self.offers.extend(hints);
            self.offers.extend(after.map(|text| Offer {
                text,
                kind: Kind::Word,
            }));
            self.offers
                .truncate(count - usize::from(!before.is_empty()).min(count - 1));
            self.offers.extend(emoji);
            self.offers.truncate(count);
            return;
        }
        if self.word.touches.len() != length {
            // The caret is elsewhere now, or it came from a real keyboard.
            self.word.touches = fold(&word).into_iter().map(Touch::sure).collect();
        }
        let is_known = self.library.has(&word);
        let was_declined = self.word.declined.as_deref() == Some(&word);
        let mistakes = if is_known || was_declined { 1 } else { 2 };
        let mut found = self
            .library
            .guess(&self.word.touches, &word, &before, mistakes);
        self.add_learned(&word, &before, &mut found);
        let correction = self.correction(&word, is_known || was_declined, &found);
        let shown = |guess: &Guess| in_case(&guess.text, &word, is_start && is_large(&word));
        let mut words: Vec<Offer> = Vec::new();
        if let Some(text) = &correction {
            words.push(Offer {
                text: word.clone(),
                kind: Kind::Typed,
            });
            words.push(Offer {
                text: in_case(text, &word, false),
                kind: Kind::Correction,
            });
        }
        words.extend(hints);
        for guess in &found {
            let text = shown(guess);
            let is_there = words.iter().any(|o| o.text == text);
            if !is_there && text != word {
                words.push(Offer {
                    text,
                    kind: Kind::Word,
                });
            }
        }
        let emoji = self.emoji_of(&word);
        words.truncate(count - usize::from(emoji.is_some()));
        words.extend(emoji);
        self.offers = words;
    }

    /// Words of their own that no dictionary has
    fn add_learned(&self, word: &str, before: &str, found: &mut Vec<Guess>) {
        for (text, count) in self.library.learned.starting(word, 3) {
            let bonus = self.library.learned.bonus(before, &text);
            let is_same = fold(&text) == fold(word);
            let is_known = found.iter().any(|g| g.text == text);
            if !is_known && !self.library.learned.is_never(&text) {
                found.push(Guess {
                    score: -13.0 + bonus + (count as f32).ln() * 0.5,
                    how: if is_same { How::Same } else { How::Longer },
                    text,
                });
            }
        }
        found.sort_by(|a, b| b.score.total_cmp(&a.score));
    }

    /// What a space makes of a word
    fn correction(&self, word: &str, is_right: bool, found: &[Guess]) -> Option<String> {
        let corrects = self.options.corrects && self.field().is_some_and(|f| f.corrects);
        // Codes and so on, and names that someone writes like that on purpose
        let is_odd = word.chars().skip(1).any(char::is_uppercase)
            && !word.chars().all(|c| !c.is_alphabetic() || c.is_uppercase());
        if !corrects || is_right || is_odd {
            return None;
        }
        let best = found.iter().find(|g| g.how != How::Longer)?;
        // The cheapest mistakes are letters next to each other, so a short word needs more to be wrong.
        let least = match (best.how, fold(word).len()) {
            (How::Same, _) => 0.0,
            (_, 1) => return None,
            (_, 2) => SURE * 2.0,
            _ => SURE,
        };
        (best.score - UNKNOWN > least && best.text != word).then(|| best.text.clone())
    }

    fn emoji_of(&self, word: &str) -> Option<Offer> {
        if !self.options.suggests_emoji {
            return None;
        }
        let found = byo_words::emoji_for(&self.emoji, word, 1);
        let text = (*found.first()?).to_owned();
        (!self.library.learned.is_never(&text)).then_some(Offer {
            text,
            kind: Kind::Emoji,
        })
    }

    /// What the app itself offers for this field
    fn hints_for(&self, word: &str, is_start: bool) -> Vec<Offer> {
        let Some(hints) = self.field().and_then(|f| {
            let own = f.made_as.as_ref().and_then(|id| self.hints.get(id));
            own.or_else(|| self.hints.get(&f.target))
        }) else {
            return Vec::new();
        };
        let key = fold(word);
        let fits = |text: &&String| match word.is_empty() {
            true => is_start,
            false => fold(text).starts_with(&key) && fold(text) != key,
        };
        let offer = |kind| {
            move |text: &String| Offer {
                text: text.clone(),
                kind,
            }
        };
        let phrases = hints.phrases.iter().filter(fits).map(offer(Kind::Phrase));
        let words = hints.words.iter().filter(fits).map(offer(Kind::Word));
        phrases.chain(words).take(OFFERED).collect()
    }

    // -- While typing -----------------------------------------------------------------

    /// Something is typed after a word, so it is finished: correct it if it is wrong, and learn it if it isn't.
    pub(super) fn before_sign(&mut self, text: &str) {
        let Some(first) = text.chars().next() else {
            return;
        };
        let is_part = first.is_alphabetic() || matches!(first, '\'' | '’');
        if is_part {
            // A word that was drawn is finished, so this begins another one.
            if std::mem::take(&mut self.word.is_whole) && first.is_alphabetic() {
                self.type_raw(&Sign::of(' '));
            }
            self.word.corrected = None;
            self.word.has_space = false;
            return;
        }
        let is_close = ".,?!:;)…».".contains(first);
        if std::mem::take(&mut self.word.has_space) && is_close {
            self.delete_back(1);
        } else if !first.is_whitespace() && !is_close {
            self.word.is_whole = false;
            return self.learn_word();
        }
        self.word.is_whole = false;
        let ends = first.is_whitespace() || is_close;
        let found = self.offers.iter().find(|o| o.kind == Kind::Correction);
        if let Some(new) = found.filter(|_| ends).map(|o| o.text.clone())
            && let Some((word, ..)) = self.around_word().filter(|w| !w.0.is_empty())
        {
            self.replace_word(&word, &new);
            self.word.corrected = Some((word, new, text.to_owned()));
        } else {
            self.word.corrected = None;
        }
        self.learn_word();
        self.word.declined = None;
    }

    /// Put another word there, as keys. What both begin with stays.
    fn replace_word(&mut self, old: &str, new: &str) {
        let same = old
            .chars()
            .zip(new.chars())
            .take_while(|(a, b)| a == b)
            .count();
        self.delete_back(old.chars().count() - same);
        let rest: String = new.chars().skip(same).collect();
        if !rest.is_empty() {
            self.type_raw(&Sign::of_text(&rest));
        }
    }

    /// Backspace right after a correction brings back what was typed. Returns whether it did.
    pub(super) fn take_back(&mut self) -> bool {
        let Some((old, new, end)) = self.word.corrected.take() else {
            return false;
        };
        let now = self.field().and_then(|f| f.before.as_deref());
        if !now.is_some_and(|b| b.ends_with(&format!("{new}{end}"))) {
            return false;
        }
        self.delete_back(end.chars().count());
        self.replace_word(&new, &old);
        self.word.declined = Some(old);
        self.word.touches.clear();
        self.update_words();
        true
    }

    fn learn_word(&mut self) {
        let is_wanted = self.options.learns && self.is_writing();
        let Some((word, before, is_start)) = self.around_word().filter(|_| is_wanted) else {
            return;
        };
        if fold(&word).is_empty() {
            return;
        }
        // At the start of a sentence, all words have a capital letter.
        let small = word.to_lowercase();
        let word = match is_start && self.library.has(&small) && !self.is_name(&word) {
            true => small,
            false => word,
        };
        self.library.learn(&before, &word, self.now);
    }

    /// It always has a capital letter, such as Monday.
    fn is_name(&self, word: &str) -> bool {
        let found = self.library.guess(
            &fold(word).into_iter().map(Touch::sure).collect::<Vec<_>>(),
            word,
            "",
            0,
        );
        let best = found.iter().find(|g| g.how == How::Same);
        best.is_some_and(|g| g.text.chars().next().is_some_and(char::is_uppercase))
    }

    /// Someone has chosen one of those above the keys.
    pub(super) fn pick(&mut self, index: usize) {
        if !self.nine.is_empty() {
            self.nine.chosen = index;
            self.commit_nine(" ");
            return;
        }
        let Some(offer) = self.offers.get(index).cloned() else {
            return;
        };
        let (word, ..) = self.around_word().unwrap_or_default();
        if self.word.is_whole && offer.kind != Kind::Emoji {
            // It is another one for what was drawn.
            self.replace_word(&word, &offer.text);
            return self.update_words();
        }
        self.replace_word(&word, &offer.text);
        if offer.kind == Kind::Typed {
            self.word.declined = Some(offer.text);
        }
        self.learn_word();
        self.type_raw(&Sign::of(' '));
        self.word.has_space = true;
        self.update_words();
    }

    /// Never offer it again, as someone has held it and said so.
    pub(super) fn never(&mut self, word: &str) {
        let mut all: Vec<&str> = self.never.lines().filter(|w| !w.is_empty()).collect();
        if !all.contains(&word) {
            all.push(word);
        }
        let all = all.join("\n");
        self.library.learned.forget_word(word);
        self.choose_setting("never", &all);
        self.update_words();
    }

    // -- Words that are drawn ------------------------------------------------------------

    pub(super) fn can_draw(&self) -> bool {
        let is_plain = self.page == Page::Letters && !self.has_few() && !self.board.is_large;
        self.options.can_swipe && is_plain && self.is_writing() && self.has_words()
    }

    /// A finger has drawn a word. Returns whether there is one like that.
    pub(super) fn draw_word(&mut self, path: &[(f64, f64)]) -> bool {
        let (before, last) = match self.around_word() {
            Some((word, _, _)) if !word.is_empty() => (word, true),
            Some((_, before, _)) => (before, false),
            None => return false,
        };
        let board = &self.board;
        let center = |letter| board.center_of(letter);
        let key = board.key_size();
        let found = self.library.guess_path(path, &center, key, &before);
        let Some(first) = found.first() else {
            return false;
        };
        let text = self
            .field()
            .and_then(|f| f.before.clone())
            .unwrap_or_default();
        let is_after = text.ends_with(|c: char| ".,?!:;)…»”".contains(c));
        if last {
            self.learn_word();
        }
        if last || is_after {
            self.type_raw(&Sign::of(' '));
        }
        let is_large = self.shift != Shift::Off;
        let all_large = self.shift == Shift::Locked;
        let shown = |text: &str| match all_large {
            true => text.to_uppercase(),
            false => in_case(text, "", is_large),
        };
        self.type_raw(&Sign::of_text(&shown(&first.text)));
        self.offers = found[1..]
            .iter()
            .take(self.offered())
            .map(|g| Offer {
                text: shown(&g.text),
                kind: Kind::Word,
            })
            .collect();
        self.word.touches.clear();
        self.word.is_whole = true;
        self.word.corrected = None;
        true
    }

    // -- A few keys ----------------------------------------------------------------------

    pub(super) fn push_nine(&mut self, letters: &str) {
        if self.nine.is_empty() {
            self.before_sign("a");
            self.nine.is_large = self.shift != Shift::Off;
        }
        let mut all = fold(letters);
        all.dedup();
        let all: String = all.into_iter().collect();
        self.nine.keys.push(Touch::any(&all));
        self.find_nine();
    }

    fn find_nine(&mut self) {
        let (_, before, _) = self.around_word().unwrap_or_default();
        let found = self.library.guess(&self.nine.keys, "", &before, 0);
        let length = self.nine.keys.len();
        // Those that are as long as what was typed come first, as one has to see that it is right.
        let (same, longer): (Vec<_>, Vec<_>) = found
            .into_iter()
            .partition(|g| fold(&g.text).len() == length);
        let all = same.into_iter().chain(longer).map(|g| g.text);
        let all: Vec<String> = all.map(|t| in_case(&t, "", self.nine.is_large)).collect();
        let has_same = all.first().is_some_and(|t| fold(t).len() == length);
        // Nothing is as long, so it is still the letters themselves.
        self.nine.found = if has_same { all } else { Vec::new() };
        self.nine.chosen = 0;
        self.show_nine();
    }

    /// It isn't in the text before it is finished.
    pub(super) fn show_nine(&mut self) {
        let text = self.nine.text();
        if let Some(field) = self.field() {
            let props = [val("text", text), val("seat", &*field.seat)];
            let target = field.target.clone();
            self.out.batch(|em| em.message("compose", &target, &props));
        }
        self.update_words();
        self.update_shift();
    }

    fn offer_nine(&mut self) {
        if self.nine.is_empty() {
            return;
        }
        let count = self.nine.found.len().max(1);
        let chosen = self.nine.chosen % count;
        let all = self.nine.found.iter().enumerate().take(self.offered());
        self.offers = all
            .map(|(i, text)| Offer {
                text: text.clone(),
                kind: if i == chosen {
                    Kind::Correction
                } else {
                    Kind::Word
                },
            })
            .collect();
    }

    pub(super) fn pop_nine(&mut self) {
        self.nine.keys.pop();
        if self.nine.is_empty() {
            self.nine = Nine::default();
            return self.show_nine();
        }
        self.find_nine();
    }

    /// The word is right, and something comes after it. Returns whether there was one.
    pub(super) fn commit_nine(&mut self, end: &str) -> bool {
        if self.nine.is_empty() {
            return false;
        }
        let word = std::mem::take(&mut self.nine).text();
        let text = format!("{word}{end}");
        if let Some(field) = self.field() {
            let props = [val("text", &*text), val("seat", &*field.seat)];
            let target = field.target.clone();
            self.out.batch(|em| em.message("text", &target, &props));
        }
        self.typed(&word);
        self.learn_word();
        self.typed(end);
        self.update_words();
        true
    }

    /// What isn't finished is text now.
    pub(super) fn finish_composing(&mut self) {
        self.commit_nine("");
    }
}

fn is_large(word: &str) -> bool {
    word.chars().next().is_some_and(char::is_uppercase)
}

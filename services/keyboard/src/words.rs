//! The words of the languages that someone writes in, and what they have typed before. Reading them takes a moment, so that
//! happens elsewhere.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use byo_kit::component::list::own_folder;
use byo_kit::{files, folders, spelling};
use byo_words::{Guess, Learned, Touch, Words};

/// What was learned is saved once nobody has typed for so long.
const SAVES_AFTER: Duration = Duration::from_secs(20);

/// How much less a word counts in a language that isn't on the keys now
const OTHER: f32 = 1.6;

/// Has someone read the words of a language, and say so with [`Library::loaded`].
pub type Loader = Box<dyn Fn(String)>;

pub struct Library {
    /// By their language, such as `en`. Those without words are `None`.
    all: HashMap<String, Option<Arc<Words>>>,
    /// What someone writes in, the one on the keys first
    wanted: Vec<String>,
    load: Loader,
    pub learned: Learned,
    file: Option<PathBuf>,
    saves_at: Option<Instant>,
}

/// The emoji of `byo-characters`, as lines that [`byo_words::emoji_for`] reads
pub fn emoji() -> String {
    let data = include_str!("../../characters/data/emoji.txt");
    let line = |line: &str| {
        let mut parts = line.split('\t');
        let (emoji, _, _) = (parts.next()?, parts.next()?, parts.next()?);
        let (name, more) = (parts.next()?, parts.next().unwrap_or_default());
        let all = format!("{emoji}\t{name} {}\n", more.replace('|', " "));
        Some(all)
    };
    data.lines().filter_map(line).collect()
}

/// The language of a layout: that of `en-gb+dvorak` is `en-gb`.
pub fn language_of(layout: &str) -> &str {
    layout.split('+').next().unwrap_or(layout)
}

/// The names that a language can have, the best first
fn names(language: &str) -> Vec<String> {
    let exact = match language {
        "en" => "en_US",
        "en-gb" => "en_GB",
        "pt" => "pt_PT",
        "sr-latn" => "sr-Latn",
        "es-419" => "es_MX",
        "bg-phonetic" => "bg",
        other => other,
    };
    let exact = match exact.split_once('-') {
        Some((a, b)) if b.len() == 2 => format!("{a}_{}", b.to_uppercase()),
        _ => exact.to_owned(),
    };
    let short = language.split('-').next().unwrap_or(language).to_owned();
    vec![exact, short]
}

/// Where the lists are that the settings can download, see `services/components/scripts/words.sh`
pub fn folder() -> PathBuf {
    own_folder().join("words")
}

/// How common the words of a language are. People can also have files of their own, with a word and a number in each line.
fn counts(language: &str, names: &[String]) -> Option<String> {
    let own = folders::data().join("byo-os/words");
    let own = names.iter().find_map(|name| {
        let path = own.join(format!("{name}.txt"));
        std::fs::read_to_string(path).ok()
    });
    own.or_else(|| {
        let name = match language.split('-').next()? {
            "no" => "nb",
            "hr" | "bs" => "sh",
            "sr" if language == "sr-latn" => "sh",
            short => short,
        };
        let file = std::fs::read(folder().join(format!("small_{name}.msgpack.gz"))).ok()?;
        byo_words::packed::unpack(&file)
    })
}

/// Read the words of a language: how common they are, and those of the dictionary for spelling. Each of them is enough.
pub fn read(language: &str) -> Option<Words> {
    let names = names(language);
    let counts = counts(language, &names);
    let dictionary = spelling::files_of(&names);
    let dictionary = dictionary.map(|(aff, dic)| byo_words::expand(&aff, &dic));
    if counts.is_none() && dictionary.is_none() {
        return None;
    }
    let words = Words::new(&counts.unwrap_or_default(), &dictionary.unwrap_or_default());
    (!words.is_empty()).then_some(words)
}

impl Library {
    pub fn new(load: Loader, file: Option<PathBuf>) -> Self {
        let learned = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok());
        Self {
            all: HashMap::new(),
            wanted: Vec::new(),
            load,
            learned: learned.map(|t| Learned::read(&t)).unwrap_or_default(),
            file,
            saves_at: None,
        }
    }

    /// Where what someone types is kept
    pub fn usual_file() -> PathBuf {
        folders::state().join("byo-os/keyboard/learned.txt")
    }

    /// Have the words of these languages, and only them.
    pub fn want(&mut self, wanted: Vec<String>) {
        if self.wanted == wanted {
            return;
        }
        self.all.retain(|name, _| wanted.contains(name));
        for name in &wanted {
            if !self.all.contains_key(name) {
                self.all.insert(name.clone(), None);
                (self.load)(name.clone());
            }
        }
        self.wanted = wanted;
    }

    /// Look again, as a dictionary was installed or removed.
    pub fn reload(&mut self) {
        let wanted = std::mem::take(&mut self.wanted);
        self.all.clear();
        self.want(wanted);
    }

    pub fn loaded(&mut self, language: &str, words: Option<Words>) {
        if let Some(known) = self.all.get_mut(language) {
            *known = words.map(Arc::new);
        }
    }

    fn known(&self) -> impl Iterator<Item = (f32, &Words)> {
        let all = self.wanted.iter().enumerate();
        all.filter_map(|(i, name)| {
            let words = self.all.get(name)?.as_deref()?;
            Some((if i == 0 { 0.0 } else { OTHER }, words))
        })
    }

    pub fn is_empty(&self) -> bool {
        self.known().next().is_none()
    }

    /// It is a word of one of the languages, or one that someone has typed often.
    pub fn has(&self, word: &str) -> bool {
        self.known().any(|(_, words)| words.has(word)) || self.learned.knows(word)
    }

    /// How common a word is, as in the scores of guesses
    pub fn common(&self, word: &str) -> Option<f32> {
        let all = self.known();
        let all = all.filter_map(|(less, words)| Some(words.common(word)? - less));
        all.max_by(f32::total_cmp)
    }

    /// All languages together, without what someone doesn't want to see
    fn merge(&self, before: &str, count: usize, of: impl Fn(&Words) -> Vec<Guess>) -> Vec<Guess> {
        let mut all: Vec<Guess> = Vec::new();
        for (less, words) in self.known() {
            for mut guess in of(words) {
                guess.score += self.learned.bonus(before, &guess.text) - less;
                match all.iter_mut().find(|g| g.text == guess.text) {
                    Some(old) if old.score >= guess.score => {}
                    Some(old) => *old = guess,
                    None => all.push(guess),
                }
            }
        }
        all.retain(|g| !self.learned.is_never(&g.text));
        all.sort_by(|a, b| b.score.total_cmp(&a.score));
        all.truncate(count);
        all
    }

    pub fn guess(
        &self,
        touches: &[Touch],
        typed: &str,
        before: &str,
        mistakes: usize,
    ) -> Vec<Guess> {
        self.merge(before, 12, |w| w.guess(touches, typed, mistakes, 12))
    }

    pub fn guess_path(
        &self,
        path: &[(f64, f64)],
        center: &dyn Fn(char) -> Option<(f64, f64)>,
        key: f64,
        before: &str,
    ) -> Vec<Guess> {
        self.merge(before, 6, |w| w.guess_path(path, center, key, 6))
    }

    /// How likely each letter is after those before it
    pub fn next_letters(&self, before: &str) -> HashMap<char, f64> {
        let mut all: HashMap<char, f64> = HashMap::new();
        for (less, words) in self.known() {
            let share = if less > 0.0 { 0.4 } else { 1.0 };
            for (letter, likely) in words.next_letters(before) {
                let known = all.entry(letter).or_default();
                *known = known.max(likely * share);
            }
        }
        all
    }

    /// Someone has typed a word, which wasn't in a password or so.
    pub fn learn(&mut self, before: &str, word: &str, now: Instant) {
        self.learned.see(before, word);
        self.saves_at = Some(now + SAVES_AFTER);
    }

    pub fn next(&self) -> Option<Instant> {
        self.saves_at
    }

    pub fn save(&mut self) {
        self.saves_at = None;
        let Some(file) = self.file.as_ref().filter(|_| self.learned.has_changed) else {
            return;
        };
        if let Err(e) = files::store(file, self.learned.write().as_bytes()) {
            tracing::warn!("can't save what was learned: {e}");
        }
        self.learned.has_changed = false;
    }

    pub fn forget_all(&mut self) {
        self.learned = Learned::default();
        self.learned.has_changed = true;
        self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_for_words() {
        let emoji = emoji();
        assert_eq!(byo_words::emoji_for(&emoji, "pizza", 1), ["🍕"]);
        assert_eq!(byo_words::emoji_for(&emoji, "cat", 1), ["🐱"]);
    }

    #[test]
    fn names_of_files() {
        assert_eq!(names("en"), ["en_US", "en"]);
        assert_eq!(names("de-ch"), ["de_CH", "de"]);
        assert_eq!(names("pt-br"), ["pt_BR", "pt"]);
        assert_eq!(names("sr-latn"), ["sr-Latn", "sr"]);
        assert_eq!(language_of("fr+dvorak"), "fr");
    }
}

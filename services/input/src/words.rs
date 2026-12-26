//! What the engines need from a dictionary. The real ones are in `byo-conversion`, and those for tests have a few
//! words.

use std::path::Path;
use std::rc::Rc;

use byo_conversion::{Fuzzy, Variant};

/// Something that a reading can become
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Candidate {
    pub text: String,
    /// How many characters of the reading it is for, from its start
    pub length: usize,
    pub note: Option<String>,
}

/// A part of a sentence
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Segment {
    pub reading: String,
    pub text: String,
}

pub trait Japanese {
    /// The first segments are as long as `lengths` say, in characters. The others are up to it.
    fn convert(&self, reading: &str, lengths: &[usize]) -> Vec<Segment>;
    fn candidates(&self, segments: &[Segment], index: usize) -> Vec<Candidate>;
    fn predict(&self, reading: &str, limit: usize) -> Vec<Candidate>;
    fn learn(&self, segments: &[Segment]);
}

pub trait Chinese {
    /// The syllables of what was typed
    fn split(&self, typed: &str) -> Vec<String>;
    fn candidates(&self, typed: &str, limit: usize) -> Vec<Candidate>;
    fn learn(&self, typed: &str, text: &str);
}

pub type JapaneseWords = Rc<dyn Japanese + Send>;
pub type ChineseWords = Rc<dyn Chinese + Send>;

/// The dictionaries that are there
#[derive(Clone, Default)]
pub struct Words {
    pub japanese: Option<JapaneseWords>,
    pub simplified: Option<ChineseWords>,
    pub traditional: Option<ChineseWords>,
}

impl From<byo_conversion::Candidate> for Candidate {
    fn from(candidate: byo_conversion::Candidate) -> Self {
        Self {
            text: candidate.text,
            length: candidate.length,
            note: candidate.note,
        }
    }
}

impl From<byo_conversion::Segment> for Segment {
    fn from(segment: byo_conversion::Segment) -> Self {
        Self {
            reading: segment.reading,
            text: segment.text,
        }
    }
}

fn to_theirs(segments: &[Segment]) -> Vec<byo_conversion::Segment> {
    let segments = segments.iter().map(|s| byo_conversion::Segment {
        reading: s.reading.clone(),
        text: s.text.clone(),
    });
    segments.collect()
}

fn to_ours<A: Into<B>, B>(all: Vec<A>) -> Vec<B> {
    all.into_iter().map(Into::into).collect()
}

impl Japanese for byo_conversion::Japanese {
    fn convert(&self, reading: &str, lengths: &[usize]) -> Vec<Segment> {
        to_ours(self.convert_with(reading, lengths))
    }

    fn candidates(&self, segments: &[Segment], index: usize) -> Vec<Candidate> {
        to_ours(self.candidates(&to_theirs(segments), index))
    }

    fn predict(&self, reading: &str, limit: usize) -> Vec<Candidate> {
        to_ours(self.predict(reading, limit))
    }

    fn learn(&self, segments: &[Segment]) {
        self.learn(&to_theirs(segments));
    }
}

impl Chinese for byo_conversion::Chinese {
    fn split(&self, typed: &str) -> Vec<String> {
        self.split(typed)
    }

    fn candidates(&self, typed: &str, limit: usize) -> Vec<Candidate> {
        to_ours(self.candidates(typed, limit))
    }

    fn learn(&self, typed: &str, text: &str) {
        self.learn(typed, text);
    }
}

/// Dictionaries that were opened in another thread. They are only shared once they are here.
#[derive(Default)]
pub struct Opened {
    japanese: Option<byo_conversion::Japanese>,
    simplified: Option<byo_conversion::Chinese>,
    traditional: Option<byo_conversion::Chinese>,
}

impl Opened {
    /// Those that are in `folder`. What was chosen is in `learned`.
    pub fn from_folder(folder: &Path, learned: &Path, is_fuzzy: bool) -> Self {
        fn check<T>(found: std::io::Result<T>) -> Option<T> {
            found
                .inspect_err(|e| {
                    if e.kind() != std::io::ErrorKind::NotFound {
                        tracing::warn!("can't open a dictionary: {e}");
                    }
                })
                .ok()
        }
        let fuzzy = Fuzzy {
            retroflex: is_fuzzy,
            nasal: is_fuzzy,
            ..Fuzzy::default()
        };
        let chinese = |variant| {
            let found = check(byo_conversion::Chinese::open(folder, variant));
            found.map(|c| c.with_history(learned).with_fuzzy(fuzzy))
        };
        let japanese = check(byo_conversion::Japanese::open(folder));
        Self {
            japanese: japanese.map(|j| j.with_history(learned)),
            simplified: chinese(Variant::Simplified),
            traditional: chinese(Variant::Traditional),
        }
    }

    pub fn into_words(self) -> Words {
        fn chinese(words: byo_conversion::Chinese) -> ChineseWords {
            Rc::new(words)
        }
        Words {
            japanese: self.japanese.map(|words| Rc::new(words) as JapaneseWords),
            simplified: self.simplified.map(chinese),
            traditional: self.traditional.map(chinese),
        }
    }
}

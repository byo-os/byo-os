//! Turns kana into kanji, and pinyin or zhuyin into hanzi. This knows nothing about the protocol: `services/input` uses it
//! for input methods.
//!
//! The dictionaries aren't part of it. `fetch.sh` gets them, see `CONVERSION.md`.

pub mod chinese;
mod history;
pub mod japanese;
pub mod kana;
mod keys;
mod table;
pub mod zhuyin;

pub use chinese::{Chinese, Fuzzy, Variant};
pub use japanese::Japanese;

/// What `byo-conversion-build` needs to write files that can be read here.
#[doc(hidden)]
pub mod format {
    pub use crate::keys::write_keys;
    pub use crate::table::{Writer, pack};
}

/// Something that can be typed for what was entered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub text: String,
    /// How many characters of what was entered it covers
    pub length: usize,
    /// What kind it is, or what it means, to be shown next to it
    pub note: Option<String>,
}

/// One part of a converted sentence
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub reading: String,
    pub text: String,
}

//! Drops: files that a browser can get, or send us, without a program of ours. See “With a link” in `../TRANSFER.md`.
//!
//! Everything in one is encrypted with a key that is only in the part of the link after the `#`, which browsers don't send.
//! So whoever keeps it, such as `byo-devices-server`, has nothing but parts that say nothing.

pub mod answer;
pub mod cipher;
pub mod http;
pub mod store;

use serde::{Deserialize, Serialize};

/// How much of a file is in one part. It is the same as a chunk of `byo-transfer`.
pub const PART: u64 = 4 * 1024 * 1024;
/// How long a part is once it is sealed
pub const SEALED: usize = PART as usize + cipher::MORE;
/// How many parts there can be, with the list
pub const MOST_PARTS: u32 = 250_000;
/// How many files there can be in a list
pub const MOST_FILES: usize = 20_000;

/// What is in a drop. Sealed, it is part 0, and the files are in those after it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct List {
    /// Who it is from, as they say themselves
    #[serde(skip_serializing_if = "String::is_empty")]
    pub from: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub files: Vec<File>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct File {
    /// The folders that it is in, and its name
    pub path: Vec<String>,
    pub size: u64,
    /// Its first part. An empty file has none.
    pub first: u32,
}

/// How many parts a file has
pub fn parts_of(size: u64) -> u32 {
    size.div_ceil(PART).try_into().unwrap_or(u32::MAX)
}

impl List {
    /// How many parts there are in all, or nothing if this can't be the list of a drop
    pub fn parts(&self) -> Option<u32> {
        let mut next = 1_u32;
        for file in &self.files {
            if file.size > 0 && file.first != next {
                return None;
            }
            next = next.checked_add(parts_of(file.size))?;
        }
        (self.files.len() <= MOST_FILES && next <= MOST_PARTS).then_some(next)
    }

    /// Say where each file is.
    pub fn number(&mut self) -> Option<u32> {
        let mut next = 1_u32;
        for file in &mut self.files {
            file.first = next;
            next = next.checked_add(parts_of(file.size))?;
        }
        self.parts()
    }

    pub fn bytes(&self) -> u64 {
        self.files
            .iter()
            .fold(0, |sum, f| sum.saturating_add(f.size))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_of_parts() {
        let file = |size| File {
            path: vec!["a".into()],
            size,
            first: 0,
        };
        let mut list = List {
            files: vec![file(1), file(0), file(PART + 1), file(PART)],
            ..List::default()
        };
        assert_eq!(list.parts(), None);
        assert_eq!(list.number(), Some(5));
        let first: Vec<u32> = list.files.iter().map(|f| f.first).collect();
        assert_eq!(first, [1, 2, 2, 4]);
        // Two files can't have the same part.
        list.files[2].first = 1;
        assert_eq!(list.parts(), None);
        list.files[2] = file(u64::MAX);
        assert_eq!(list.number(), None);
    }
}

//! Sending files, texts and links to other devices, and getting them. See “Sending” in `TRANSFER.md`.
//!
//! The sender opens a stream for its offer. Everything after that is about what *is* there, so it can end anywhere, and
//! begins again with the same offer.

mod flight;
pub mod incoming;
pub mod list;
pub mod near;
pub mod outgoing;
#[cfg(test)]
pub mod tests;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::outside::LARGEST;

/// What is sent and checked as one. If the connection is cut, only what hasn’t arrived as a whole has to come again.
pub const CHUNK: u64 = 1024 * 1024;
/// How many streams have files in them at once, at most
pub const STREAMS: usize = 4;
/// So long, an offer and what is there of it are kept.
pub const KEPT: Duration = Duration::from_secs(7 * 86400);

/// Limits of what an offer can be about
pub const MOST_ITEMS: u64 = 1_000_000;
pub const DEEPEST: usize = 64;
pub const LONGEST_TEXT: usize = 1024 * 1024;
pub const LONGEST_URL: usize = 8 * 1024;
/// How many names an offer has in it, so that people see what it is about
pub const TOP: usize = 100;

/// How much of a list is in one message
pub const PAGE: usize = 1000;
/// The same for checksums, or parts of files
pub const HASHES: usize = 10_000;

/// Instead of the number of a file: there is no more to come in this stream.
pub const END: u32 = u32::MAX;
/// The answer to each part, and to the end once all is on the disk
pub const ARRIVED: u8 = 1;

pub type Hash = [u8; 32];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Offer {
    pub id: String,
    /// How many files and folders there are in all
    pub items: u64,
    pub bytes: u64,
    pub top: Vec<Top>,
    pub note: String,
    pub text: Option<String>,
    pub url: Option<String>,
    /// What a program of the sender has these files for, such as `<message>/<n>`. That program is also there, and shows them.
    #[serde(rename = "for", skip_serializing_if = "String::is_empty")]
    pub about: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Top {
    pub name: String,
    pub folder: bool,
}

impl Offer {
    /// Whether it can be from us at all
    pub fn is_possible(&self) -> bool {
        let text = self.text.as_ref().map_or(0, String::len);
        let url = self.url.as_ref().map_or(0, String::len);
        crate::door::is_id(&self.id)
            && self.items <= MOST_ITEMS
            && self.bytes <= LARGEST
            && self.top.len() <= TOP
            && self.top.len() as u64 <= self.items
            && (self.items > 0) != self.top.is_empty()
            && (self.items > 0 || text > 0 || url > 0)
            && text <= LONGEST_TEXT
            && url <= LONGEST_URL
            && self.note.len() <= LONGEST_URL
            && (self.about.is_empty() || (is_about(&self.about) && self.items > 0))
    }

    /// Files can change until they are sent, but nobody has agreed to much more than what was offered.
    pub fn most_bytes(&self) -> u64 {
        self.bytes + (self.bytes / 10).max(16 << 20)
    }

    pub fn most_items(&self) -> u64 {
        self.items + self.items / 10 + 100
    }
}

/// Whether files can be for something that is called like that
pub fn is_about(text: &str) -> bool {
    let is_fine = |b: u8| b.is_ascii_alphanumeric() || b"-_./:".contains(&b);
    (1..=200).contains(&text.len()) && text.bytes().all(is_fine)
}

/// One file or folder
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    /// What it is called in this connection
    pub n: u32,
    /// The folders that it is in, and its name
    pub path: Vec<String>,
    pub size: u64,
    /// In seconds since 1970
    pub modified: u64,
    /// Another one means that the file has changed.
    pub stamp: String,
    #[serde(skip_serializing_if = "is_false")]
    pub folder: bool,
    /// It is a program.
    #[serde(skip_serializing_if = "is_false")]
    pub run: bool,
}

fn is_false(value: &bool) -> bool {
    !value
}

/// What is there already. All else has to be sent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Have {
    /// All of these files, from the first to the last
    Whole(u32, u32),
    /// Parts of a file, each from the first to the last
    Parts(u32, Vec<(u32, u32)>),
    /// Of a file that has changed since. The sender says which of these are still right.
    Old(u32, Vec<(u32, String)>),
}

/// How it is with an offer, on the other side
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Answer {
    /// Someone has to accept it.
    Waiting,
    Accepted,
    Paused,
    /// Also if someone has stopped it later
    Refused,
    /// All of it is there.
    Finished,
    /// There isn't enough space.
    Full,
    /// Something is wrong there, such as with the disk.
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Say {
    // From the sender
    Offer(Offer),
    /// This stream has files of an offer in it, see [`write_part`].
    Data(String),
    /// Nobody wants to send it any more.
    Withdraw(String),
    /// Before the offer to someone nearby, see [`near`]: a promise, and then the secret that it was about
    Promise(String),
    Reveal(String),
    /// A part of the list. It is a new one with `fresh`, and otherwise about files that have changed.
    Files {
        #[serde(default)]
        fresh: bool,
        files: Vec<Entry>,
    },
    /// That was the list.
    Listed,
    /// These parts of a file that has changed are the same as before.
    Same(u32, Vec<(u32, u32)>),
    /// These files don't come.
    LeftOut(Vec<u32>),
    Done,

    // From the receiver
    /// Its own secret, after the promise
    Secret(String),
    Answer(Answer),
    Have(Vec<Have>),
    /// That was all that is there.
    Ready,
    /// Something isn't there although all is `Done`.
    Missing,
}

/// How many chunks a file has. An empty one has one, too, so that it is made.
pub fn chunks_of(size: u64) -> u32 {
    size.div_ceil(CHUNK).max(1).try_into().unwrap_or(u32::MAX)
}

/// How long a chunk is
pub fn length_of(size: u64, chunk: u32) -> usize {
    size.saturating_sub(u64::from(chunk) * CHUNK).min(CHUNK) as usize
}

/// Numbers that are next to each other, as pairs of the first and last one
pub fn ranges(numbers: impl IntoIterator<Item = u32>) -> Vec<(u32, u32)> {
    let mut all: Vec<(u32, u32)> = Vec::new();
    for number in numbers {
        match all.last_mut() {
            Some((_, last)) if last.checked_add(1) == Some(number) => *last = number,
            _ => all.push((number, number)),
        }
    }
    all
}

pub fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |s| s.as_secs())
}

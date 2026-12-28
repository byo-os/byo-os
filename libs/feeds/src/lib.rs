//! Feeds of websites and podcasts: RSS, RDF, Atom and JSON Feed. See FEEDS.md.
//!
//! ```ignore
//! let ask = Ask::new("byo-reader/1");
//! match fetch::find(&Curl, "example.org", &ask)? {
//!     Found::Feed(news) => …
//!     Found::Links(links) => …  // People choose one.
//! }
//! // Later on, with what the server said the last time
//! match fetch::get(&Curl, &news.url, &news.known, &ask)? {
//!     Answer::Same => {}
//!     Answer::New(news) => …
//! }
//! ```
//!
//! Feeds are often broken, so this takes what it can understand, up to the limits below. All of it is only data: titles are
//! plain text, and what is HTML says so. Addresses are whole ones, with `https`, or `http` if that is what the feed says.

pub mod address;
pub mod chapters;
pub mod dates;
pub mod entities;
pub mod fetch;
pub mod find;
pub mod markup;
pub mod opml;
pub mod transcript;

mod json;
mod media;
mod parse;

#[cfg(test)]
mod tests;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

pub use chapters::Chapter;
pub use fetch::{Answer, Ask, Found, Known, News, Problem};
pub use find::Link;
pub use opml::Outline;
pub use parse::parse;

/// More items aren't read. The first ones are the newest in almost all feeds.
pub const MOST_ITEMS: usize = 10_000;
/// How many bytes a title or name can have
pub const LONGEST_LINE: usize = 2_000;
/// How many bytes there can be in the content of one item
pub const LONGEST_TEXT: usize = 2 << 20;
/// How many of each there can be in one item, such as enclosures and people
pub const MOST_PARTS: usize = 100;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Feed {
    pub title: String,
    /// Plain text
    pub description: String,
    /// The website
    pub home: String,
    /// Where the feed says that it is itself
    pub address: String,
    /// It has moved there for good (`itunes:new-feed-url`).
    pub moved: Option<String>,
    /// A small picture, square
    pub icon: Option<String>,
    /// A large one, such as the cover of a podcast
    pub image: Option<String>,
    pub author: String,
    /// Such as `en-us`
    pub language: String,
    /// `Technology`, or `Society & Culture/Documentary` for those of iTunes
    pub categories: Vec<String>,
    pub is_explicit: bool,
    /// `itunes:type` is `serial`: people should begin with the oldest one.
    pub is_serial: bool,
    /// `podcast:guid`, which stays the same if it moves
    pub guid: String,
    /// `podcast:medium`, such as `podcast`, `music` or `audiobook`
    pub medium: String,
    pub people: Vec<Person>,
    pub funding: Vec<Funding>,
    /// How many minutes one should wait before asking again, if it says so
    pub wait: Option<u32>,
    /// There are older items at this address (`rel="next"` or `next_url`).
    pub next: Option<String>,
    /// It has at least one item with sound or video.
    pub is_podcast: bool,
    pub items: Vec<Item>,
}

/// An article or episode
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    /// Stays the same if the item changes, and is only once in the feed. It is never empty.
    pub id: String,
    /// Plain text, which can be empty
    pub title: String,
    /// The page of it, or an empty string
    pub url: String,
    pub author: String,
    pub published: Option<Timestamp>,
    pub updated: Option<Timestamp>,
    /// What there is of it in short, as HTML
    pub summary: String,
    /// All of it, as HTML, if the feed has that
    pub content: String,
    pub image: Option<String>,
    pub categories: Vec<String>,
    /// Sound, videos and other files. The first one of a podcast is the one to play.
    pub enclosures: Vec<Enclosure>,
    /// In seconds
    pub duration: Option<u32>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub kind: Episode,
    pub is_explicit: bool,
    /// Where the chapters are (`podcast:chapters`). [`chapters::parse`] reads that.
    pub chapters_at: Option<String>,
    /// Those that are in the feed itself (`psc:chapters`)
    pub chapters: Vec<Chapter>,
    pub transcripts: Vec<Transcript>,
    pub people: Vec<Person>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Episode {
    #[default]
    Full,
    Trailer,
    Bonus,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Enclosure {
    pub url: String,
    /// In lower case, such as `audio/mpeg`. If the feed doesn't say it, it is guessed from the address, or empty.
    pub mime: String,
    /// In bytes, if the feed says so, which is often wrong
    pub size: Option<u64>,
    pub title: String,
}

impl Enclosure {
    pub fn is_audio(&self) -> bool {
        self.mime.starts_with("audio/")
    }

    pub fn is_video(&self) -> bool {
        self.mime.starts_with("video/")
    }

    pub fn is_image(&self) -> bool {
        self.mime.starts_with("image/")
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Person {
    pub name: String,
    /// In lower case, such as `host` or `guest`
    pub role: String,
    pub image: Option<String>,
    pub url: Option<String>,
}

/// Where people can give money
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Funding {
    pub url: String,
    pub text: String,
}

/// Where the text of an episode is. [`transcript::parse`] reads it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Transcript {
    pub url: String,
    /// `text/vtt`, `application/x-subrip`, `application/json`, `text/html` or `text/plain`
    pub mime: String,
    pub language: String,
    /// It has times for being shown along with the sound (`rel="captions"`).
    pub is_captions: bool,
}

impl Item {
    /// The content, or else the summary, as HTML
    pub fn html(&self) -> &str {
        match self.content.is_empty() {
            true => &self.summary,
            false => &self.content,
        }
    }

    /// What it is about in one line of plain text, up to `most` characters
    pub fn excerpt(&self, most: usize) -> String {
        let from = if self.summary.is_empty() {
            &self.content
        } else {
            &self.summary
        };
        markup::excerpt(from, most)
    }

    /// The first file with sound or video
    pub fn media(&self) -> Option<&Enclosure> {
        self.enclosures
            .iter()
            .find(|e| e.is_audio() || e.is_video())
    }

    /// When it is from
    pub fn time(&self) -> Option<Timestamp> {
        self.published.or(self.updated)
    }

    /// The best transcript to show along with the sound, or else one to read
    pub fn transcript(&self) -> Option<&Transcript> {
        let rank = |t: &&Transcript| match t.mime.as_str() {
            "text/vtt" => 0,
            "application/x-subrip" => 1,
            "application/json" => 2,
            "text/html" => 3,
            _ => 4,
        };
        self.transcripts.iter().min_by_key(rank)
    }
}

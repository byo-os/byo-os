//! Folders of others in Files, without a copy of them here. See “Open From Afar” in `FOLDERS.md`.

pub mod client;
pub mod notices;
pub mod server;
pub mod used;

use serde::{Deserialize, Serialize};

use crate::config::May;

/// The first message of a stream says what it is for.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Want {
    /// All after it is SFTP.
    Files,
    /// All after it are [`Shown`] in one direction and [`News`] in the other.
    News,
}

/// Folders of the other side that someone looks at, such as `/Photos/2026`
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Shown(pub Vec<String>);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum News {
    /// All that someone may open, at first and whenever it is something else
    Shares(Vec<Shared>),
    /// Something is different in these folders.
    Changed(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shared {
    pub id: String,
    pub name: String,
    pub may: May,
    /// It can also be kept on the other device.
    #[serde(default)]
    pub keep: bool,
}

/// So many folders can be looked at in one stream.
pub const MOST_SHOWN: usize = 64;

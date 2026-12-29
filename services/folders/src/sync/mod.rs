//! Folders that are kept on this device, too, and synchronized with where they are from. Syncthing does that. We decide what it
//! synchronizes with whom, and carry its connections, so it never uses the network itself. See “Keep on This Device” in
//! `FOLDERS.md`.

pub mod config_xml;
pub mod ignores;
pub mod model;
pub mod plan;
pub mod process;
pub mod rest;
#[cfg(test)]
mod tests;
pub mod tunnel;

use serde::{Deserialize, Serialize};

/// There are several Syncthings, so that a mistake in one of them doesn't give folders to the wrong people. A folder is
/// only in one of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Which {
    /// Folders that only one's own devices have
    Own,
    /// All that someone else has, too
    Others,
    /// Encrypted copies for others
    Store,
}

impl Which {
    pub const ALL: [Self; 3] = [Self::Own, Self::Others, Self::Store];

    pub fn word(self) -> &'static str {
        match self {
            Self::Own => "own",
            Self::Others => "others",
            Self::Store => "store",
        }
    }
}

/// The first message of a stream of the services `sync` and `sync-store`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum First {
    /// What each side has, which is all that they have to agree on. There is no answer; the other side says its own.
    Hello(Hello),
    /// All after it is a connection of this Syncthing.
    Tunnel(Which),
    /// Whether there is room for an encrypted copy. The answer is a [`crate::store::Answer`].
    Store(crate::store::Wish),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hello {
    /// The IDs of its Syncthings
    pub own: Option<String>,
    pub others: Option<String>,
    /// The folders that it synchronizes and that the other side has to do with
    pub folders: Vec<About>,
    /// The other side hasn't said hello yet, or was forgotten in a restart.
    pub asks: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct About {
    pub id: String,
    pub which: Which,
}

impl Hello {
    pub fn id(&self, which: Which) -> Option<&str> {
        match which {
            Which::Own => self.own.as_deref(),
            Which::Others => self.others.as_deref(),
            Which::Store => None,
        }
    }

    /// Without anything that can't be
    pub fn checked(mut self) -> Self {
        self.own = self.own.filter(|id| is_syncthing_id(id));
        self.others = self.others.filter(|id| is_syncthing_id(id));
        self.folders.truncate(1000);
        self.folders.retain(|f| byo_transfer::door::is_id(&f.id));
        self
    }
}

/// Eight groups of seven letters and digits
pub fn is_syncthing_id(id: &str) -> bool {
    let is_group = |g: &str| {
        let is_fine = |b: u8| b.is_ascii_uppercase() || (b'2'..=b'7').contains(&b);
        g.len() == 7 && g.bytes().all(is_fine)
    };
    id.split('-').count() == 8 && id.split('-').all(is_group)
}

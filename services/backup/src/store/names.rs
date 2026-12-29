//! What there can be in a repository. All else that a client asks for doesn't exist, so what it says is never a path.

use super::hex;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Data,
    Index,
    Keys,
    Locks,
    Snapshots,
}

impl Kind {
    pub const ALL: [Self; 5] = [
        Self::Data,
        Self::Index,
        Self::Keys,
        Self::Locks,
        Self::Snapshots,
    ];

    pub fn folder(self) -> &'static str {
        match self {
            Self::Data => "data",
            Self::Index => "index",
            Self::Keys => "keys",
            Self::Locks => "locks",
            Self::Snapshots => "snapshots",
        }
    }

    pub fn read(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.folder() == text)
    }
}

/// The SHA-256 of what is in a file, which is what it is called
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Name(String);

impl Name {
    pub fn read(text: &str) -> Option<Self> {
        let is_digit = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
        (text.len() == 64 && text.bytes().all(is_digit)).then(|| Self(text.to_owned()))
    }

    pub fn of(hash: &[u8; 32]) -> Self {
        Self(hex(hash))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The first two digits, which is the folder that a pack is in
    pub fn start(&self) -> &str {
        self.0.get(..2).unwrap_or_default()
    }

    /// The same as a number
    pub fn first(&self) -> u32 {
        u32::from_str_radix(self.start(), 16).unwrap_or(0)
    }
}

/// What the path of a request means
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Root,
    Config,
    List(Kind),
    File(Kind, Name),
}

impl Place {
    pub fn read(path: &str) -> Option<Self> {
        let path = path.strip_prefix('/')?;
        match path {
            "" => return Some(Self::Root),
            "config" => return Some(Self::Config),
            _ => {}
        }
        let (kind, name) = path.split_once('/')?;
        let kind = Kind::read(kind)?;
        match name {
            "" => Some(Self::List(kind)),
            name => Some(Self::File(kind, Name::read(name)?)),
        }
    }
}

//! What a device and a server say to each other: one stream for each question, with one frame there and one back. A frame is
//! a length (`u32`, big endian) and JSON. `byo-devices` has this file, too.

use std::net::SocketAddr;

use byo_link::{AccountId, BoxId, TransportId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const ALPN: &[u8] = b"byo-server/1";

/// How long a frame can be. The log of an account with many devices has several MB, as signatures are long.
pub const LONGEST: usize = 24 << 20;
/// How long the log of an account can be, and one message
pub const LOG: usize = 16 << 20;
pub const MESSAGE: usize = 4 << 20;
/// How long a set of one-time keys can be, and a sealed piece of a recovery key
pub const KEYS: usize = 1 << 20;
pub const PIECE: usize = 16 << 10;
/// How long one can wait for new messages, in seconds
pub const WAIT: u32 = 240;

/// How many days someone who gets back in may have to wait, and how long it is if nobody has chosen
pub const WAITS: [u8; 5] = [0, 1, 3, 7, 14];
pub const USUAL_WAIT: u8 = 3;

/// Where to ask what a server is. The answer is an [`About`].
pub const ABOUT: &str = "/.well-known/byo-devices";

/// The kind of link in the answer of WebFinger, and the property of it that has the ID of the account
pub const REL: &str = "https://byo.org/ns/device-account";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct About {
    pub key: TransportId,
    pub relay: String,
    /// New accounts need an invitation.
    #[serde(default)]
    pub is_invited: bool,
}

/// How to reach a server
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub key: TransportId,
    pub relay: Option<String>,
    pub addresses: Vec<SocketAddr>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Request {
    /// Keep the log of our account. It only gets longer. `ticket` is for servers that don't take everyone.
    Put {
        #[serde(with = "text")]
        log: Vec<u8>,
        #[serde(default)]
        ticket: String,
    },
    /// The log of anyone
    Log {
        account: AccountId,
    },
    /// The log of the account whose recovery key has this one for sealing
    Recover {
        key: BoxId,
    },
    /// Have this name, such as `ana`. Nothing gives it back.
    Name {
        name: String,
    },
    /// The keys of devices of others that may use the relay and get one-time keys of ours, instead of those from before
    Guests {
        keys: Vec<TransportId>,
    },
    /// A sealed message for a device
    Send {
        to: TransportId,
        #[serde(with = "text")]
        data: Vec<u8>,
    },
    /// The oldest messages for us, once there are any or something about us has changed, or after so many seconds. `knows`
    /// is the `until` of [`Recovering`] that we know about.
    Fetch {
        wait: u32,
        #[serde(default)]
        knows: Option<u64>,
    },
    /// We have them.
    Drop {
        messages: Vec<u64>,
    },
    /// Where to meet someone who gets the number
    Meet {
        meeting: String,
    },
    Meeting {
        number: u32,
    },
    /// Keep a piece of the recovery key of our account, sealed for the server. Without one, it is forgotten.
    Piece {
        #[serde(with = "text")]
        sealed: Vec<u8>,
    },
    /// What to seal it for
    Box,
    /// A new device wants the piece of an account. The same question gets the piece once the time is over.
    Ask {
        account: AccountId,
        #[serde(with = "text")]
        message: Vec<u8>,
    },
    /// Nobody of us has lost anything.
    Refuse,
    /// How many days the server waits before someone can get back in, one of [`WAITS`]. A longer time counts at once, and a shorter one
    /// after what it was until then. The answer says so.
    Patience {
        days: u8,
    },
    /// Forget our account, and don't take it again. Only for the last device that is in it.
    Delete,
    /// A set of keys that others encrypt messages for us with, as `byo_link::prekeys` makes them. It replaces the one before.
    Keys {
        #[serde(with = "text")]
        set: Vec<u8>,
    },
    /// One of those of someone else, with that of the week
    Key {
        of: TransportId,
    },
    /// Get back in with a password later. The server never gets it, only what is made of it.
    SetPassword {
        email: String,
        how: Value,
        #[serde(with = "text")]
        sign_in: Vec<u8>,
        /// The other piece, which only the password opens
        #[serde(with = "text")]
        sealed: Vec<u8>,
    },
    ForgetPassword,
    /// How to stretch the password of an account. There is always an answer.
    How {
        name: String,
    },
    /// If it is the right one, there is an email with a code. `message` is the first one of `byo_link::recover`.
    SignIn {
        name: String,
        #[serde(with = "text")]
        sign_in: Vec<u8>,
        #[serde(with = "text")]
        message: Vec<u8>,
    },
    /// With the right password, the devices of the account are told where a new one waits to be approved. They get a message
    /// from the server itself, with [`Waiting`] in it.
    Approve {
        name: String,
        #[serde(with = "text")]
        sign_in: Vec<u8>,
        meeting: String,
    },
    /// The code from the email. The answer is that of `Ask`.
    Code {
        name: String,
        code: String,
    },
    /// A place for files that anyone with a link can get, or send if it is one to `ask` for them. `until` is in seconds since
    /// 1970. What is in it goes there over HTTP, see `services/transfer/TRANSFER.md`.
    WebDrop {
        ask: bool,
        bytes: u64,
        until: u64,
        uses: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reply {
    Done,
    Log {
        #[serde(with = "text")]
        log: Vec<u8>,
    },
    Messages {
        messages: Vec<Message>,
        #[serde(default)]
        recovering: Option<Recovering>,
        /// How many one-time keys there still are, or nothing if there is no set
        #[serde(default)]
        keys: Option<u32>,
        /// Older servers don't say it, and always wait for three days, or one with a password. It is also missing without an account.
        #[serde(default)]
        patience: Option<Patience>,
    },
    Patience {
        patience: Patience,
    },
    Number {
        number: u32,
    },
    Meeting {
        meeting: String,
    },
    /// The public key for sealing of the server
    Box {
        #[serde(with = "text")]
        key: Vec<u8>,
    },
    /// The piece comes after this, in seconds since 1970, if nobody refuses.
    Wait {
        until: u64,
    },
    /// The last message for the device that has asked
    Piece {
        #[serde(with = "text")]
        message: Vec<u8>,
        /// The other one, for whoever has signed in with the password
        #[serde(default, with = "text")]
        sealed: Vec<u8>,
    },
    Key {
        #[serde(with = "text")]
        set: Vec<u8>,
    },
    How {
        account: AccountId,
        how: Value,
    },
    /// An email is on its way.
    Sent,
    /// The address of the page, and what one needs to put something in
    WebDrop {
        url: String,
        id: String,
        key: String,
    },
    /// One of [`refusals`]
    Refused {
        why: String,
    },
}

/// A message of the server for the devices of an account
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Waiting {
    /// What `Approve` had
    pub meeting: String,
}

/// How long the server waits before someone can get back in
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Patience {
    pub days: u8,
    /// A shorter time that doesn't count yet
    #[serde(default)]
    pub next: Option<Shorter>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shorter {
    pub days: u8,
    /// When it begins to count, in seconds since 1970
    pub from: u64,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            days: USUAL_WAIT,
            next: None,
        }
    }
}

impl Patience {
    /// What it is at a time
    pub fn at(self, now: u64) -> Self {
        match self.next {
            Some(next) if next.from <= now => Self {
                days: next.days,
                next: None,
            },
            _ => self,
        }
    }

    /// Someone wants another time. Nobody gets in sooner with it than without: whoever has one of the devices for a moment, or knows the
    /// password, still has to wait for as long as it was, and all other devices hear of it in that time.
    pub fn change(self, days: u8, now: u64) -> Self {
        let old = self.at(now);
        if days >= old.days {
            return Self { days, next: None };
        }
        if old.next.is_some_and(|n| n.days == days) {
            return old;
        }
        let from = now.saturating_add(u64::from(old.days) * 86_400);
        Self {
            days: old.days,
            next: Some(Shorter { days, from }),
        }
    }
}

/// The server tells the other devices of an account that one has changed that.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatienceChanged {
    pub patience: Patience,
    pub by: TransportId,
}

/// Someone wants to get back in to our account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recovering {
    /// What the new device calls itself
    pub name: String,
    pub until: u64,
}

pub mod refusals {
    pub const UNKNOWN: &str = "unknown";
    pub const DENIED: &str = "denied";
    /// The name belongs to someone else.
    pub const TAKEN: &str = "taken";
    /// Too much or too often
    pub const LIMIT: &str = "limit";
    pub const INVALID: &str = "invalid";
    /// A server that only takes those who were invited
    pub const INVITATION: &str = "invitation";
    /// The password or the code, or there is no such account
    pub const WRONG: &str = "wrong";
    /// There is no space for more files.
    pub const FULL: &str = "full";
    /// The server can't send emails.
    pub const NO_EMAIL: &str = "no-email";
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub number: u64,
    /// The key of the connection that it came over
    pub from: TransportId,
    #[serde(with = "text")]
    pub data: Vec<u8>,
}

/// Why there is no answer
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    Unreachable,
    /// It made no sense.
    Broken,
}

/// Bytes in base64
pub mod text {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use serde::de::Error;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(data: &[u8], to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&STANDARD.encode(data))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(from)?;
        STANDARD.decode(text).map_err(D::Error::custom)
    }
}

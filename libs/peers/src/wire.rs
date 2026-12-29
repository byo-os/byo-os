//! What goes over the socket of `byo-devices`, and at the start of each stream between devices: a length (`u32`, big endian)
//! and JSON.

use std::io::{self, Read, Write};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// No header or answer is longer than that.
pub const LONGEST: usize = 64 * 1024;

/// What goes first if there isn't room for all
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", from = "String")]
pub enum Class {
    /// Keys and pointers
    Input,
    /// Sound and video
    Live,
    #[default]
    Normal,
    /// Files and backups. Waits in metered networks.
    Bulk,
}

impl From<String> for Class {
    /// Newer versions may have others.
    fn from(word: String) -> Self {
        match &*word {
            "input" => Self::Input,
            "live" => Self::Live,
            "bulk" => Self::Bulk,
            _ => Self::Normal,
        }
    }
}

/// Who is at the other end. It comes from the key of the connection, never from what the other device says.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Peer {
    /// The ID of its `linked-device`
    pub device: String,
    /// The name of the device
    pub name: String,
    /// The ID of the `linked-person` that it belongs to, or nothing if it is one's own
    pub person: String,
    pub person_name: String,
    /// `own`, `family`, `friends` or the ID of another group: the one that has decided
    pub group: String,
    /// What was allowed. Do nothing that isn't about this.
    pub feature: String,
    pub own: bool,
    /// Nobody was asked yet, though someone has to be. That is only so for `send` and `store`, whose services ask by
    /// themselves what exactly should be taken.
    pub ask: bool,
}

/// The first message of a program to `byo-devices`
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Hello {
    pub token: String,
    pub class: Class,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub args: Value,
    pub datagrams: bool,
    /// For how many seconds to try to reach the device
    pub wait: u32,
    /// Instead of a token, for `byo-devices-pipe`. This only leads to `shell`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub device: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub service: String,
}

/// What it answers, one or two times
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Answer {
    #[serde(skip_serializing_if = "is_false")]
    pub asking: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peer: Option<Peer>,
    /// What came of a task
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

impl Answer {
    pub fn asking() -> Self {
        Self {
            asking: true,
            ..Self::default()
        }
    }

    pub fn ok(peer: Option<Peer>) -> Self {
        Self {
            ok: true,
            peer,
            ..Self::default()
        }
    }

    pub fn error(error: &crate::Error) -> Self {
        Self {
            error: Some(error.word().into()),
            ..Self::default()
        }
    }
}

/// A stream from another device, for whoever has asked for all of a service
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Offer {
    /// What to connect with, to get it
    pub stream: String,
    pub peer: Peer,
    pub class: Class,
    pub args: Value,
    pub datagrams: bool,
}

/// Nobody wants that stream.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Refusal {
    pub refuse: String,
    pub error: String,
}

fn is_false(value: &bool) -> bool {
    !value
}

/// Write one message. Services can use these two for their own ones as well.
pub fn write_message(to: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    let data = encode(message)?;
    to.write_all(&data)?;
    to.flush()
}

/// A message with its length
pub fn encode(message: &impl Serialize) -> io::Result<Vec<u8>> {
    let mut data = vec![0; 4];
    serde_json::to_writer(&mut data, message)?;
    let length = u32::try_from(data.len() - 4).map_err(io::Error::other)?;
    data[..4].copy_from_slice(&length.to_be_bytes());
    Ok(data)
}

/// Read one message of at most `longest` bytes. `None` if the stream has ended before it. Nothing after it is read.
pub fn read_message<T: DeserializeOwned>(
    from: &mut impl Read,
    longest: usize,
) -> io::Result<Option<T>> {
    let mut length = [0; 4];
    let mut have = 0;
    while have < length.len() {
        match from.read(&mut length[have..]) {
            Ok(0) if have == 0 => return Ok(None),
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(count) => have += count,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    let length = u32::from_be_bytes(length) as usize;
    if length > longest {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the message is too long",
        ));
    }
    // It grows with what really comes, whatever the length says.
    let mut data = Vec::new();
    from.take(length as u64).read_to_end(&mut data)?;
    if data.len() < length {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(Some(serde_json::from_slice(&data)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages() {
        let mut data = Vec::new();
        write_message(&mut data, &Answer::asking()).unwrap();
        write_message(&mut data, &Answer::ok(None)).unwrap();
        assert_eq!(&data[4..19], br#"{"asking":true}"#);
        data.extend(b"rest");
        let mut from = &data[..];
        let mut next = || read_message::<Answer>(&mut from, LONGEST).unwrap().unwrap();
        assert!(next().asking);
        assert!(next().ok);
        assert_eq!(from, b"rest");
    }

    #[test]
    fn what_is_wrong_is_an_error() {
        let read = |mut data: &[u8]| read_message::<Answer>(&mut data, 100);
        assert!(read(b"").unwrap().is_none());
        assert!(read(b"\0\0").is_err());
        assert!(read(b"\xff\xff\xff\xff{}").is_err());
        assert!(read(b"\0\0\0\x05{}").is_err());
        assert!(read(b"\0\0\0\x02[}").is_err());
        // Newer versions can have more.
        assert!(read(b"\0\0\0\x07{\"a\":1}").unwrap().is_some());
    }

    #[test]
    fn unknown_classes_are_ordinary() {
        let class: Class = serde_json::from_str("\"huge\"").unwrap();
        assert_eq!(class, Class::Normal);
        assert_eq!(serde_json::to_string(&Class::Bulk).unwrap(), "\"bulk\"");
    }
}

//! What goes over streams: frames with a length and JSON, the header of a stream, and what the local socket has for datagrams.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::grants::Feature;
use crate::{Error, Result};

/// The largest frame, without its length.
pub const LARGEST: usize = 1 << 20;

/// The services of `byo-devices` itself: what devices of an account and people have to know of each other, and pairing.
pub const ACCOUNT: &str = "account";
pub const PAIR: &str = "pair";

pub fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    encode_bytes(&serde_json::to_vec(value).map_err(|_| Error::Malformed("a message"))?)
}

/// Puts the length in front.
pub fn encode_bytes(json: &[u8]) -> Result<Vec<u8>> {
    if json.len() > LARGEST {
        return Err(Error::TooLarge);
    }
    let mut frame = Vec::with_capacity(4 + json.len());
    frame.extend_from_slice(&(json.len() as u32).to_be_bytes());
    frame.extend_from_slice(json);
    Ok(frame)
}

/// Takes what has arrived, in pieces of any size, and gives whole frames.
#[derive(Debug)]
pub struct Reader {
    held: Vec<u8>,
    most: usize,
}

impl Default for Reader {
    fn default() -> Self {
        Self::with_limit(LARGEST)
    }
}

impl Reader {
    pub fn new() -> Reader {
        Reader::default()
    }

    /// For streams of strangers, who have no reason to send much.
    pub fn with_limit(most: usize) -> Reader {
        Reader {
            held: Vec::new(),
            most: most.min(LARGEST),
        }
    }

    pub fn push(&mut self, bytes: &[u8]) {
        self.held.extend_from_slice(bytes);
    }

    fn length(&self) -> Option<usize> {
        self.held
            .first_chunk::<4>()
            .map(|length| u32::from_be_bytes(*length) as usize)
    }

    /// The JSON of the next frame, if all of it is there. After an error, nothing on this stream makes sense any more.
    #[allow(clippy::should_implement_trait, reason = "it can fail")]
    pub fn next(&mut self) -> Result<Option<Vec<u8>>> {
        let Some(length) = self.length() else {
            return Ok(None);
        };
        if length > self.most {
            return Err(Error::TooLarge);
        }
        if self.held.len() < 4 + length {
            return Ok(None);
        }
        let rest = self.held.split_off(4 + length);
        let mut frame = std::mem::replace(&mut self.held, rest);
        frame.drain(..4);
        Ok(Some(frame))
    }

    /// How many bytes are missing for the length or the rest of a frame, so that nothing is read that comes after it.
    pub fn wanted(&self) -> usize {
        let whole = self.length().map_or(4, |length| 4 + length.min(self.most));
        whole.saturating_sub(self.held.len())
    }

    /// What came after the last frame, which belongs to the service.
    pub fn into_rest(self) -> Vec<u8> {
        self.held
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Class {
    Input,
    Live,
    #[default]
    Normal,
    Bulk,
}

impl Class {
    /// For QUIC, where higher goes first.
    pub fn priority(self) -> i32 {
        match self {
            Class::Input => 30,
            Class::Live => 20,
            Class::Normal => 10,
            Class::Bulk => 0,
        }
    }
}

/// The first frame of a stream.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Header {
    pub v: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<Feature>,
    pub service: String,
    #[serde(default)]
    pub class: Class,
    #[serde(default)]
    pub args: Map<String, Value>,
}

impl Header {
    pub fn new(feature: Option<Feature>, service: &str) -> Header {
        Header {
            v: 1,
            feature,
            service: service.to_owned(),
            class: Class::default(),
            args: Map::new(),
        }
    }

    pub fn parse(json: &[u8]) -> Result<Header> {
        let wrong = Error::Malformed("the beginning of a stream");
        /// Before the rest, which can be different then.
        #[derive(Deserialize)]
        struct Version {
            v: u32,
        }
        if serde_json::from_slice::<Version>(json)
            .map_err(|_| wrong.clone())?
            .v
            != 1
        {
            return Err(Error::Newer);
        }
        let header: Header = serde_json::from_slice(json).map_err(|_| wrong.clone())?;
        let service = &header.service;
        let is_name = (1..=64).contains(&service.len())
            && service.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-.".contains(&byte)
            });
        // Without a feature, there would be nothing that anyone could have allowed.
        let has_feature = header.feature.is_some() || [ACCOUNT, PAIR].contains(&&service[..]);
        if is_name && has_feature {
            Ok(header)
        } else {
            Err(wrong)
        }
    }
}

/// Why a stream wasn't opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Denied,
    Unknown,
    Locked,
    Busy,
    Offline,
    Asleep,
    Other(String),
}

impl Refusal {
    pub fn name(&self) -> &str {
        match self {
            Refusal::Denied => "denied",
            Refusal::Unknown => "unknown",
            Refusal::Locked => "locked",
            Refusal::Busy => "busy",
            Refusal::Offline => "offline",
            Refusal::Asleep => "asleep",
            Refusal::Other(name) => name,
        }
    }

    /// Whatever the other side sends is only a word.
    fn named(name: &str) -> Refusal {
        match name {
            "denied" => Refusal::Denied,
            "unknown" => Refusal::Unknown,
            "locked" => Refusal::Locked,
            "busy" => Refusal::Busy,
            "offline" => Refusal::Offline,
            "asleep" => Refusal::Asleep,
            _ => Refusal::Other(
                name.chars()
                    .filter(|one| one.is_ascii_alphanumeric() || *one == '-')
                    .take(32)
                    .collect(),
            ),
        }
    }
}

/// The answer to a header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// Someone is asked. Another answer follows.
    Asking,
    Ok,
    Error(Refusal),
}

impl Reply {
    pub fn to_json(&self) -> Vec<u8> {
        let value = match self {
            Reply::Asking => serde_json::json!({ "asking": true }),
            Reply::Ok => serde_json::json!({ "ok": true }),
            Reply::Error(why) => serde_json::json!({ "error": why.name() }),
        };
        value.to_string().into_bytes()
    }

    pub fn parse(json: &[u8]) -> Result<Reply> {
        #[derive(Deserialize)]
        struct Parts {
            #[serde(default)]
            asking: bool,
            #[serde(default)]
            ok: bool,
            error: Option<String>,
        }
        let wrong = Error::Malformed("an answer");
        let parts: Parts = serde_json::from_slice(json).map_err(|_| wrong.clone())?;
        match parts {
            Parts {
                error: Some(why), ..
            } => Ok(Reply::Error(Refusal::named(&why))),
            Parts { ok: true, .. } => Ok(Reply::Ok),
            Parts { asking: true, .. } => Ok(Reply::Asking),
            _ => Err(wrong),
        }
    }
}

/// What is known about the way to the other device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PathInfo {
    /// In milliseconds.
    pub rtt: u32,
    /// From 0 to 1.
    pub loss: f32,
    /// In bytes per second.
    pub rate: u64,
    /// Of a datagram.
    pub largest: u32,
    pub relayed: bool,
}

/// A frame of the local socket, if a stream has datagrams, too: a kind (`u8`), a length (`u32`, big endian) and the data.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    /// Arrive in order.
    Bytes(Vec<u8>),
    /// May be lost.
    Datagram(Vec<u8>),
    Path(PathInfo),
}

/// The largest datagram that can exist.
const LARGEST_DATAGRAM: usize = 64 << 10;
/// With room for others.
const LARGEST_PATH: usize = 4 << 10;

impl Piece {
    pub fn encode(&self) -> Result<Vec<u8>> {
        let path;
        let (kind, data, most) = match self {
            Piece::Bytes(data) => (0, data, LARGEST),
            Piece::Datagram(data) => (1, data, LARGEST_DATAGRAM),
            Piece::Path(info) => {
                path = serde_json::to_vec(info).map_err(|_| Error::Malformed("a message"))?;
                (2, &path, LARGEST_PATH)
            }
        };
        if data.len() > most {
            return Err(Error::TooLarge);
        }
        let mut piece = Vec::with_capacity(5 + data.len());
        piece.push(kind);
        piece.extend_from_slice(&(data.len() as u32).to_be_bytes());
        piece.extend_from_slice(data);
        Ok(piece)
    }
}

#[derive(Debug, Default)]
pub struct Pieces {
    held: Vec<u8>,
}

impl Pieces {
    pub fn push(&mut self, bytes: &[u8]) {
        self.held.extend_from_slice(bytes);
    }

    #[allow(clippy::should_implement_trait, reason = "it can fail")]
    pub fn next(&mut self) -> Result<Option<Piece>> {
        loop {
            let Some(front) = self.held.first_chunk::<5>() else {
                return Ok(None);
            };
            let [kind, length @ ..] = *front;
            let length = u32::from_be_bytes(length) as usize;
            let most = match kind {
                1 => LARGEST_DATAGRAM,
                2 => LARGEST_PATH,
                _ => LARGEST,
            };
            if length > most {
                return Err(Error::TooLarge);
            }
            if self.held.len() < 5 + length {
                return Ok(None);
            }
            let rest = self.held.split_off(5 + length);
            let mut data = std::mem::replace(&mut self.held, rest);
            data.drain(..5);
            match kind {
                0 => return Ok(Some(Piece::Bytes(data))),
                1 => return Ok(Some(Piece::Datagram(data))),
                2 => {
                    let info =
                        serde_json::from_slice(&data).map_err(|_| Error::Malformed("a message"))?;
                    return Ok(Some(Piece::Path(info)));
                }
                // From a later version.
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Dice;

    #[test]
    fn frames_in_pieces_of_any_size() {
        let mut dice = Dice::new(1);
        for _ in 0..50 {
            let frames: Vec<Vec<u8>> = (0..dice.below(6))
                .map(|_| {
                    let size = dice.below(300);
                    dice.bytes(size)
                })
                .collect();
            let mut all: Vec<u8> = frames
                .iter()
                .flat_map(|frame| encode_bytes(frame).unwrap())
                .collect();
            all.extend(b"raw");
            let (mut reader, mut found) = (Reader::new(), Vec::new());
            let mut left = &all[..];
            while !left.is_empty() {
                let (part, rest) = left.split_at(1 + dice.below(left.len()));
                reader.push(part);
                while let Some(frame) = reader.next().unwrap() {
                    found.push(frame);
                }
                left = rest;
            }
            assert_eq!(found, frames);
            assert_eq!(reader.into_rest(), b"raw");
        }
    }

    #[test]
    fn nothing_is_read_that_comes_after() {
        let mut all = encode_bytes(b"{\"v\":1}").unwrap();
        all.extend(b"raw data");
        let mut reader = Reader::new();
        let mut at = 0;
        let frame = loop {
            if let Some(frame) = reader.next().unwrap() {
                break frame;
            }
            let wanted = reader.wanted();
            assert!(wanted > 0);
            reader.push(&all[at..at + wanted]);
            at += wanted;
        };
        assert_eq!(frame, b"{\"v\":1}");
        assert_eq!(&all[at..], b"raw data");
        assert!(reader.into_rest().is_empty());
    }

    #[test]
    fn too_large() {
        let mut reader = Reader::new();
        reader.push(&u32::MAX.to_be_bytes());
        assert_eq!(reader.next(), Err(Error::TooLarge));
        assert!(reader.wanted() <= LARGEST);
        let mut small = Reader::with_limit(10);
        small.push(&encode_bytes(&[b' '; 11]).unwrap());
        assert_eq!(small.next(), Err(Error::TooLarge));
        assert_eq!(encode_bytes(&vec![0; LARGEST + 1]), Err(Error::TooLarge));
        let mut empty = Reader::new();
        empty.push(&[0; 4]);
        assert_eq!(empty.next(), Ok(Some(Vec::new())));
    }

    #[test]
    fn headers() {
        let text = br#"{"v":1,"feature":"clipboard","service":"objects","class":"live","args":{"a":1},"later":true}"#;
        let header = Header::parse(text).unwrap();
        assert_eq!(
            (header.feature, &header.service[..], header.class),
            (Some(Feature::Clipboard), "objects", Class::Live)
        );
        assert_eq!(
            Header::parse(&serde_json::to_vec(&header).unwrap()).unwrap(),
            header
        );
        assert!(Header::parse(br#"{"v":1,"service":"pair"}"#).is_ok());
        assert_eq!(Header::parse(br#"{"v":2,"what":[]}"#), Err(Error::Newer));
        for wrong in [
            r#"{"v":1,"service":"objects"}"#,
            r#"{"v":1,"feature":"unheard-of","service":"objects"}"#,
            r#"{"v":1,"feature":"send","service":"../x"}"#,
            r#"{"v":1,"feature":"send","service":""}"#,
            r#"{"v":1,"feature":"send","service":"x","class":"best"}"#,
            "",
            "[]",
        ] {
            assert!(
                matches!(Header::parse(wrong.as_bytes()), Err(Error::Malformed(_))),
                "{wrong}"
            );
        }
    }

    #[test]
    fn replies() {
        for reply in [
            Reply::Asking,
            Reply::Ok,
            Reply::Error(Refusal::Asleep),
            Reply::Error(Refusal::Other("unconfirmed".into())),
        ] {
            assert_eq!(Reply::parse(&reply.to_json()).unwrap(), reply);
        }
        assert_eq!(Reply::Ok.to_json(), br#"{"ok":true}"#);
        // An error counts, whatever else is there.
        assert_eq!(
            Reply::parse(br#"{"ok":true,"error":"denied"}"#),
            Ok(Reply::Error(Refusal::Denied))
        );
        assert_eq!(
            Reply::parse(b"{\"error\":\"a\\u001b[1m b\"}"),
            Ok(Reply::Error(Refusal::Other("a1mb".into())))
        );
        assert!(Reply::parse(br#"{"ok":false}"#).is_err());
    }

    #[test]
    fn pieces() {
        let info = PathInfo {
            rtt: 23,
            loss: 0.5,
            rate: 8_000_000,
            largest: 1150,
            relayed: false,
        };
        let sent = [
            Piece::Bytes(b"ab".to_vec()),
            Piece::Datagram(Vec::new()),
            Piece::Path(info),
        ];
        let mut all = Vec::new();
        for piece in &sent {
            all.extend(piece.encode().unwrap());
            all.extend([9, 0, 0, 0, 2, 1, 1]);
        }
        let (mut pieces, mut found) = (Pieces::default(), Vec::new());
        for byte in all {
            pieces.push(&[byte]);
            while let Some(piece) = pieces.next().unwrap() {
                found.push(piece);
            }
        }
        assert_eq!(found, sent);
        assert!(
            Piece::Datagram(vec![0; LARGEST_DATAGRAM + 1])
                .encode()
                .is_err()
        );
        let mut large = Pieces::default();
        large.push(&[1, 1, 0, 0, 0]);
        assert_eq!(large.next(), Err(Error::TooLarge));
    }
}

//! Accounts, pairing, grants and the messages between connected devices, see `LINK.md`. No network, no clock, no files.

pub mod account;
mod bits;
pub mod changes;
pub mod channel;
pub mod confirm;
pub mod elevation;
pub mod frame;
pub mod grants;
pub mod group;
mod history;
pub mod keys;
pub mod nearby;
pub mod pairing;
pub mod passphrase;
pub mod password;
pub mod people;
pub mod pieces;
pub mod prekeys;
pub mod recover;
mod suite;
#[cfg(test)]
mod testing;
pub mod visit;
mod wire;

use std::fmt;
use std::str::FromStr;

/// What went wrong. The text is for people, where they can see it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Data that isn't what it should be. Says which.
    Malformed(&'static str),
    TooLarge,
    /// From a newer version.
    Newer,
    /// Keys, signatures or messages with a suite that this version doesn’t know. There is no way around that: others would only have to
    /// name one to get rid of the encryption.
    Suite(u8),
    /// New keys of an older kind than those before.
    Weaker,
    /// A signature or a seal isn't right.
    Signature,
    WrongAccount,
    /// This device isn't in the account, or not any more.
    NotMember,
    NotAllowed(&'static str),
    UnknownDevice,
    /// An account, a group or a list can't have more.
    Full,
    /// This device doesn't have the key of the account yet.
    NoKey,
    Name,
    /// The word with this number (from 1) isn't in the list.
    UnknownWord(usize),
    /// Not the right number of words, or one of them is wrong.
    Words,
    /// The recovery key is fine, but not that of this account.
    OtherRecovery,
    /// These pieces of a recovery key don’t belong together.
    OtherPieces,
    WrongPassword,
    Grants(String),

    NotAnInvitation,
    /// A code or text for a person was used for a device, or the other way round.
    WrongPurpose,
    /// A link can't add a device.
    Link,
    Expired,
    Used,
    WrongCode,
    TooManyTries,
    /// The connection is to another device than the text says.
    WrongPeer,
    Cancelled,
    CancelledThere,
    Lost,
    TimedOut,
    BothInAccount,
    NeitherInAccount,
    /// Trying to connect with oneself as with another person.
    Self_,
    /// The device isn't in the account that it says it is in.
    NotTheirs,
    Unexpected,
    AddressChanged,
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Error::Malformed(what) => return write!(f, "This can’t be read ({what})."),
            Error::TooLarge => "This is too large.",
            Error::Newer => "The other device has a newer version. Update this one first.",
            Error::Suite(_) => "This uses a newer encryption. Update this device first.",
            Error::Weaker => "The new keys are weaker than the old ones.",
            Error::Signature => "This isn’t from whom it says, or it was changed on the way.",
            Error::WrongAccount => "This belongs to another account or group.",
            Error::NotMember => "This device isn’t in the account or group.",
            Error::NotAllowed(why) => return write!(f, "This isn’t allowed ({why})."),
            Error::UnknownDevice => "This device isn’t in the account.",
            Error::Full => "There is no more room for this.",
            Error::NoKey => "This device doesn’t have the key of the account yet.",
            Error::Name => "This name can’t be used.",
            Error::UnknownWord(number) => {
                return write!(
                    f,
                    "Word {number} isn’t one that recovery words are made of."
                );
            }
            Error::Words => "These recovery words aren’t complete, or one of them is wrong.",
            Error::OtherRecovery => {
                "This recovery key is that of another account, or it was replaced."
            }
            Error::OtherPieces => "These don’t belong together.",
            Error::WrongPassword => "The password is wrong.",
            Error::Grants(why) => {
                return write!(f, "The file with what others may do can’t be read: {why}");
            }
            Error::NotAnInvitation => "This isn’t a code for connecting devices.",
            Error::WrongPurpose => {
                "This code is for something else. Codes for devices and for people are different."
            }
            Error::Link => "Devices can’t be added with a link.",
            Error::Expired => "The code is too old.",
            Error::Used => "The code was used already.",
            Error::WrongCode => "The code is wrong.",
            Error::TooManyTries => "The code was wrong too often. Make a new one.",
            Error::WrongPeer => "Another device answered than the one with the code.",
            Error::Cancelled => "Connecting was canceled.",
            Error::CancelledThere => "The other device canceled.",
            Error::Lost => "The connection was lost.",
            Error::TimedOut => "The other device didn’t answer in time.",
            Error::BothInAccount => "Both devices already have an account.",
            Error::NeitherInAccount => "Neither device has an account yet.",
            Error::Self_ => "This is your own account.",
            Error::NotTheirs => "The other device isn’t in the account that it says it is in.",
            Error::Unexpected => "The other device sent something unexpected.",
            Error::AddressChanged => "This address now leads to another account than before.",
        };
        f.write_str(text)
    }
}

impl std::error::Error for Error {}

const LETTERS: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

/// Base32 without padding, in small letters.
pub(crate) fn base32(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(5) * 8);
    let (mut held, mut count) = (0u32, 0);
    for byte in bytes {
        held = held << 8 | u32::from(*byte);
        count += 8;
        while count >= 5 {
            count -= 5;
            text.push(char::from(LETTERS[(held >> count & 31) as usize]));
        }
        held &= (1 << count) - 1;
    }
    if count > 0 {
        text.push(char::from(LETTERS[(held << (5 - count) & 31) as usize]));
    }
    text
}

/// The other way round. Only takes the one text that these bytes have, except for capitals.
pub(crate) fn from_base32(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len() * 5 / 8);
    let (mut held, mut count) = (0u32, 0);
    for letter in text.bytes() {
        let value = LETTERS
            .iter()
            .position(|one| *one == letter.to_ascii_lowercase())?;
        held = held << 5 | value as u32;
        count += 5;
        if count >= 8 {
            count -= 8;
            bytes.push((held >> count) as u8);
            held &= (1 << count) - 1;
        }
    }
    (held == 0 && count < 5).then_some(bytes)
}

macro_rules! ids {
    ($($(#[$doc:meta])* $name:ident $letter:literal)*) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub [u8; 32]);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}{}", $letter, base32(&self.0))
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(self, f)
            }
        }

        impl FromStr for $name {
            type Err = Error;

            fn from_str(text: &str) -> Result<Self> {
                let wrong = Error::Malformed("an ID");
                let rest = text.strip_prefix($letter).ok_or(wrong.clone())?;
                // Exactly one text for each, as IDs are compared as text elsewhere.
                if rest.len() != 52 || rest.bytes().any(|byte| byte.is_ascii_uppercase()) {
                    return Err(wrong);
                }
                from_base32(rest).and_then(|bytes| bytes.try_into().ok()).map($name).ok_or(wrong)
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, to: S) -> std::result::Result<S::Ok, S::Error> {
                to.collect_str(self)
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(from: D) -> std::result::Result<Self, D::Error> {
                <std::borrow::Cow<'de, str> as serde::Deserialize>::deserialize(from)?.parse().map_err(serde::de::Error::custom)
            }
        }
    )*};
}

ids! {
    /// Who a device is: the hash of its first public key for signing.
    DeviceId 'd'
    /// The public key of its connections, which is iroh’s `EndpointId`.
    TransportId 't'
    /// The hash of a public key that others encrypt for.
    BoxId 'b'
    /// The hash of the first operation of an account.
    AccountId 'a'
    /// The hash of the first operation of a shared group.
    GroupId 'g'
    /// The hash of an operation.
    OpHash 'o'
}

/// Names from outside, so that they can be shown: one line, nothing invisible, not too long.
pub fn plain_name(text: &str) -> String {
    let mut plain = String::new();
    let mut count = 0;
    let mut space = false;
    for one in text.chars() {
        if one.is_whitespace() {
            space = !plain.is_empty();
            continue;
        }
        let invisible = one.is_control()
            || matches!(one, '\u{ad}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}' | '\u{fff9}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e0fff}');
        if invisible {
            continue;
        }
        let more = 1 + usize::from(space);
        if count + more > 64 {
            break;
        }
        if space {
            plain.push(' ');
            space = false;
        }
        plain.push(one);
        count += more;
    }
    plain
}

/// Whether this is a name as `plain_name` makes them.
pub(crate) fn is_plain(name: &str) -> bool {
    !name.is_empty() && plain_name(name) == name
}

/// Random bytes. There is no way to go on without them.
pub(crate) fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("the system has no random numbers");
    bytes
}

/// Bytes in JSON.
pub(crate) mod base64ed {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD_NO_PAD;
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn text(bytes: &[u8]) -> String {
        STANDARD_NO_PAD.encode(bytes)
    }

    pub fn bytes(text: &str) -> Option<Vec<u8>> {
        STANDARD_NO_PAD.decode(text).ok()
    }

    pub fn serialize<S: Serializer>(value: &[u8], to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&text(value))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u8>, D::Error> {
        let text = std::borrow::Cow::<'de, str>::deserialize(from)?;
        bytes(&text).ok_or_else(|| D::Error::custom("not base64"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_have_one_text() {
        for seed in 0..50u8 {
            let id = DeviceId(*blake3::hash(&[seed]).as_bytes());
            let text = id.to_string();
            assert_eq!(text.len(), 53);
            assert!(
                text.bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
            );
            assert_eq!(text.parse(), Ok(id));
            assert!(text.parse::<AccountId>().is_err());
            assert!(text.to_uppercase().parse::<DeviceId>().is_err());
            assert!(text[..52].parse::<DeviceId>().is_err());
            assert!(format!("{text}a").parse::<DeviceId>().is_err());
            assert_eq!(
                serde_json::from_str::<DeviceId>(&serde_json::to_string(&id).unwrap()).unwrap(),
                id
            );
        }
        // The last letter only has one bit of the key.
        assert!(format!("d{}", "a".repeat(52)).parse::<DeviceId>().is_ok());
        assert!(format!("d{}b", "a".repeat(51)).parse::<DeviceId>().is_err());
        assert!("dé".parse::<DeviceId>().is_err());
    }

    #[test]
    fn base32_of_any_length() {
        for length in 0..40 {
            let bytes: Vec<u8> = (0..length).map(|at| (at * 37 + 5) as u8).collect();
            let text = base32(&bytes);
            assert_eq!(from_base32(&text), Some(bytes.clone()));
            assert_eq!(from_base32(&text.to_uppercase()), Some(bytes));
        }
        assert_eq!(base32(b"foobar"), "mzxw6ytboi");
        assert_eq!(from_base32("a"), None);
        assert_eq!(from_base32("a1"), None);
    }

    #[test]
    fn names() {
        assert_eq!(plain_name("  Ana’s \n laptop\t"), "Ana’s laptop");
        assert_eq!(plain_name("a\u{202e}b\u{200b}c\u{7}"), "abc");
        assert_eq!(plain_name(&"x".repeat(1000)).len(), 64);
        assert_eq!(plain_name("\u{200b} \u{202e}"), "");
        assert!(!is_plain("") && !is_plain(" a") && !is_plain("a  b") && is_plain("ÀÉ 日本"));
        let long = format!("{} b", "a".repeat(63));
        assert!(is_plain(&plain_name(&long)));
    }
}

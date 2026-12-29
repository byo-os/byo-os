//! The password with which someone gets back in to their account, and what both it and the passphrase have in common: they are made slow to
//! try out, and weak ones aren't accepted.

use std::fmt;

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::ChaCha20Poly1305;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use hkdf::Hkdf;
use serde::{Deserialize, Serialize};
use sha2::Sha512;
use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;

use crate::pieces::Piece;
use crate::wire::Writer;
use crate::{AccountId, Error, Result, base64ed, random};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weak {
    Short,
    /// Always the same letters, or a row such as 123456.
    Simple,
    /// The address or a name is most of it.
    Personal,
}

impl fmt::Display for Weak {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Weak::Short => "This is too short. Use at least 12 characters.",
            Weak::Simple => {
                "This is too easy to guess. Try a few words that don’t belong together."
            }
            Weak::Personal => "This is too easy to guess, as it has your name or address in it.",
        })
    }
}

/// Nobody types more, and it would take long.
const LONGEST: usize = 1024;

/// The same letters are the same bytes, whatever keyboard they come from.
pub(crate) fn normal(password: &str) -> Zeroizing<String> {
    // With enough space from the start, so that no copy is left behind when it grows.
    let mut text = Zeroizing::new(String::with_capacity(password.len() * 4 + 64));
    text.extend(password.nfkc());
    text
}

/// What is wrong with a password or passphrase. `about` is what others know: the address, and names.
pub fn problem(password: &str, about: &[&str]) -> Option<Weak> {
    let small = Zeroizing::new(normal(password).to_lowercase());
    let letters: Zeroizing<Vec<char>> =
        Zeroizing::new(small.chars().filter(|one| !one.is_whitespace()).collect());
    if letters.len() < 12 {
        return Some(Weak::Short);
    }
    // Letters that aren't the same as the one before, or the next one, count.
    let surprises = 1 + letters
        .windows(2)
        .filter(|pair| {
            let (one, two) = (u32::from(pair[0]), u32::from(pair[1]));
            one.abs_diff(two) > 1 && !is_beside(pair[0], pair[1])
        })
        .count();
    let mut different: Zeroizing<Vec<char>> = Zeroizing::new(letters.to_vec());
    different.sort_unstable();
    different.dedup();
    let has_only_digits = letters.iter().all(|one| one.is_numeric());
    // “abcabcabcabc”, “password1234” and dates
    if different.len() < 6
        || surprises < 7
        || has_only_digits
        || is_repeated(&letters)
        || COMMON.iter().any(|one| covers(&small, one))
    {
        return Some(Weak::Simple);
    }
    // What is left without all that others know.
    let mut left = small.clone();
    for part in about
        .iter()
        .flat_map(|text| text.split(|one: char| !one.is_alphanumeric()))
    {
        let part = normal(part).to_lowercase();
        if part.chars().count() >= 3 {
            left = Zeroizing::new(left.replace(&part, ""));
        }
    }
    let count = left.chars().filter(|one| !one.is_whitespace()).count();
    (count < 8).then_some(Weak::Personal)
}

/// What most lists of passwords begin with.
const COMMON: [&str; 12] = [
    "password", "passwort", "qwerty", "qwertz", "azerty", "letmein", "iloveyou", "welcome",
    "admin", "monkey", "dragon", "changeme",
];

/// Whether less than 8 letters are left without this.
fn covers(password: &str, part: &str) -> bool {
    password.contains(part)
        && Zeroizing::new(password.replace(part, ""))
            .chars()
            .filter(|one| !one.is_whitespace())
            .count()
            < 8
}

fn is_beside(one: char, two: char) -> bool {
    let rows = [
        "qwertyuiop",
        "qwertzuiop",
        "azertyuiop",
        "asdfghjkl",
        "zxcvbnm",
        "yxcvbnm",
    ];
    rows.iter().any(|row| {
        let at = |letter| row.find(letter);
        matches!((at(one), at(two)), (Some(one), Some(two)) if one.abs_diff(two) == 1)
    })
}

/// The same few letters again and again.
fn is_repeated(letters: &[char]) -> bool {
    (1..=letters.len() / 2).any(|size| {
        letters
            .iter()
            .zip(&letters[size..])
            .all(|(one, two)| one == two)
    })
}

/// How a password becomes a key: slowly, and with a lot of memory, so that trying many costs a lot. This is no secret.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Written", into = "Written")]
pub struct Stretching {
    salt: [u8; 16],
    /// In KB.
    memory: u32,
    passes: u32,
    lanes: u32,
}

#[derive(Serialize, Deserialize)]
struct Written {
    #[serde(with = "base64ed")]
    salt: Vec<u8>,
    memory: u32,
    passes: u32,
    lanes: u32,
}

const MEMORY: u32 = 256 << 10;
const PASSES: u32 = 3;
const LANES: u32 = 4;
/// Whoever sends more only wants to keep us busy.
const MOST_MEMORY: u32 = 2 << 20;
const MOST_PASSES: u32 = 16;

impl From<Stretching> for Written {
    fn from(how: Stretching) -> Written {
        Written {
            salt: how.salt.to_vec(),
            memory: how.memory,
            passes: how.passes,
            lanes: how.lanes,
        }
    }
}

impl TryFrom<Written> for Stretching {
    type Error = Error;

    fn try_from(written: Written) -> Result<Self> {
        let fits = (MEMORY..=MOST_MEMORY).contains(&written.memory)
            && (PASSES..=MOST_PASSES).contains(&written.passes)
            && (LANES..=16).contains(&written.lanes);
        let salt = written
            .salt
            .try_into()
            .ok()
            .filter(|_| fits)
            .ok_or(Error::Malformed("how a password is checked"))?;
        Ok(Self {
            salt,
            memory: written.memory,
            passes: written.passes,
            lanes: written.lanes,
        })
    }
}

impl Default for Stretching {
    fn default() -> Self {
        Self::new()
    }
}

impl Stretching {
    pub fn new() -> Self {
        Self {
            salt: random(),
            memory: MEMORY,
            passes: PASSES,
            lanes: LANES,
        }
    }

    /// So that tests don't take minutes. It can't be read again.
    #[cfg(test)]
    pub(crate) fn quick() -> Self {
        Self {
            memory: 64,
            passes: 1,
            ..Self::new()
        }
    }

    /// `about` makes it a different one for each account and purpose.
    pub(crate) fn run(&self, password: &str, about: &[&[u8]]) -> Result<Zeroizing<[u8; 32]>> {
        if password.len() > LONGEST {
            return Err(Error::TooLarge);
        }
        let mut salt = Writer::default();
        salt.raw(&self.salt);
        for part in about {
            salt.bytes(part);
        }
        let slow = Error::Malformed("how a password is checked");
        let params = Params::new(self.memory, self.passes, self.lanes, Some(32))
            .map_err(|_| slow.clone())?;
        let mut key = Zeroizing::new([0; 32]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(normal(password).as_bytes(), &salt.0, &mut key[..])
            .map_err(|_| slow)?;
        Ok(key)
    }

    fn about(&self, account: &AccountId) -> Vec<u8> {
        let mut about = Writer::default();
        about.raw(&account.0);
        about.raw(&self.salt);
        for number in [self.memory, self.passes, self.lanes] {
            about.u32(number);
        }
        about.0
    }
}

/// Takes a second or so, and 256 MB. Not for the main loop.
pub fn stretch(password: &str, account: &AccountId, how: &Stretching) -> Result<Stretched> {
    let secret = how.run(password, &[b"byo-link password v1", &account.0])?;
    let halves = Hkdf::<Sha512>::new(Some(b"byo-link password halves v1"), &secret[..]);
    let half = |label: &[u8]| {
        let mut half = Zeroizing::new([0; 32]);
        halves
            .expand(label, &mut half[..])
            .expect("32 bytes are not too many");
        half
    };
    Ok(Stretched {
        sign_in: half(b"sign in"),
        key: half(b"piece"),
        about: how.about(account),
    })
}

pub struct Stretched {
    /// For the server. It says nothing about the other half.
    pub sign_in: Zeroizing<[u8; 32]>,
    key: Zeroizing<[u8; 32]>,
    about: Vec<u8>,
}

const PIECE: &[u8] = b"byo-link piece with a password v1";
const VERSION: u8 = 1;

impl Stretched {
    fn cipher(&self) -> ChaCha20Poly1305 {
        ChaCha20Poly1305::new((&*self.key).into())
    }

    /// `version · set · nonce · encrypted piece`
    pub fn seal(&self, piece: &Piece) -> Result<Vec<u8>> {
        let mut sealed = Writer::default();
        sealed.u8(VERSION);
        sealed.raw(piece.set());
        let aad = [PIECE, &self.about[..], &sealed.0[..]].concat();
        let nonce = random::<12>();
        let hidden = self
            .cipher()
            .encrypt(
                (&nonce).into(),
                Payload {
                    msg: &piece.to_bytes(),
                    aad: &aad,
                },
            )
            .map_err(|_| Error::TooLarge)?;
        sealed.raw(&nonce);
        sealed.raw(&hidden);
        Ok(sealed.0)
    }

    pub fn open(&self, sealed: &[u8]) -> Result<Piece> {
        let wrong = Error::Malformed("a piece of a recovery key");
        if sealed.len() > 1024 {
            return Err(Error::TooLarge);
        }
        let (front, rest) = sealed.split_at_checked(9).ok_or(wrong.clone())?;
        if front.first() != Some(&VERSION) {
            return Err(Error::Newer);
        }
        let (nonce, hidden) = rest.split_first_chunk::<12>().ok_or(wrong.clone())?;
        let aad = [PIECE, &self.about[..], front].concat();
        let bytes = self
            .cipher()
            .decrypt(
                nonce.into(),
                Payload {
                    msg: hidden,
                    aad: &aad,
                },
            )
            .map_err(|_| Error::WrongPassword)?;
        let piece = Piece::from_bytes(&Zeroizing::new(bytes))?;
        if front.get(1..) == Some(&piece.set()[..]) {
            Ok(piece)
        } else {
            Err(wrong)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::RecoveryKey;
    use crate::pieces::split;

    #[test]
    fn weak_ones() {
        let about = ["ana.lima@example.org", "Ana Lima-Souza"];
        for (text, expected) in [
            ("short", Some(Weak::Short)),
            ("a b c d e f g h i", Some(Weak::Short)),
            ("aaaaaaaaaaaaaaaaaaa", Some(Weak::Simple)),
            ("123456789012345", Some(Weak::Simple)),
            ("abcdefghijklmnop", Some(Weak::Simple)),
            ("qwertyuiopasdfgh", Some(Weak::Simple)),
            ("82736451928374", Some(Weak::Simple)),
            ("k3xk3xk3xk3xk3x", Some(Weak::Simple)),
            ("Password2026!", Some(Weak::Simple)),
            ("limasouza1987", Some(Weak::Personal)),
            ("example-2026!", Some(Weak::Personal)),
            ("tramway guitar orbit", None),
            ("vT9#kq2!Lm4x", None),
            ("Straßenbahn im Regen", None),
        ] {
            assert_eq!(problem(text, &about), expected, "{text}");
        }
    }

    #[test]
    fn stretching_with_less_is_refused() {
        let how = Stretching::new();
        let text = serde_json::to_string(&how).unwrap();
        assert_eq!(serde_json::from_str::<Stretching>(&text).unwrap(), how);
        let wrong = |change: fn(&mut Stretching)| {
            let mut how = Stretching::new();
            change(&mut how);
            assert!(
                serde_json::from_str::<Stretching>(&serde_json::to_string(&how).unwrap()).is_err()
            );
        };
        wrong(|how| how.memory = MEMORY - 1);
        wrong(|how| how.passes = 1);
        wrong(|how| how.lanes = 1);
        wrong(|how| how.memory = u32::MAX);
        wrong(|how| how.passes = 1000);
    }

    #[test]
    fn a_piece_with_a_password() {
        let account = AccountId([5; 32]);
        let key = RecoveryKey::from_bytes(&[4; 32]);
        let piece = split(&key, &account, 2).unwrap().remove(0);
        let how = Stretching::quick();
        let right = stretch("Straße ﬁne", &account, &how).unwrap();
        let sealed = right.seal(&piece).unwrap();
        // Written with other characters that look the same.
        let same = stretch("Straße fine", &account, &how).unwrap();
        assert_eq!(same.open(&sealed).unwrap().to_bytes(), piece.to_bytes());
        assert_eq!(same.sign_in, right.sign_in);
        assert_ne!(*right.sign_in, *right.key);

        let others = [
            stretch("Strasse fine", &account, &how).unwrap(),
            stretch("Straße fine", &AccountId([6; 32]), &how).unwrap(),
            stretch("Straße fine", &account, &Stretching::quick()).unwrap(),
        ];
        assert!(others.iter().all(
            |other| other.open(&sealed).err() == Some(Error::WrongPassword)
                && other.sign_in != right.sign_in
        ));
        for at in 0..sealed.len() {
            let mut broken = sealed.clone();
            broken[at] ^= 1;
            assert!(right.open(&broken).is_err());
            assert!(right.open(&sealed[..at]).is_err());
        }
        assert_eq!(
            stretch(&"x".repeat(2000), &account, &how).err(),
            Some(Error::TooLarge)
        );
    }
}

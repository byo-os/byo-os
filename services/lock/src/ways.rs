//! The other ways to open the screen, besides the password: what is remembered of them, and when they don't count any more.
//!
//! They only open a screen that is locked. Nothing else here believes them, and logging in always needs what PAM wants.

use byo_kit::tr;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use argon2::{Algorithm, Argon2, Params, Version};
use byo_kit::{files, random};
use serde::{Deserialize, Serialize};

use crate::talk::Secret;

/// So often one can be wrong in a row, and then only the password counts.
pub const TRIES: u32 = 5;
/// How many digits a PIN has
pub const PIN: std::ops::RangeInclusive<usize> = 4..=16;
/// How many dots a pattern has at least
pub const DOTS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Way {
    Password,
    Pin,
    Pattern,
    Fingerprint,
    Key,
    Face,
}

impl Way {
    /// Those that someone can set up
    pub const OTHERS: [Self; 5] = [
        Self::Pin,
        Self::Pattern,
        Self::Fingerprint,
        Self::Key,
        Self::Face,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Password => "password",
            Self::Pin => "pin",
            Self::Pattern => "pattern",
            Self::Fingerprint => "fingerprint",
            Self::Key => "key",
            Self::Face => "face",
        }
    }

    pub fn of_name(name: &str) -> Option<Self> {
        Self::OTHERS.into_iter().find(|w| w.name() == name)
    }

    /// Whether someone has to enter it, instead of only being there
    pub fn is_entered(self) -> bool {
        matches!(self, Self::Password | Self::Pin | Self::Pattern)
    }
}

/// What is kept of something that someone knows. Few digits can be guessed by whoever has this file, so it only makes that slow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hash {
    salt: [u8; 16],
    sum: [u8; 32],
}

fn sum(text: &str, salt: &[u8; 16]) -> [u8; 32] {
    let mut sum = [0; 32];
    // 64 MiB, three times. Tests have no secrets, and aren't optimized.
    let memory = if cfg!(test) { 64 } else { 64 * 1024 };
    let params = Params::new(memory, 3, 1, Some(32)).expect("they are fine");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(text.as_bytes(), salt, &mut sum)
        .expect("the lengths are fine");
    sum
}

impl Hash {
    /// This and the next one take about a tenth of a second.
    pub fn of(text: &str) -> Self {
        let salt = random::bytes();
        Self {
            salt,
            sum: sum(text, &salt),
        }
    }

    pub fn is(&self, text: &str) -> bool {
        // However many of them are right, it takes the same time.
        let other = sum(text, &self.salt);
        let differs = self
            .sum
            .iter()
            .zip(other)
            .fold(0, |all, (a, b)| all | (a ^ b));
        std::hint::black_box(differs) == 0
    }
}

/// A security key, which has the other half of `public`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Key {
    pub name: String,
    pub id: Vec<u8>,
    pub public: Vec<u8>,
}

/// What a face looks like to the models, several times
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Looks {
    /// The camera that has seen it
    pub camera: String,
    pub prints: Vec<Vec<f32>>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Ways {
    pub pin: Option<Hash>,
    pub pattern: Option<Hash>,
    /// The fingers themselves are in the reader, or with fprintd.
    pub fingerprint: bool,
    pub keys: Vec<Key>,
    pub face: Option<Looks>,
    /// What someone has entered the last time
    last: Option<Way>,
    /// How often a PIN or pattern was wrong since the last one that was right
    wrong: u32,
    /// The same for fingers and faces
    strangers: u32,
    #[serde(skip)]
    path: Option<PathBuf>,
}

impl Ways {
    pub fn file() -> PathBuf {
        byo_kit::folders::state().join("byo-os/unlock.json")
    }

    /// If the file can't be read, there is only the password.
    pub fn read(path: &Path) -> Self {
        let ways = match std::fs::read(path) {
            Ok(text) => serde_json::from_slice(&text).unwrap_or_else(|e| {
                tracing::warn!("nobody knows the other ways to unlock any more: {e}");
                Self::default()
            }),
            Err(e) => {
                if e.kind() != ErrorKind::NotFound {
                    tracing::warn!("can't read the other ways to unlock: {e}");
                }
                Self::default()
            }
        };
        Self {
            path: Some(path.to_owned()),
            ..ways
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        // Only this person can read it.
        files::store(
            path,
            serde_json::to_vec(self).map_err(std::io::Error::other)?,
        )
    }

    fn save_or_warn(&self) {
        if let Err(e) = self.save() {
            tracing::warn!("can't remember the ways to unlock: {e}");
        }
    }

    pub fn has(&self, way: Way) -> bool {
        match way {
            Way::Password => true,
            Way::Pin => self.pin.is_some(),
            Way::Pattern => self.pattern.is_some(),
            Way::Fingerprint => self.fingerprint,
            Way::Key => !self.keys.is_empty(),
            Way::Face => self.face.is_some(),
        }
    }

    pub fn has_others(&self) -> bool {
        Way::OTHERS.iter().any(|w| self.has(*w))
    }

    /// Whether it opens the screen now
    pub fn counts(&self, way: Way) -> bool {
        self.has(way)
            && match way {
                Way::Password => true,
                Way::Pin | Way::Pattern => self.wrong < TRIES,
                // Nobody can guess what a key says, but after too many wrong PINs, someone is there who shouldn't be.
                Way::Key => self.wrong < TRIES,
                Way::Fingerprint | Way::Face => self.wrong < TRIES && self.strangers < TRIES,
            }
    }

    /// Too many have been wrong, so others don't count any more.
    pub fn is_shut(&self) -> bool {
        self.has_others() && self.wrong >= TRIES
    }

    /// What to ask for first: what was entered the last time, or else what is quickest
    pub fn first(&self) -> Way {
        let order = [self.last, Some(Way::Pin), Some(Way::Pattern)];
        let mut order = order.into_iter().flatten();
        let first = order.find(|w| w.is_entered() && self.counts(*w));
        first.unwrap_or(Way::Password)
    }

    /// Someone tries one. It counts as wrong until it is right, so ending this program in between doesn't help.
    pub fn tries(&mut self, way: Way) {
        match way {
            Way::Pin | Way::Pattern => self.wrong += 1,
            Way::Fingerprint | Way::Face => self.strangers += 1,
            Way::Password | Way::Key => return,
        }
        self.save_or_warn();
    }

    /// It was them.
    pub fn opens(&mut self, way: Way) {
        let old = self.clone();
        self.strangers = 0;
        if way.is_entered() {
            (self.wrong, self.last) = (0, Some(way));
        }
        // Without others, there doesn't have to be a file.
        if *self != old && self.has_others() {
            self.save_or_warn();
        }
    }

    /// Someone who knows the password has just set this up, so old mistakes don't matter.
    pub fn renew(&mut self, way: Way) {
        (self.wrong, self.strangers) = (0, 0);
        if way.is_entered() {
            self.last = Some(way);
        }
    }

    pub fn forget(&mut self, way: Way, key: Option<&str>) {
        match way {
            Way::Password => {}
            Way::Pin => self.pin = None,
            Way::Pattern => self.pattern = None,
            Way::Fingerprint => self.fingerprint = false,
            Way::Key => self
                .keys
                .retain(|k| key.is_some_and(|id| random::hex(&k.id) != id)),
            Way::Face => self.face = None,
        }
    }
}

/// Why something is no good PIN, for people
pub fn problem_with_pin(pin: &Secret) -> Option<&'static str> {
    let digits = pin.as_bytes();
    if !digits.iter().all(u8::is_ascii_digit) {
        return Some(tr!("Use only digits."));
    }
    if digits.len() < *PIN.start() {
        return Some(tr!("Use at least 4 digits."));
    }
    if digits.len() > *PIN.end() {
        return Some(tr!("Use at most 16 digits."));
    }
    // 1111, 1234, 8642
    let step = |w: &[u8]| i16::from(w[1]) - i16::from(w[0]);
    let first = step(digits);
    let is_even = digits.windows(2).all(|w| step(w) == first);
    // 1212
    let is_pair = digits.chunks(2).all(|c| digits.starts_with(c));
    (is_even || is_pair).then_some(tr!("This PIN is too easy to guess."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ways() -> Ways {
        Ways {
            pin: Some(Hash::of("2580")),
            fingerprint: true,
            keys: vec![Key {
                name: "A".into(),
                id: vec![1, 255],
                public: vec![2],
            }],
            ..Ways::default()
        }
    }

    #[test]
    fn what_is_right() {
        let hash = Hash::of("2580");
        assert!(hash.is("2580") && !hash.is("2581") && !hash.is(""));
        assert_ne!(hash, Hash::of("2580"));
    }

    #[test]
    fn after_too_many_only_the_password_counts() {
        let mut ways = ways();
        assert_eq!(ways.first(), Way::Pin);
        for _ in 0..TRIES {
            assert!(ways.counts(Way::Fingerprint));
            ways.tries(Way::Fingerprint);
        }
        assert!(!ways.counts(Way::Fingerprint) && ways.counts(Way::Pin) && !ways.is_shut());
        ways.tries(Way::Pin);
        // A finger doesn't say that someone knows the PIN.
        ways.opens(Way::Key);
        assert_eq!((ways.wrong, ways.strangers), (1, 0));
        for _ in 1..TRIES {
            ways.tries(Way::Pin);
        }
        assert!(ways.is_shut() && Way::OTHERS.iter().all(|w| !ways.counts(*w)));
        assert_eq!(ways.first(), Way::Password);
        ways.opens(Way::Password);
        assert!(ways.counts(Way::Pin) && ways.counts(Way::Key));
        assert_eq!(ways.first(), Way::Password);
    }

    #[test]
    fn they_are_remembered() {
        let folder = byo_kit::folders::temporary("lock-ways").unwrap();
        let path = folder.join("a/unlock.json");
        let mut ways = Ways::read(&path);
        assert!(!ways.has_others());
        ways.opens(Way::Password);
        assert!(!path.exists());
        let path_of = ways.path.clone();
        ways = Ways {
            path: path_of,
            ..self::ways()
        };
        ways.tries(Way::Pin);
        assert_eq!(Ways::read(&path), ways);
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        ways.forget(Way::Key, Some("02"));
        assert!(ways.has(Way::Key));
        ways.forget(Way::Key, Some("01ff"));
        assert!(!ways.has(Way::Key));
        std::fs::write(&path, "{").unwrap();
        assert!(!Ways::read(&path).has_others());
    }

    #[test]
    fn good_and_bad_pins() {
        let problem = |pin: &str| problem_with_pin(&pin.to_owned().into());
        for bad in [
            "",
            "123",
            "12a4",
            "1111",
            "1234",
            "9876",
            "1212",
            "2468",
            "12345678901234567",
        ] {
            assert!(problem(bad).is_some(), "{bad}");
        }
        for good in ["2580", "1357924", "0071"] {
            assert_eq!(problem(good), None, "{good}");
        }
    }
}

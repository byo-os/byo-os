//! The passphrase for remote access: whoever asks shows that they know it, and so does the device that is asked. Neither says it, and one that
//! only pretends learns nothing but whether one guess was right.
//!
//! 1. The device that is asked → how to make the passphrase slow, and its part of SPAKE2.
//! 2. The one that asks → its part, and a proof that it has the same key.
//! 3. The device that is asked → a proof of its own.
//!
//! The proofs are about both devices, the feature and this connection, so they are worth nothing anywhere else.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use spake2::{Ed25519Group, Identity, Password, Spake2};
use zeroize::Zeroizing;

use crate::grants::Feature;
use crate::password::{Stretching, Weak, normal, problem};
use crate::wire::Writer;
use crate::{AccountId, DeviceId, Error, Result, base64ed};

/// What a device keeps to check the passphrase. Each has its own: one that is stolen can't be used to get into the others.
#[derive(Clone, Serialize, Deserialize)]
pub struct Keeper {
    /// The device that checks with it.
    device: DeviceId,
    how: Stretching,
    #[serde(with = "secret")]
    secret: Zeroizing<[u8; 32]>,
}

mod secret {
    use serde::{Deserializer, Serializer, de::Error};
    use zeroize::Zeroizing;

    pub fn serialize<S: Serializer>(value: &Zeroizing<[u8; 32]>, to: S) -> Result<S::Ok, S::Error> {
        crate::base64ed::serialize(&value[..], to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        from: D,
    ) -> Result<Zeroizing<[u8; 32]>, D::Error> {
        let bytes = Zeroizing::new(crate::base64ed::deserialize(from)?);
        let secret = bytes.first_chunk::<32>().filter(|_| bytes.len() == 32);
        secret
            .map(|secret| Zeroizing::new(*secret))
            .ok_or_else(|| D::Error::custom("not a secret"))
    }
}

impl fmt::Debug for Keeper {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Keeper(of {})", self.device)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    Weak(Weak),
    /// It is the password of the account, which a server could try to guess.
    Same,
    Failed(Error),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::Weak(weak) => weak.fmt(f),
            Refused::Same => f.write_str("This is the password of your account. Choose another one, so that nobody gets both at once."),
            Refused::Failed(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Refused {}

fn stretched(
    passphrase: &str,
    account: &AccountId,
    checking: &DeviceId,
    how: &Stretching,
) -> Result<Zeroizing<[u8; 32]>> {
    how.run(
        passphrase,
        &[b"byo-link passphrase v1", &account.0, &checking.0],
    )
}

impl Keeper {
    /// `device` is the one that will check with it. Takes a second or so, not for the main loop. `password` is that of the account, if it is
    /// known, and `about` what others know: the address, and names.
    pub fn new(
        passphrase: &str,
        account: &AccountId,
        device: &DeviceId,
        password: Option<&str>,
        about: &[&str],
    ) -> std::result::Result<Keeper, Refused> {
        if let Some(weak) = problem(passphrase, about) {
            return Err(Refused::Weak(weak));
        }
        let simple = |text: &str| {
            Zeroizing::new(
                normal(text)
                    .to_lowercase()
                    .split_whitespace()
                    .collect::<String>(),
            )
        };
        if password.is_some_and(|password| simple(password) == simple(passphrase)) {
            return Err(Refused::Same);
        }
        Self::with(passphrase, account, device, Stretching::new()).map_err(Refused::Failed)
    }

    fn with(
        passphrase: &str,
        account: &AccountId,
        device: &DeviceId,
        how: Stretching,
    ) -> Result<Keeper> {
        Ok(Keeper {
            device: *device,
            secret: stretched(passphrase, account, device, &how)?,
            how,
        })
    }
}

/// How often each device has tried. One can't use up the tries of another.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Tries(BTreeMap<DeviceId, Tried>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Tried {
    count: u32,
    /// When the last one was, in seconds since 1970.
    last: u64,
}

const FREE: u32 = 5;
const HOUR: u64 = 3600;

impl Tried {
    /// How long there are no more after the last one.
    fn pause(&self) -> u64 {
        self.count
            .checked_sub(FREE)
            .map_or(0, |more| HOUR << more.min(10))
    }
}

impl Tries {
    /// Until when that device can't try, in seconds since 1970.
    pub fn wait(&self, who: &DeviceId, now: u64) -> Option<u64> {
        let tried = self.0.get(who)?;
        // If the clock went back, nobody waits longer than it takes.
        let end = tried.last.min(now).saturating_add(tried.pause());
        (now < end).then_some(end)
    }

    fn count(&mut self, who: &DeviceId, now: u64) -> Result<()> {
        if let Some(tried) = self.0.get_mut(who) {
            tried.last = tried.last.min(now);
        }
        if self.wait(who, now).is_some() {
            return Err(Error::TooManyTries);
        }
        // Those that nobody has tried with for long.
        self.0
            .retain(|_, tried| now.saturating_sub(tried.last) < tried.pause() + 30 * 24 * HOUR);
        let tried = self.0.entry(*who).or_insert(Tried {
            count: 0,
            last: now,
        });
        *tried = Tried {
            count: tried.count.saturating_add(1),
            last: now,
        };
        Ok(())
    }

    /// Someone in front of the device has allowed it.
    pub fn forgive(&mut self, who: &DeviceId) {
        self.0.remove(who);
    }
}

/// What both sides know about the stream, each by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Context {
    pub asking: DeviceId,
    pub checking: DeviceId,
    pub feature: Feature,
    /// Of `export_keying_material`.
    pub channel: [u8; 32],
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
enum Message {
    Passphrase {
        how: Stretching,
        #[serde(with = "base64ed")]
        share: Vec<u8>,
    },
    Know {
        #[serde(with = "base64ed")]
        share: Vec<u8>,
        #[serde(with = "base64ed")]
        proof: Vec<u8>,
    },
    KnowToo {
        #[serde(with = "base64ed")]
        proof: Vec<u8>,
    },
}

fn write(message: &Message) -> Result<Vec<u8>> {
    serde_json::to_vec(message).map_err(|_| Error::Malformed("a message"))
}

fn read(message: &[u8]) -> Result<Message> {
    if message.len() > 4096 {
        return Err(Error::TooLarge);
    }
    serde_json::from_slice(message).map_err(|_| Error::Unexpected)
}

fn identities(context: &Context) -> (Identity, Identity) {
    (
        Identity::new(&[b"checking", &context.checking.0[..]].concat()),
        Identity::new(&[b"asking", &context.asking.0[..]].concat()),
    )
}

/// The proofs of both sides: of whoever asks, and of whoever checks.
fn proofs(key: &[u8], context: &Context) -> (blake3::Hash, blake3::Hash) {
    let mut about = Writer::default();
    about.raw(&context.asking.0);
    about.raw(&context.checking.0);
    about.bytes(context.feature.name().as_bytes());
    about.raw(&context.channel);
    let proof = |purpose: &str| {
        let key = Zeroizing::new(blake3::derive_key(purpose, key));
        blake3::keyed_hash(&key, &about.0)
    };
    (
        proof("byo-link passphrase, who asks v1"),
        proof("byo-link passphrase, who checks v1"),
    )
}

/// Compares in the same time, whatever it is.
fn is_proof(expected: &blake3::Hash, proof: &[u8]) -> bool {
    <[u8; 32]>::try_from(proof).is_ok_and(|proof| *expected == blake3::Hash::from(proof))
}

/// The device that is asked.
pub struct Check {
    spake: Spake2<Ed25519Group>,
    context: Context,
}

impl Check {
    /// Counts as a try, so that it doesn't help to leave when it was wrong. Store `tries` before the message is sent.
    pub fn begin(
        keeper: &Keeper,
        context: Context,
        tries: &mut Tries,
        now: u64,
    ) -> Result<(Check, Vec<u8>)> {
        if keeper.device != context.checking {
            return Err(Error::WrongPeer);
        }
        tries.count(&context.asking, now)?;
        let (checking, asking) = identities(&context);
        let (spake, share) =
            Spake2::<Ed25519Group>::start_a(&Password::new(&keeper.secret[..]), &checking, &asking);
        let message = write(&Message::Passphrase {
            how: keeper.how.clone(),
            share,
        })?;
        Ok((Check { spake, context }, message))
    }

    /// If it was right, the message has to be sent, too.
    pub fn message(self, tries: &mut Tries, message: &[u8]) -> Result<Vec<u8>> {
        let Message::Know { share, proof } = read(message)? else {
            return Err(Error::Unexpected);
        };
        let key = Zeroizing::new(
            self.spake
                .finish(&share)
                .map_err(|_| Error::WrongPassword)?,
        );
        let (theirs, ours) = proofs(&key, &self.context);
        if !is_proof(&theirs, &proof) {
            return Err(Error::WrongPassword);
        }
        tries.forgive(&self.context.asking);
        write(&Message::KnowToo {
            proof: ours.as_bytes().to_vec(),
        })
    }
}

/// The device where someone types it.
pub struct Prove {
    context: Context,
    how: Stretching,
    share: Vec<u8>,
}

impl Prove {
    pub fn begin(context: Context, message: &[u8]) -> Result<Prove> {
        let Message::Passphrase { how, share } = read(message)? else {
            return Err(Error::Unexpected);
        };
        Ok(Prove {
            context,
            how,
            share,
        })
    }

    /// Takes a second or so, not for the main loop.
    pub fn enter(self, passphrase: &str, account: &AccountId) -> Result<(Proving, Vec<u8>)> {
        let secret = stretched(passphrase, account, &self.context.checking, &self.how)?;
        let (checking, asking) = identities(&self.context);
        let (spake, share) =
            Spake2::<Ed25519Group>::start_b(&Password::new(&secret[..]), &checking, &asking);
        let key = Zeroizing::new(spake.finish(&self.share).map_err(|_| Error::Unexpected)?);
        let (ours, expected) = proofs(&key, &self.context);
        let message = write(&Message::Know {
            share,
            proof: ours.as_bytes().to_vec(),
        })?;
        Ok((Proving { expected }, message))
    }
}

pub struct Proving {
    expected: blake3::Hash,
}

impl Proving {
    /// It is really that device. Until then, nothing that it shows or asks for can be trusted.
    pub fn message(self, message: &[u8]) -> Result<()> {
        let Message::KnowToo { proof } = read(message)? else {
            return Err(Error::Unexpected);
        };
        if is_proof(&self.expected, &proof) {
            Ok(())
        } else {
            Err(Error::WrongPassword)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACCOUNT: AccountId = AccountId([5; 32]);
    const DESK: DeviceId = DeviceId([1; 32]);
    const PHONE: DeviceId = DeviceId([2; 32]);
    const RIGHT: &str = "tramway guitar orbit";

    fn context() -> Context {
        Context {
            asking: PHONE,
            checking: DESK,
            feature: Feature::Shell,
            channel: [7; 32],
        }
    }

    fn keeper(passphrase: &str, device: &DeviceId) -> Keeper {
        Keeper::with(passphrase, &ACCOUNT, device, Stretching::quick()).unwrap()
    }

    /// `begin` as it is, but with the quick way of the tests, which it would refuse.
    fn prove(context: Context, keeper: &Keeper, message: &[u8]) -> Prove {
        assert!(
            Prove::begin(context.clone(), message).is_err(),
            "nobody can ask for less"
        );
        let mut json: serde_json::Value = serde_json::from_slice(message).unwrap();
        json["how"] = serde_json::to_value(Stretching::new()).unwrap();
        let prove = Prove::begin(context, json.to_string().as_bytes()).unwrap();
        Prove {
            how: keeper.how.clone(),
            ..prove
        }
    }

    #[test]
    fn both_know_it() {
        let (keeper, mut tries) = (keeper(RIGHT, &DESK), Tries::default());
        let (check, first) = Check::begin(&keeper, context(), &mut tries, 1000).unwrap();
        let (proving, second) = prove(context(), &keeper, &first)
            .enter(RIGHT, &ACCOUNT)
            .unwrap();
        let third = check.message(&mut tries, &second).unwrap();
        assert_eq!(proving.message(&third), Ok(()));
        assert_eq!(tries, Tries::default());
        for message in [first, second, third] {
            assert!(!String::from_utf8(message).unwrap().contains("tramway"));
        }
    }

    #[test]
    fn a_wrong_one() {
        let (keeper, mut tries) = (keeper(RIGHT, &DESK), Tries::default());
        let (check, first) = Check::begin(&keeper, context(), &mut tries, 1000).unwrap();
        let (_, second) = prove(context(), &keeper, &first)
            .enter("tramway guitar orbits", &ACCOUNT)
            .unwrap();
        assert_eq!(
            check.message(&mut tries, &second),
            Err(Error::WrongPassword)
        );
        assert_eq!(tries.0[&PHONE].count, 1);
    }

    /// A device that doesn't know it can only pretend, or send back what it got.
    #[test]
    fn a_device_that_pretends() {
        let fake = keeper("something else entirely", &DESK);
        let (check, first) = Check::begin(&fake, context(), &mut Tries::default(), 1000).unwrap();
        let (proving, second) = prove(context(), &fake, &first)
            .enter(RIGHT, &ACCOUNT)
            .unwrap();
        assert!(check.message(&mut Tries::default(), &second).is_err());
        let Message::Know { proof, .. } = read(&second).unwrap() else {
            panic!()
        };
        assert_eq!(
            proving.message(&write(&Message::KnowToo { proof }).unwrap()),
            Err(Error::WrongPassword)
        );
    }

    #[test]
    fn only_for_this_connection_feature_and_device() {
        let right = context();
        let others = [
            Context {
                channel: [8; 32],
                ..context()
            },
            Context {
                feature: Feature::Search,
                ..context()
            },
            Context {
                asking: DeviceId([3; 32]),
                ..context()
            },
        ];
        let keeper = keeper(RIGHT, &DESK);
        for other in others {
            let mut tries = Tries::default();
            let (check, first) = Check::begin(&keeper, right.clone(), &mut tries, 1000).unwrap();
            let (_, second) = prove(other, &keeper, &first)
                .enter(RIGHT, &ACCOUNT)
                .unwrap();
            assert_eq!(
                check.message(&mut tries, &second),
                Err(Error::WrongPassword)
            );
        }
        // What was recorded is worth nothing the next time.
        let mut tries = Tries::default();
        let (check, first) = Check::begin(&keeper, right.clone(), &mut tries, 1000).unwrap();
        let (_, second) = prove(right.clone(), &keeper, &first)
            .enter(RIGHT, &ACCOUNT)
            .unwrap();
        check.message(&mut tries, &second).unwrap();
        let (again, _) = Check::begin(&keeper, right, &mut tries, 1000).unwrap();
        assert!(again.message(&mut tries, &second).is_err());
        // What one device keeps is of no use for another one.
        let phone = Context {
            checking: PHONE,
            asking: DESK,
            ..context()
        };
        assert_eq!(
            Check::begin(&keeper, phone, &mut tries, 1000).err(),
            Some(Error::WrongPeer)
        );
    }

    #[test]
    fn tries() {
        let (keeper, mut tries) = (keeper(RIGHT, &DESK), Tries::default());
        let mut now = 1_000_000;
        let begin =
            |tries: &mut Tries, now| Check::begin(&keeper, context(), tries, now).map(|_| ());
        for _ in 0..5 {
            assert_eq!(tries.wait(&PHONE, now), None);
            begin(&mut tries, now).unwrap();
        }
        for hours in [1, 2, 4, 8] {
            assert_eq!(tries.wait(&PHONE, now), Some(now + hours * 3600));
            assert_eq!(
                begin(&mut tries, now + hours * 3600 - 1),
                Err(Error::TooManyTries)
            );
            // Another device isn't stopped by that.
            assert_eq!(tries.wait(&DESK, now), None);
            now += hours * 3600;
            begin(&mut tries, now).unwrap();
        }
        // A clock that goes back makes it neither shorter nor endless.
        assert_eq!(begin(&mut tries, 5), Err(Error::TooManyTries));
        assert_eq!(tries.wait(&PHONE, 5), Some(5 + 16 * 3600));
        assert_eq!(begin(&mut tries, 5 + 16 * 3600), Ok(()));
        let text = serde_json::to_string(&tries).unwrap();
        assert_eq!(serde_json::from_str::<Tries>(&text).unwrap(), tries);
        tries.forgive(&PHONE);
        assert_eq!(begin(&mut tries, 6), Ok(()));
    }

    #[test]
    fn which_ones_are_accepted() {
        let new = |passphrase: &str, password| {
            Keeper::new(passphrase, &ACCOUNT, &DESK, password, &["ana@example.org"]).map(|_| ())
        };
        assert_eq!(new("short", None), Err(Refused::Weak(Weak::Short)));
        assert_eq!(new(RIGHT, Some("Tramway guitarorbit")), Err(Refused::Same));
    }

    #[test]
    fn strange_messages() {
        let keeper = keeper(RIGHT, &DESK);
        for text in [
            "",
            "{}",
            "{\"type\":\"know\",\"share\":\"\",\"proof\":\"\"}",
            "{\"type\":\"know-too\",\"proof\":\"\"}",
        ] {
            let mut tries = Tries::default();
            let (check, _) = Check::begin(&keeper, context(), &mut tries, 1).unwrap();
            assert!(
                check.message(&mut tries, text.as_bytes()).is_err(),
                "{text}"
            );
            assert!(Prove::begin(context(), text.as_bytes()).is_err());
            assert_eq!(tries.0.len(), 1);
        }
        let kept = serde_json::to_string(&Keeper {
            how: Stretching::new(),
            ..keeper
        })
        .unwrap();
        assert!(serde_json::from_str::<Keeper>(&kept).is_ok());
        assert!(
            serde_json::from_str::<Keeper>(&kept.replace("\"device\":\"d", "\"device\":\"a"))
                .is_err()
        );
    }
}

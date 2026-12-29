//! Keys that are used once, for messages that wait in a mailbox. The secret of each is deleted as soon as something was opened with it, so
//! whoever takes the device later can't open what they have recorded before.
//!
//! A set is a signed list of the IDs of all keys in it. The keys themselves can be left out, so a server can hand them out one by one, and
//! everyone can still check them. When there are none left, the key of the week is used, which is deleted a while after the next one was made.

use std::collections::BTreeMap;

use zeroize::Zeroizing;

use crate::keys::{self, BoxPublic, BoxSecret, DeviceKeys, Opened, SignPublic, Signature};
use crate::wire::{Reader, Writer};
use crate::{BoxId, DeviceId, Error, Result};

const SET: &str = "byo-prekeys-v1";
const VERSION: u8 = 1;
const FILE: &[u8] = b"byo-prekeys-v1\0";

const DAY: u64 = 24 * 3600;
const WEEK: u64 = 7 * DAY;
/// One-time keys in a set.
const COUNT: usize = 50;
/// With fewer left, there is a new set.
const FEW: usize = 15;
/// How long others can use a set. Messages wait for 30 days in a mailbox, and clocks can be wrong.
const VALID: u64 = 30 * DAY;
const WAITS: u64 = 35 * DAY;
/// Sets whose keys are still there. More aren't made in that time.
const MOST_SETS: usize = 64;
/// The largest key of any suite that a set can have.
const LONGEST_KEY: usize = 8 << 10;

struct Secret {
    secret: BoxSecret,
    /// When nobody can have used it any more.
    end: u64,
    is_weekly: bool,
}

/// The secret keys of this device.
#[derive(Default)]
pub struct Store {
    secrets: BTreeMap<BoxId, Secret>,
    /// When the last set was made, and its one-time keys.
    made: u64,
    current: Vec<BoxId>,
}

impl Clone for Store {
    fn clone(&self) -> Self {
        let copy = |one: &Secret| Secret {
            secret: one.secret.clone(),
            end: one.end,
            is_weekly: one.is_weekly,
        };
        let secrets = self
            .secrets
            .iter()
            .map(|(id, secret)| (*id, copy(secret)))
            .collect();
        Self {
            secrets,
            made: self.made,
            current: self.current.clone(),
        }
    }
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Store({} keys)", self.secrets.len())
    }
}

impl Store {
    pub fn new() -> Store {
        Store::default()
    }

    /// One-time keys of the last set that nobody has used yet, as far as we know.
    pub fn left(&self) -> usize {
        self.current
            .iter()
            .filter(|id| self.secrets.contains_key(id))
            .count()
    }

    /// A new set, if it is time. Store the secrets before others get it. `now` is in seconds since 1970.
    pub fn refill(&mut self, me: &DeviceKeys, now: u64) -> Result<Option<PreKeys>> {
        // If the clock was wrong, the last one could be from the future.
        let is_old = now.abs_diff(self.made) >= WEEK;
        if self.left() >= FEW && !is_old {
            Ok(None)
        } else {
            self.renew(me, now).map(Some)
        }
    }

    pub fn renew(&mut self, me: &DeviceKeys, now: u64) -> Result<PreKeys> {
        // A secret with an end that is too far away is from a time when the clock was wrong.
        for secret in self.secrets.values_mut() {
            secret.end = secret.end.min(now.saturating_add(VALID + WAITS));
        }
        self.secrets.retain(|_, secret| now < secret.end);
        if self.secrets.len() > MOST_SETS * (COUNT + 1) {
            return Err(Error::Full);
        }
        let weekly = BoxSecret::generate();
        let once: Vec<BoxSecret> = (0..COUNT).map(|_| BoxSecret::generate()).collect();
        let mut ids: Vec<BoxId> = once.iter().map(|secret| secret.public().id()).collect();
        ids.sort();
        let head = Head {
            device: me.id(),
            made: now,
            until: now.saturating_add(VALID),
            weekly: weekly.public().clone(),
            ids,
        };
        let signature = me.sign.sign(SET, &head.to_bytes());
        let keys = once
            .iter()
            .map(|secret| (secret.public().id(), secret.public().clone()))
            .collect();
        let end = head.until.saturating_add(WAITS);
        self.made = now;
        self.current = head.ids.clone();
        self.secrets.insert(
            weekly.public().id(),
            Secret {
                secret: weekly,
                end,
                is_weekly: true,
            },
        );
        for secret in once {
            self.secrets.insert(
                secret.public().id(),
                Secret {
                    secret,
                    end,
                    is_weekly: false,
                },
            );
        }
        Ok(PreKeys {
            head,
            signature,
            keys,
        })
    }

    /// The key is gone after that, so write the message to the disk before the store. A second time is `Error::Used`.
    pub fn open(&mut self, me: &DeviceId, purpose: &str, sealed: &[u8]) -> Result<Opened> {
        let mut from = Reader::new(sealed, "a sealed message");
        if from.u8()? != VERSION {
            return Err(Error::Newer);
        }
        let id = BoxId(from.array()?);
        let secret = self.secrets.get(&id).ok_or(Error::Used)?;
        // Only what can be opened uses it up, or anybody could make all keys useless.
        let opened = keys::open_for(&secret.secret, &whom(me, &id), purpose, from.rest())?;
        if !secret.is_weekly {
            self.secrets.remove(&id);
        }
        Ok(opened)
    }

    pub fn to_bytes(&self) -> Zeroizing<Vec<u8>> {
        // With enough space from the start, so that no copy is left behind when it grows.
        let mut to = Writer(Vec::with_capacity(
            64 + self.current.len() * 32 + self.secrets.len() * 41,
        ));
        to.raw(FILE);
        to.u64(self.made);
        to.u16(self.current.len() as u16);
        for id in &self.current {
            to.raw(&id.0);
        }
        to.u32(self.secrets.len() as u32);
        for secret in self.secrets.values() {
            to.u64(secret.end);
            to.flag(secret.is_weekly);
            to.raw(secret.secret.seed());
        }
        Zeroizing::new(to.0)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Store> {
        let mut from = Reader::new(bytes, "the keys for messages");
        if from.raw(FILE.len())? != FILE {
            return Err(from.wrong());
        }
        let made = from.u64()?;
        let current = (0..from.u16()?)
            .map(|_| from.array().map(BoxId))
            .collect::<Result<Vec<_>>>()?;
        let mut secrets = BTreeMap::new();
        for _ in 0..from.u32()? {
            let (end, is_weekly) = (from.u64()?, from.flag()?);
            let secret = BoxSecret::from_seed(Zeroizing::new(from.array()?));
            secrets.insert(
                secret.public().id(),
                Secret {
                    secret,
                    end,
                    is_weekly,
                },
            );
        }
        from.end()?;
        Ok(Store {
            secrets,
            made,
            current,
        })
    }
}

/// So that a message is only for this device and this key.
fn whom(device: &DeviceId, key: &BoxId) -> Vec<u8> {
    [&b"prekey"[..], &device.0, &key.0].concat()
}

/// What is signed.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Head {
    device: DeviceId,
    made: u64,
    until: u64,
    weekly: BoxPublic,
    /// Of all one-time keys, sorted.
    ids: Vec<BoxId>,
}

impl Head {
    fn to_bytes(&self) -> Vec<u8> {
        let mut to = Writer::default();
        to.u8(VERSION);
        to.raw(&self.device.0);
        to.u64(self.made);
        to.u64(self.until);
        to.bytes(self.weekly.as_bytes());
        to.u16(self.ids.len() as u16);
        for id in &self.ids {
            to.raw(&id.0);
        }
        to.0
    }

    fn read(from: &mut Reader) -> Result<Head> {
        if from.u8()? != VERSION {
            return Err(Error::Newer);
        }
        let (device, made, until) = (DeviceId(from.array()?), from.u64()?, from.u64()?);
        let weekly = BoxPublic::from_bytes(from.bytes(LONGEST_KEY)?)?;
        let count = usize::from(from.u16()?);
        if count > 4 * COUNT {
            return Err(Error::TooLarge);
        }
        let ids = (0..count)
            .map(|_| from.array().map(BoxId))
            .collect::<Result<Vec<_>>>()?;
        if !ids.is_sorted_by(|one, two| one < two) {
            return Err(from.wrong());
        }
        Ok(Head {
            device,
            made,
            until,
            weekly,
            ids,
        })
    }
}

/// A signed set, or a part of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreKeys {
    head: Head,
    signature: Signature,
    keys: BTreeMap<BoxId, BoxPublic>,
}

impl PreKeys {
    /// Doesn't check who has signed it: a server doesn't have to know.
    pub fn read(bytes: &[u8]) -> Result<PreKeys> {
        let mut from = Reader::new(bytes, "keys for messages");
        let head = Head::read(&mut from)?;
        let signature = Signature::from_bytes(from.bytes(usize::from(u16::MAX))?)?;
        let count = usize::from(from.u16()?);
        if count > head.ids.len() {
            return Err(from.wrong());
        }
        let mut keys = BTreeMap::new();
        for _ in 0..count {
            let key = BoxPublic::from_bytes(from.bytes(LONGEST_KEY)?)?;
            let id = key.id();
            // Only what was signed, once, and in one order.
            if head.ids.binary_search(&id).is_err()
                || keys.last_key_value().is_some_and(|(last, _)| *last >= id)
            {
                return Err(from.wrong());
            }
            keys.insert(id, key);
        }
        from.end()?;
        Ok(PreKeys {
            head,
            signature,
            keys,
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut to = Writer(self.head.to_bytes());
        to.bytes(self.signature.as_bytes());
        to.u16(self.keys.len() as u16);
        for key in self.keys.values() {
            to.bytes(key.as_bytes());
        }
        to.0
    }

    pub fn device(&self) -> &DeviceId {
        &self.head.device
    }

    pub fn made(&self) -> u64 {
        self.head.made
    }

    /// In seconds since 1970.
    pub fn until(&self) -> u64 {
        self.head.until
    }

    /// The one-time keys that are in it.
    pub fn ids(&self) -> Vec<BoxId> {
        self.keys.keys().copied().collect()
    }

    /// For a server: a part with one key, which nobody else gets then. When there are none left, only that of the week is in it.
    pub fn take(&mut self) -> PreKeys {
        let keys = self.keys.pop_first().into_iter().collect();
        PreKeys {
            head: self.head.clone(),
            signature: self.signature.clone(),
            keys,
        }
    }

    /// `key` is that of the device in the log of its account.
    pub fn verify(self, key: &SignPublic, now: u64) -> Result<Verified> {
        if !key.verify(SET, &self.head.to_bytes(), &self.signature) {
            return Err(Error::Signature);
        }
        // Someone could hold back newer ones, so that a key that was stolen can be used for longer.
        if now >= self.head.until {
            return Err(Error::Expired);
        }
        Ok(Verified {
            device: self.head.device,
            weekly: self.head.weekly,
            once: self.keys.into_values().collect(),
        })
    }
}

/// Keys that are certainly those of a device.
#[derive(Clone, Debug)]
pub struct Verified {
    device: DeviceId,
    weekly: BoxPublic,
    once: Vec<BoxPublic>,
}

impl Verified {
    pub fn device(&self) -> &DeviceId {
        &self.device
    }

    pub fn left(&self) -> usize {
        self.once.len()
    }

    /// `version · ID of the key · sealed message`
    pub fn seal(&mut self, from: &DeviceKeys, purpose: &str, message: &[u8]) -> Result<Vec<u8>> {
        let key = self.once.pop().unwrap_or_else(|| self.weekly.clone());
        let id = key.id();
        let mut sealed = Writer::default();
        sealed.u8(VERSION);
        sealed.raw(&id.0);
        sealed.raw(&keys::seal_for(
            from,
            &key,
            &whom(&self.device, &id),
            purpose,
            message,
        )?);
        Ok(sealed.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    fn verified(set: &PreKeys, keys: &DeviceKeys) -> Verified {
        PreKeys::read(&set.to_bytes())
            .unwrap()
            .verify(keys.sign.public(), NOW)
            .unwrap()
    }

    #[test]
    fn each_key_opens_once() {
        let (me, other) = (DeviceKeys::generate(), DeviceKeys::generate());
        let mut store = Store::new();
        let mut set = store.renew(&me, NOW).unwrap();
        assert_eq!((store.left(), set.ids().len()), (COUNT, COUNT));
        // What a server gives away.
        let part = set.take();
        assert_eq!((part.ids().len(), set.ids().len()), (1, COUNT - 1));
        let mut part = verified(&part, &me);
        let sealed = part.seal(&other, "chat", b"hello").unwrap();
        assert_eq!(part.left(), 0);

        let mut store = Store::from_bytes(&store.to_bytes()).unwrap();
        // As if it was for another device.
        assert!(
            store
                .clone()
                .open(&other.id(), "chat", &sealed)
                .unwrap()
                .verify(other.sign.public())
                .is_err()
        );
        assert!(store.open(&me.id(), "mail", &sealed).is_err());
        let copy = store.clone();
        let opened = store.open(&me.id(), "chat", &sealed).unwrap();
        assert_eq!(opened.claims(), other.id());
        assert_eq!(opened.verify(other.sign.public()).unwrap(), b"hello");
        assert_eq!(store.left(), COUNT - 1);
        assert_eq!(
            store.open(&me.id(), "chat", &sealed).err(),
            Some(Error::Used)
        );
        assert_eq!(
            Store::from_bytes(&store.to_bytes())
                .unwrap()
                .open(&me.id(), "chat", &sealed)
                .err(),
            Some(Error::Used)
        );
        assert!(copy.secrets.len() > store.secrets.len());

        // With the key of the week, more than once.
        let first = part.seal(&other, "chat", b"one").unwrap();
        let second = part.seal(&other, "chat", b"two").unwrap();
        for sealed in [&first, &second, &first] {
            assert!(store.open(&me.id(), "chat", sealed).is_ok());
        }
        // Not signed by whom it says.
        let forged = verified(&set, &me).seal(&me, "chat", b"hello").unwrap();
        assert!(
            store
                .open(&me.id(), "chat", &forged)
                .unwrap()
                .verify(other.sign.public())
                .is_err()
        );
    }

    #[test]
    fn when_there_are_new_ones() {
        let me = DeviceKeys::generate();
        let mut store = Store::new();
        let mut set = store.refill(&me, NOW).unwrap().unwrap();
        assert!(store.refill(&me, NOW + DAY).unwrap().is_none());
        let mut keys = verified(&set, &me);
        for _ in 0..=COUNT - FEW {
            let sealed = keys.seal(&me, "chat", b"").unwrap();
            store.open(&me.id(), "chat", &sealed).unwrap();
        }
        assert!(store.refill(&me, NOW + DAY).unwrap().is_some());
        assert!(store.refill(&me, NOW + 9 * DAY).unwrap().is_some());

        // What was sealed for an old one can still be opened, until nobody can have it any more.
        let late = verified(&set.take(), &me)
            .seal(&me, "chat", b"late")
            .unwrap();
        let weekly = verified(
            &PreKeys {
                keys: BTreeMap::new(),
                ..set
            },
            &me,
        )
        .seal(&me, "chat", b"late")
        .unwrap();
        store.renew(&me, NOW + 60 * DAY).unwrap();
        assert!(store.clone().open(&me.id(), "chat", &late).is_ok());
        store.renew(&me, NOW + 66 * DAY).unwrap();
        assert_eq!(store.open(&me.id(), "chat", &late).err(), Some(Error::Used));
        assert_eq!(
            store.open(&me.id(), "chat", &weekly).err(),
            Some(Error::Used)
        );
    }

    #[test]
    fn a_wrong_clock() {
        let me = DeviceKeys::generate();
        let mut store = Store::new();
        store.renew(&me, NOW + 9000 * DAY).unwrap();
        assert!(store.refill(&me, NOW).unwrap().is_some());
        store.renew(&me, NOW + VALID + WAITS).unwrap();
        assert_eq!(store.secrets.len(), COUNT + 1);
    }

    #[test]
    fn sets_are_checked() {
        let (me, eve) = (DeviceKeys::generate(), DeviceKeys::generate());
        let mut set = Store::new().renew(&me, NOW).unwrap();
        assert_eq!(
            set.clone().verify(eve.sign.public(), NOW).err(),
            Some(Error::Signature)
        );
        assert_eq!(
            set.clone().verify(me.sign.public(), NOW + VALID).err(),
            Some(Error::Expired)
        );
        // Keys of someone else.
        let part = set.take();
        let theirs = Store::new().renew(&eve, NOW).unwrap();
        let mixed = PreKeys {
            keys: theirs.keys.clone(),
            ..part.clone()
        };
        assert!(PreKeys::read(&mixed.to_bytes()).is_err());
        let weekly = Head {
            weekly: theirs.head.weekly,
            ..part.head.clone()
        };
        let changed = PreKeys {
            head: weekly,
            ..part.clone()
        };
        assert_eq!(
            PreKeys::read(&changed.to_bytes())
                .unwrap()
                .verify(me.sign.public(), NOW)
                .err(),
            Some(Error::Signature)
        );
        let bytes = part.to_bytes();
        assert_eq!(PreKeys::read(&bytes).unwrap(), part);
        for length in (0..bytes.len()).step_by(37) {
            assert!(PreKeys::read(&bytes[..length]).is_err());
        }
        while !set.take().ids().is_empty() {}
        assert!(set.ids().is_empty());
        assert_eq!(set.device(), &me.id());
    }
}

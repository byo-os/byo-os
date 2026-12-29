//! New ways to get back in to an account only count after a day, so that someone with an unlocked phone can't get one without anybody noticing. Every
//! own device hears of them at once, and can refuse them until then.
//!
//! Times are in seconds since 1970, by the clock of the device that looks at it: each waits a day from when it has heard of a change.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::account::State;
use crate::keys::{DeviceKeys, Signature};
use crate::wire::{Reader, Writer};
use crate::{AccountId, DeviceId, Error, OpHash, Result, base64ed};

const PURPOSE: &str = "byo-change-v1";
const VERSION: u8 = 1;
pub const WAITS: u64 = 24 * 3600;
/// After that, nobody needs to know any more.
const KEPT: u64 = 30 * 24 * 3600;
const MOST: usize = 64;
const LARGEST: usize = 8 << 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum What {
    Password,
    People,
    Kit,
}

const ALL: [What; 3] = [What::Password, What::People, What::Kit];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Waiting { until: u64 },
    Refused { by: DeviceId },
    Counts,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub id: OpHash,
    pub what: What,
    /// The device where someone has done it.
    pub device: DeviceId,
    /// The hash of what is new, such as the pieces, so that nothing else can be put in its place later.
    pub about: [u8; 32],
    /// When this device has heard of it.
    pub seen: u64,
    refused: Option<DeviceId>,
    /// There was no other device that could have refused it.
    alone: bool,
    #[serde(default)]
    done: bool,
    #[serde(with = "base64ed")]
    bytes: Vec<u8>,
}

/// The changes of an account that this device knows. It is kept in a file of ours.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changes {
    account: AccountId,
    list: Vec<Change>,
    /// Who has refused something. It can come before the change itself.
    refusals: Vec<Refusal>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Refusal {
    change: OpHash,
    device: DeviceId,
    seen: u64,
    #[serde(with = "base64ed")]
    bytes: Vec<u8>,
}

enum Said {
    Change { what: What, about: [u8; 32] },
    Refusal(OpHash),
}

fn write(me: &DeviceKeys, account: &AccountId, said: &Said, now: u64) -> Vec<u8> {
    let mut to = Writer::default();
    to.u8(VERSION);
    to.raw(&account.0);
    to.raw(&me.id().0);
    to.u64(now);
    match said {
        Said::Change { what, about } => {
            to.u8(0);
            to.u8(ALL.iter().position(|one| one == what).unwrap_or(0) as u8);
            to.raw(about);
        }
        Said::Refusal(change) => {
            to.u8(1);
            to.raw(&change.0);
        }
    }
    let signature = me.sign.sign(PURPOSE, &to.0);
    to.bytes(signature.as_bytes());
    to.0
}

fn read(bytes: &[u8], account: &AccountId, state: &State) -> Result<(DeviceId, Said)> {
    if bytes.len() > LARGEST {
        return Err(Error::TooLarge);
    }
    let mut from = Reader::new(bytes, "a change of how to get back in");
    if from.u8()? != VERSION {
        return Err(Error::Newer);
    }
    if from.array::<32>()? != account.0 {
        return Err(Error::WrongAccount);
    }
    let device = DeviceId(from.array()?);
    let _time = from.u64()?;
    let (said, length) = match from.u8()? {
        0 => {
            let what = ALL
                .get(usize::from(from.u8()?))
                .copied()
                .ok_or(Error::Newer)?;
            (
                Said::Change {
                    what,
                    about: from.array()?,
                },
                34,
            )
        }
        1 => (Said::Refusal(OpHash(from.array()?)), 33),
        _ => return Err(Error::Newer),
    };
    let signature = Signature::from_bytes(from.bytes(LARGEST)?)?;
    from.end()?;
    let known = state
        .devices
        .get(&device)
        .filter(|device| !device.shared)
        .ok_or(Error::UnknownDevice)?;
    let signed = bytes
        .get(..1 + 32 + 32 + 8 + length)
        .ok_or(Error::Malformed("a change of how to get back in"))?;
    if known.sign.verify(PURPOSE, signed, &signature) {
        Ok((device, said))
    } else {
        Err(Error::Signature)
    }
}

fn hash(bytes: &[u8]) -> OpHash {
    OpHash(*blake3::hash(bytes).as_bytes())
}

impl Changes {
    pub fn new(account: AccountId) -> Changes {
        Changes {
            account,
            list: Vec::new(),
            refusals: Vec::new(),
        }
    }

    pub fn list(&self) -> &[Change] {
        &self.list
    }

    /// Someone wants a new way here, and has entered the password of this device. What comes back goes to all own devices.
    pub fn propose(
        &mut self,
        me: &DeviceKeys,
        state: &State,
        what: What,
        about: &[u8],
        now: u64,
    ) -> Result<(OpHash, Vec<u8>)> {
        let about = blake3::derive_key("byo-link what a change is about v1", about);
        let bytes = write(me, &self.account, &Said::Change { what, about }, now);
        // The same way was changed again, so the one before is nothing to wait for any more.
        self.list
            .retain(|change| change.what != what || change.device != me.id() || change.done);
        self.insert(&bytes, state, now)?;
        let id = hash(&bytes);
        let is_alone = state
            .devices
            .values()
            .filter(|device| !device.shared)
            .count()
            == 1;
        if let Some(change) = self.list.iter_mut().find(|change| change.id == id) {
            change.alone = is_alone;
        }
        Ok((id, bytes))
    }

    /// “Refuse”. What comes back goes to all own devices.
    pub fn refuse(
        &mut self,
        me: &DeviceKeys,
        state: &State,
        change: &OpHash,
        now: u64,
    ) -> Result<Vec<u8>> {
        if !self.list.iter().any(|one| one.id == *change) {
            return Err(Error::NotAllowed("this change isn’t there anymore"));
        }
        let bytes = write(me, &self.account, &Said::Refusal(*change), now);
        self.insert(&bytes, state, now)?;
        Ok(bytes)
    }

    /// From another own device. Whether it was new.
    pub fn insert(&mut self, bytes: &[u8], state: &State, now: u64) -> Result<bool> {
        let (device, said) = read(bytes, &self.account, state)?;
        self.tidy(state, now);
        match said {
            Said::Change { what, about } => {
                let id = hash(bytes);
                if self.list.iter().any(|change| change.id == id) {
                    return Ok(false);
                }
                if self.list.len() >= MOST {
                    return Err(Error::Full);
                }
                let refused = self
                    .refusals
                    .iter()
                    .find(|refusal| refusal.change == id)
                    .map(|refusal| refusal.device);
                let (alone, done) = (false, false);
                self.list.push(Change {
                    id,
                    what,
                    device,
                    about,
                    seen: now,
                    refused,
                    alone,
                    done,
                    bytes: bytes.to_vec(),
                });
            }
            Said::Refusal(change) => {
                if self.refusals.iter().any(|refusal| refusal.change == change) {
                    return Ok(false);
                }
                if self.refusals.len() >= MOST {
                    return Err(Error::Full);
                }
                self.refusals.push(Refusal {
                    change,
                    device,
                    seen: now,
                    bytes: bytes.to_vec(),
                });
                if let Some(one) = self.list.iter_mut().find(|one| one.id == change) {
                    one.refused = Some(device);
                }
            }
        }
        Ok(true)
    }

    /// What was before a removal of the device that wanted it is gone with it, and so is what is old.
    pub fn tidy(&mut self, state: &State, now: u64) {
        let is_old = |seen: u64| now.saturating_sub(seen) >= KEPT;
        self.list
            .retain(|change| state.devices.contains_key(&change.device) && !is_old(change.seen));
        self.refusals.retain(|refusal| !is_old(refusal.seen));
        for change in &mut self.list {
            // The clock was wrong, so the day begins anew.
            change.seen = change.seen.min(now);
        }
    }

    pub fn standing(&self, change: &OpHash, now: u64) -> Option<Standing> {
        let change = self.list.iter().find(|one| one.id == *change)?;
        let until = change.seen.saturating_add(WAITS);
        Some(match change.refused {
            _ if change.done => Standing::Counts,
            Some(by) => Standing::Refused { by },
            None if change.alone || (now >= change.seen && now >= until) => Standing::Counts,
            None => Standing::Waiting { until },
        })
    }

    /// Right before pieces are given to people or a server: whether that can be done now, and with exactly this. After that, nobody can refuse it.
    pub fn take(&mut self, change: &OpHash, about: &[u8], now: u64) -> Result<()> {
        if self.standing(change, now) != Some(Standing::Counts) {
            return Err(Error::NotAllowed("this doesn’t count yet"));
        }
        let about = blake3::derive_key("byo-link what a change is about v1", about);
        let change = self
            .list
            .iter_mut()
            .find(|one| one.id == *change && one.about == about)
            .ok_or(Error::Signature)?;
        change.done = true;
        Ok(())
    }

    /// Everything, for an own device that was off. `insert` takes each.
    pub fn all(&self) -> Vec<Vec<u8>> {
        self.list
            .iter()
            .map(|change| change.bytes.clone())
            .chain(self.refusals.iter().map(|refusal| refusal.bytes.clone()))
            .collect()
    }

    /// Those that wait, and until when.
    pub fn waiting(&self, now: u64) -> BTreeMap<OpHash, u64> {
        let until = |change: &Change| match self.standing(&change.id, now) {
            Some(Standing::Waiting { until }) => Some((change.id, until)),
            _ => None,
        };
        self.list.iter().filter_map(until).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::{Certificate, Info, Log};
    use crate::testing::recovery;

    const NOW: u64 = 1_800_000_000;

    fn info() -> Info {
        Info {
            name: "One".into(),
            kind: "laptop".into(),
            system: String::new(),
        }
    }

    fn two() -> (DeviceKeys, DeviceKeys, Log) {
        let (one, two) = (DeviceKeys::generate(), DeviceKeys::generate());
        let mut log = Log::create(&one, &info(), recovery(), "Ana", NOW).unwrap();
        let certificate =
            Certificate::new(&two, &info(), &log.account(), &log.state().era).unwrap();
        log.add(&one, &certificate, false).unwrap();
        (one, two, log)
    }

    #[test]
    fn after_a_day() {
        let (one, _, log) = two();
        let mut changes = Changes::new(log.account());
        let (id, bytes) = changes
            .propose(&one, log.state(), What::People, b"pieces", NOW)
            .unwrap();
        assert_eq!(
            changes.standing(&id, NOW),
            Some(Standing::Waiting { until: NOW + WAITS })
        );
        assert!(changes.take(&id, b"pieces", NOW + WAITS - 1).is_err());
        // Heard later, so it waits longer there.
        let mut other = Changes::new(log.account());
        assert_eq!(other.insert(&bytes, log.state(), NOW + 100), Ok(true));
        assert_eq!(other.insert(&bytes, log.state(), NOW + 200), Ok(false));
        assert_eq!(
            other.waiting(NOW + WAITS),
            BTreeMap::from([(id, NOW + 100 + WAITS)])
        );
        assert_eq!(
            changes.take(&id, b"others", NOW + WAITS),
            Err(Error::Signature)
        );
        changes.take(&id, b"pieces", NOW + WAITS).unwrap();
        let read: Changes =
            serde_json::from_str(&serde_json::to_string(&changes).unwrap()).unwrap();
        assert_eq!(read, changes);
    }

    #[test]
    fn refusing() {
        let (one, two, log) = two();
        let (mut here, mut there) = (Changes::new(log.account()), Changes::new(log.account()));
        let (id, bytes) = here
            .propose(&one, log.state(), What::Password, b"new", NOW)
            .unwrap();
        there.insert(&bytes, log.state(), NOW).unwrap();
        let refusal = there.refuse(&two, log.state(), &id, NOW + 5).unwrap();
        here.insert(&refusal, log.state(), NOW + 6).unwrap();
        for changes in [&here, &there] {
            assert_eq!(
                changes.standing(&id, NOW + 2 * WAITS),
                Some(Standing::Refused { by: two.id() })
            );
        }
        assert!(here.take(&id, b"new", NOW + 2 * WAITS).is_err());
        // In the other order.
        let mut late = Changes::new(log.account());
        for bytes in here.all().iter().rev() {
            late.insert(bytes, log.state(), NOW).unwrap();
        }
        assert_eq!(
            late.standing(&id, NOW + 2 * WAITS),
            Some(Standing::Refused { by: two.id() })
        );
    }

    #[test]
    fn alone() {
        let one = DeviceKeys::generate();
        let log = Log::create(&one, &info(), recovery(), "Ana", NOW).unwrap();
        let mut changes = Changes::new(log.account());
        let (id, _) = changes
            .propose(&one, log.state(), What::Kit, b"", NOW)
            .unwrap();
        assert_eq!(changes.standing(&id, NOW), Some(Standing::Counts));
    }

    #[test]
    fn whom_it_is_from() {
        let (one, two, mut log) = two();
        let mut changes = Changes::new(log.account());
        let eve = DeviceKeys::generate();
        assert_eq!(
            changes
                .propose(&eve, log.state(), What::Kit, b"", NOW)
                .err(),
            Some(Error::UnknownDevice)
        );
        let (id, bytes) = changes
            .propose(&two, log.state(), What::Kit, b"", NOW)
            .unwrap();
        for at in 0..100 {
            let mut wrong = bytes.clone();
            wrong[at] ^= 1;
            assert!(
                changes.insert(&wrong, log.state(), NOW).is_err(),
                "byte {at}"
            );
        }
        assert_eq!(
            Changes::new(AccountId([1; 32])).insert(&bytes, log.state(), NOW),
            Err(Error::WrongAccount)
        );
        // A clock that was wrong doesn't make it shorter.
        assert_eq!(
            changes.standing(&id, NOW - 5),
            Some(Standing::Waiting { until: NOW + WAITS })
        );
        // The stolen device is gone, and what it wanted, too.
        log.remove(&one, &two.id()).unwrap();
        changes.tidy(log.state(), NOW + WAITS);
        assert_eq!(changes.standing(&id, NOW + WAITS), None);
        assert_eq!(
            changes.insert(&bytes, log.state(), NOW),
            Err(Error::UnknownDevice)
        );
    }
}

//! The log of an account.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::operation::{
    Action, Added, Aim, Author, AuthorKey, Certificate, Change, Device, Info, Server, Signed,
    Signer,
};
use super::operation::{
    fits_name, is_sign_proven, is_transport_proven, prove_sign, prove_transport,
};
use super::state::{State, state_of};
use super::{
    LARGEST_LOG, LARGEST_SIGNED, MOST_DEVICES, MOST_ERAS, MOST_OPERATIONS, MOST_STRIKES,
    MOST_STRIKES_IN_ALL,
};
use crate::bits::Bits;
use crate::channel::Peer;
use crate::history::{History, New, Strike};
use crate::keys::{
    self, AccountKey, BoxSecret, DeviceKeys, RecoveryKey, TransportSecret, may_replace,
};
use crate::wire::{Reader, Writer};
use crate::{AccountId, DeviceId, Error, GroupId, OpHash, Result, base64ed, plain_name};

const WRAP: &str = "byo-account-key-v1";
const PREVIOUS: &str = "byo-account-previous-v1";
const RECOVERY: &str = "byo-recovery-key-v1";
const FILE: &[u8] = b"byo-log-v1\0";

/// Operations whose parents haven't arrived.
const MOST_WAITING: usize = 256;
const LARGEST_WAITING: usize = 4 << 20;
/// Of the parents of a new operation. Others are left for the next one.
const MOST_PARENTS: usize = 200;

/// A stretch of the log. The first one begins with the account, others with someone who got back in with the recovery key. They don't know of
/// each other: what is done in one never changes another one.
#[derive(Clone)]
struct Period {
    start: usize,
    /// The number of the era before.
    after: Option<usize>,
    /// Its own operations, with the first one.
    own: Bits,
    size: usize,
    base: State,
    counts: Bits,
    state: State,
}

#[derive(Clone)]
pub struct Log {
    account: AccountId,
    history: History<Author, Action>,
    periods: Vec<Period>,
    /// The era that this log is seen from.
    view: usize,
    waiting: BTreeMap<OpHash, Signed>,
    waiting_size: usize,
}

impl std::fmt::Debug for Log {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Log({}, {} operations)", self.account, self.len())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Inserted {
    New,
    Known,
    /// Something before it is missing.
    Waiting,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub new: usize,
    pub known: usize,
    pub waiting: usize,
    pub refused: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub hash: OpHash,
    /// None: with the recovery key.
    pub author: Option<DeviceId>,
    pub what: What,
    /// Otherwise, it was taken back.
    pub counts: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    Created,
    /// A new era with this device alone.
    Recovered(DeviceId),
    Added(DeviceId),
    Removed(Vec<DeviceId>),
    Updated(DeviceId),
    Renamed,
    Servers,
    Key,
    Recovery,
    Refused(OpHash),
    Managed(GroupId),
    Unknown,
}

/// Another era than the one that the log is seen from: someone has got back in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Era {
    pub id: OpHash,
    /// The device that began it.
    pub device: Device,
    /// As that one says.
    pub time: u64,
    /// The recovery key was the one that counts in the era before. False if it had been replaced, so someone has used an old one.
    pub current: bool,
}

/// What an operation leads to, if it is allowed.
struct Admitted {
    period: Option<usize>,
    made_by: Vec<usize>,
    strikes: Vec<Strike<Author>>,
}

/// How many operations of a kind an era can have. The rest is for those that matter more.
fn room(action: &Action) -> (usize, usize) {
    let eighths = match action {
        Action::Remove(_) => 8,
        Action::Key { .. } | Action::Refuse(_) => 7,
        _ => 6,
    };
    (MOST_OPERATIONS / 8 * eighths, LARGEST_LOG / 8 * eighths)
}

impl Log {
    pub fn create(
        keys: &DeviceKeys,
        info: &Info,
        recovery: &RecoveryKey,
        name: &str,
        time: u64,
    ) -> Result<Log> {
        let device = Certificate::aimed(keys, info, &AccountId([0; 32]), Aim::New)?;
        let action = Action::Genesis {
            recovery: recovery.public(),
            device,
            name: plain_name(name),
            time,
        };
        let mut log = Self::begin(Signed::new(&Signer::Device(keys), Vec::new(), action)?)?;
        log.new_key(keys)?;
        Ok(log)
    }

    fn begin(signed: Signed) -> Result<Log> {
        let Action::Genesis {
            recovery,
            device,
            name,
            time,
        } = &signed.action
        else {
            return Err(Error::Malformed("the beginning of an account"));
        };
        let first = Device {
            added: Added::First,
            ..device.device().clone()
        };
        if signed.author
            != (Author {
                key: first.id,
                recovery: false,
            })
        {
            return Err(Error::Signature);
        }
        signed.check(&AuthorKey::Device(&first.sign))?;
        let base = State {
            name: name.clone(),
            time: *time,
            era: signed.hash,
            devices: [(first.id, first)].into(),
            removed: Default::default(),
            recovery: recovery.clone(),
            servers: Vec::new(),
            key: None,
            refused: Default::default(),
            managed: Default::default(),
        };
        let mut log = Log {
            account: AccountId(signed.hash.0),
            history: History::default(),
            periods: Vec::new(),
            view: 0,
            waiting: BTreeMap::new(),
            waiting_size: 0,
        };
        log.keep(
            signed,
            Admitted {
                period: None,
                made_by: Vec::new(),
                strikes: Vec::new(),
            },
            None,
            base,
        );
        Ok(log)
    }

    /// The first operation of an era.
    fn keep(&mut self, signed: Signed, admitted: Admitted, after: Option<usize>, base: State) {
        let size = signed.bytes.len();
        let Some(start) = self.push(signed, admitted) else {
            return;
        };
        let mut own = Bits::default();
        own.put(start);
        self.periods.push(Period {
            start,
            after,
            counts: own.clone(),
            own,
            size,
            state: base.clone(),
            base,
        });
    }

    fn push(&mut self, signed: Signed, admitted: Admitted) -> Option<usize> {
        self.history.push(New {
            hash: signed.hash,
            parents: signed.parents,
            bytes: signed.bytes,
            author: signed.author,
            body: signed.action,
            made_by: admitted.made_by,
            strikes: admitted.strikes,
        })
    }

    // What there is.

    pub fn account(&self) -> AccountId {
        self.account
    }

    /// The account in the era that this is seen from.
    pub fn state(&self) -> &State {
        &self.period().state
    }

    fn period(&self) -> &Period {
        &self.periods[self.view]
    }

    /// The account in another era.
    pub fn state_in(&self, era: &OpHash) -> Option<&State> {
        self.find_era(era).map(|at| &self.periods[at].state)
    }

    fn find_era(&self, era: &OpHash) -> Option<usize> {
        self.periods
            .iter()
            .position(|period| period.state.era == *era)
    }

    /// The era that this is seen from, and those before it, newest first.
    fn path(&self) -> Vec<usize> {
        let mut path = vec![self.view];
        while let Some(after) = path.last().and_then(|at| self.periods[*at].after) {
            path.push(after);
        }
        path
    }

    /// Eras that this isn't seen from. Their devices have nothing to do with those of this one.
    pub fn eras(&self) -> Vec<Era> {
        let path = self.path();
        let others = self
            .periods
            .iter()
            .enumerate()
            .filter(|(at, _)| !path.contains(at));
        others
            .filter_map(|(_, period)| {
                let node = self.history.node(period.start);
                let Action::Recover { device, time, .. } = &node.body else {
                    return None;
                };
                let before = &self.periods[period.after?].state;
                Some(Era {
                    id: node.hash,
                    device: Device {
                        added: Added::Recovery,
                        ..device.device().clone()
                    },
                    time: *time,
                    current: before.recovery.sign.id() == node.author.key,
                })
            })
            .collect()
    }

    /// The device of a connection that is in another era, and which one that is. It gets nothing for that, except for what `Sync` is.
    pub fn elsewhere(&self, peer: &Peer) -> Option<OpHash> {
        let others = self
            .periods
            .iter()
            .enumerate()
            .filter(|(at, _)| *at != self.view);
        others
            .rev()
            .find(|(_, period)| period.state.by_peer(peer).is_some())
            .map(|(_, period)| period.state.era)
    }

    /// See the account from another era. For the account of someone else: after both have compared the digits again.
    pub fn view(&mut self, era: &OpHash) -> Result<()> {
        self.view = self.find_era(era).ok_or(Error::Malformed("an era"))?;
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.history.len()
    }

    /// There is always the first operation.
    pub fn is_empty(&self) -> bool {
        false
    }

    pub fn is_member(&self, keys: &DeviceKeys) -> bool {
        self.state().has(keys)
    }

    pub fn history(&self) -> Vec<Entry> {
        let mut path = self.path();
        path.reverse();
        let entries = path.into_iter().flat_map(|at| {
            let period = &self.periods[at];
            period
                .own
                .iter()
                .map(|at| (at, period.counts.has(at)))
                .collect::<Vec<_>>()
        });
        entries
            .map(|(at, counts)| {
                let node = self.history.node(at);
                let what = match &node.body {
                    Action::Genesis { .. } => What::Created,
                    Action::Recover { device, .. } => What::Recovered(device.device().id),
                    Action::Add { device, .. } => What::Added(device.device().id),
                    Action::Remove(devices) => {
                        What::Removed(devices.iter().map(|(device, _)| *device).collect())
                    }
                    Action::Update { device, .. } => What::Updated(*device),
                    Action::Servers(_) => What::Servers,
                    Action::Key { .. } => What::Key,
                    Action::Recovery(_) => What::Recovery,
                    Action::Name(_) => What::Renamed,
                    Action::Refuse(era) => What::Refused(*era),
                    Action::Managed(group) => What::Managed(*group),
                    Action::Unknown { .. } => What::Unknown,
                };
                Entry {
                    hash: node.hash,
                    author: (!node.author.recovery).then_some(node.author.key),
                    what,
                    counts,
                }
            })
            .collect()
    }

    // What others have.

    /// Of all eras, sorted.
    pub fn heads(&self) -> Vec<OpHash> {
        self.history.heads(&self.history.all())
    }

    pub fn since(&self, heads: &[OpHash]) -> Vec<Vec<u8>> {
        self.history
            .since(heads)
            .into_iter()
            .map(<[u8]>::to_vec)
            .collect()
    }

    /// For a device that was removed while it was away: the operation that did it and all before that, so that it learns of it, but of nothing
    /// that came later, such as the names of newer devices. Empty if no operation that counts has removed it, or it is in the account. Anybody can
    /// say that they are this device, so `was_removed` has to be asked first.
    pub fn until_removal(&self, device: &DeviceId) -> Vec<Sync> {
        let Some(at) = self.removal(device) else {
            return Vec::new();
        };
        Sync::parts(
            self.account,
            self.history
                .up_to(at)
                .iter()
                .map(|at| self.history.node(at).bytes.clone()),
        )
    }

    /// Whether the device at the other end was in the account, with these keys, until it was removed.
    pub fn was_removed(&self, peer: &Peer) -> bool {
        let Some(at) = self.removal(&peer.device) else {
            return false;
        };
        let Some(period) = self.periods.iter().find(|period| period.own.has(at)) else {
            return false;
        };
        let before = self.history.node(at).before.clone().both(&period.own);
        let counts = self.history.effective(&before, period.start);
        state_of(&self.history, &period.base, &counts)
            .by_peer(peer)
            .is_some()
    }

    /// If several have removed a device, one is enough: the one that says the least about others.
    fn removal(&self, device: &DeviceId) -> Option<usize> {
        if self.state().devices.contains_key(device) {
            return None;
        }
        let is_removal = |at: &usize| match &self.history.node(*at).body {
            Action::Remove(removed) => removed.iter().any(|(one, _)| one == device),
            _ => false,
        };
        let removals = self
            .path()
            .into_iter()
            .flat_map(|era| self.periods[era].counts.iter())
            .filter(is_removal);
        removals.min_by_key(|at| {
            (
                self.history.node(*at).before.count(),
                self.history.node(*at).hash,
            )
        })
    }

    pub fn missing(&self) -> Vec<OpHash> {
        let mut missing: Vec<OpHash> = self
            .waiting
            .values()
            .flat_map(|signed| &signed.parents)
            .filter(|parent| {
                self.history.find(parent).is_none() && !self.waiting.contains_key(*parent)
            })
            .copied()
            .collect();
        missing.sort();
        missing.dedup();
        missing
    }

    pub fn insert(&mut self, operation: &[u8]) -> Result<Inserted> {
        self.insert_one(operation).map(|(inserted, _)| inserted)
    }

    /// Also how many that had waited for this one were taken.
    fn insert_one(&mut self, operation: &[u8]) -> Result<(Inserted, usize)> {
        let signed = Signed::read(operation)?;
        if self.history.find(&signed.hash).is_some() || self.waiting.contains_key(&signed.hash) {
            return Ok((Inserted::Known, 0));
        }
        if signed.parents.is_empty() {
            return Err(Error::WrongAccount);
        }
        if !self.has_parents(&signed) {
            // They can be asked for again, which is better than keeping whatever someone sends.
            if self.waiting.len() >= MOST_WAITING
                || self.waiting_size + operation.len() > LARGEST_WAITING
            {
                self.waiting.clear();
                self.waiting_size = 0;
            }
            self.waiting_size += operation.len();
            self.waiting.insert(signed.hash, signed);
            return Ok((Inserted::Waiting, 0));
        }
        self.take(signed)?;
        let mut more = 0;
        while let Some(hash) = self
            .waiting
            .values()
            .find(|signed| self.has_parents(signed))
            .map(|signed| signed.hash)
        {
            let Some(signed) = self.waiting.remove(&hash) else {
                break;
            };
            self.waiting_size -= signed.bytes.len();
            more += usize::from(self.take(signed).is_ok());
        }
        Ok((Inserted::New, more))
    }

    fn has_parents(&self, signed: &Signed) -> bool {
        signed
            .parents
            .iter()
            .all(|parent| self.history.find(parent).is_some())
    }

    pub fn insert_all<'a>(&mut self, operations: impl IntoIterator<Item = &'a [u8]>) -> Report {
        let mut report = Report::default();
        for operation in operations {
            match self.insert_one(operation) {
                Ok((Inserted::New, more)) => report.new += 1 + more,
                Ok((Inserted::Known, _)) => report.known += 1,
                Ok((Inserted::Waiting, _)) => {}
                Err(_) => report.refused += 1,
            }
        }
        report.waiting = self.waiting.len();
        report
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut to = Writer::default();
        to.raw(FILE);
        to.raw(&self.state().era.0);
        for bytes in self.history.since(&[]) {
            to.u32(bytes.len() as u32);
            to.raw(bytes);
        }
        to.0
    }

    /// All is checked again, so it can also be from others.
    pub fn from_bytes(bytes: &[u8]) -> Result<Log> {
        if bytes.len() > (LARGEST_LOG + LARGEST_SIGNED) * MOST_ERAS {
            return Err(Error::TooLarge);
        }
        let mut from = Reader::new(bytes, "the log of an account");
        if from.raw(FILE.len())? != FILE {
            return Err(from.wrong());
        }
        let era = OpHash(from.array()?);
        let length = from.u32()? as usize;
        let mut log = Self::begin(Signed::read(from.raw(length)?)?)?;
        while !from.is_empty() {
            let length = from.u32()? as usize;
            if log.insert(from.raw(length)?)? != Inserted::New {
                return Err(Error::Malformed("the log of an account"));
            }
        }
        log.view(&era)?;
        Ok(log)
    }

    /// From all operations, as another device sends them.
    pub(crate) fn assemble(
        account: &AccountId,
        era: &OpHash,
        operations: &[Vec<u8>],
    ) -> Result<Log> {
        let (first, rest) = operations
            .split_first()
            .ok_or(Error::Malformed("the log of an account"))?;
        let mut log = Self::begin(Signed::read(first)?)?;
        if log.account != *account {
            return Err(Error::WrongAccount);
        }
        let report = log.insert_all(rest.iter().map(|operation| &operation[..]));
        if report.refused > 0 || report.waiting > 0 {
            return Err(Error::Malformed("the log of an account"));
        }
        log.view(era)?;
        Ok(log)
    }

    /// Whether some of these were signed with our key, but we don't know them. Then a copy of this device is somewhere, such as from a backup
    /// or a virtual machine, or it was itself set back to an earlier state. Ask before they are inserted.
    pub fn is_from_a_copy<'a>(
        &self,
        me: &DeviceKeys,
        operations: impl IntoIterator<Item = &'a [u8]>,
    ) -> bool {
        let is_ours = |operation: &[u8]| {
            Signed::read(operation).is_ok_and(|signed| {
                signed.author
                    == (Author {
                        key: me.id(),
                        recovery: false,
                    })
                    && self.history.find(&signed.hash).is_none()
                    && signed.check(&AuthorKey::Device(me.sign.public())).is_ok()
            })
        };
        operations.into_iter().any(is_ours)
    }

    pub fn read(account: &AccountId, bytes: &[u8]) -> Result<Log> {
        let log = Self::from_bytes(bytes)?;
        if log.account == *account {
            Ok(log)
        } else {
            Err(Error::WrongAccount)
        }
    }

    // Who may do what.

    /// The operations that have added a device to an era.
    fn made_by(&self, period: &Period, counts: &Bits, device: &DeviceId) -> Vec<usize> {
        if period.base.devices.contains_key(device) {
            return vec![period.start];
        }
        let adds = |at: &usize| matches!(&self.history.node(*at).body, Action::Add { device: added, .. } if added.device().id == *device);
        counts.iter().filter(adds).collect()
    }

    /// Whether this may be done, which only depends on what was before it. So everyone comes to the same answer, whenever they see it.
    fn admit(&self, signed: &Signed) -> Result<(Admitted, State)> {
        let wrong = Error::Malformed("an operation");
        let parents: Vec<usize> = signed
            .parents
            .iter()
            .filter_map(|parent| self.history.find(parent))
            .collect();
        let mut eras = parents.iter().map(|parent| {
            self.periods
                .iter()
                .position(|period| period.own.has(*parent))
        });
        let era = eras.next().flatten().ok_or(wrong.clone())?;
        // Nothing connects two eras.
        if eras.any(|other| other != Some(era)) {
            return Err(wrong);
        }
        let period = &self.periods[era];
        let known = self
            .history
            .closure(&signed.parents)
            .ok_or(wrong.clone())?
            .both(&period.own);
        let (counts, state) = if signed.parents == self.history.heads(&period.own) {
            (period.counts.clone(), period.state.clone())
        } else {
            let counts = self.history.effective(&known, period.start);
            let state = state_of(&self.history, &period.base, &counts);
            (counts, state)
        };

        if signed.author.recovery {
            return self.admit_recovery(signed, era, state);
        }
        let member = state
            .devices
            .get(&signed.author.key)
            .ok_or(Error::NotMember)?;
        signed.check(&AuthorKey::Device(&member.sign))?;
        let (most, largest) = room(&signed.action);
        if period.own.count() >= most || period.size + signed.bytes.len() > largest {
            return Err(Error::Full);
        }
        let strikes = self.admit_action(signed, period, &state, member, &known)?;
        let made_by = self.made_by(period, &counts, &signed.author.key);
        if !strikes.is_empty() {
            let (own, all) = self.history.strikes_in(&signed.author, &period.own);
            if own >= MOST_STRIKES || all >= MOST_STRIKES_IN_ALL {
                return Err(Error::Full);
            }
            if self.history.undermines_itself(&made_by, &strikes) {
                return Err(Error::NotAllowed(
                    "it would undo what has added the device that does it",
                ));
            }
        }
        Ok((
            Admitted {
                period: Some(era),
                made_by,
                strikes,
            },
            state,
        ))
    }

    /// With the recovery key, one can only begin a new era.
    fn admit_recovery(
        &self,
        signed: &Signed,
        era: usize,
        mut state: State,
    ) -> Result<(Admitted, State)> {
        signed.check(&AuthorKey::Recovery(&state.recovery.sign))?;
        let Action::Recover {
            recovery, device, ..
        } = &signed.action
        else {
            return Err(Error::NotAllowed("the recovery key can’t do this"));
        };
        if self.periods.len() >= MOST_ERAS {
            return Err(Error::Full);
        }
        if *device.account() != self.account || device.aim() != Aim::After(state.era) {
            return Err(Error::WrongAccount);
        }
        let device = Device {
            added: Added::Recovery,
            ..device.device().clone()
        };
        let is_that = device.sign.id() == device.id
            || state
                .devices
                .get(&device.id)
                .is_some_and(|known| known.sign == device.sign);
        if !is_that || state.removed.contains(&device.id) {
            return Err(Error::Signature);
        }
        if recovery.sign == state.recovery.sign {
            return Err(Error::NotAllowed(
                "the old recovery key can’t be used again",
            ));
        }
        state.era = signed.hash;
        state.recovery = recovery.clone();
        state.refused.clear();
        state.devices = [(device.id, device)].into();
        // Others have it. It is only here so that the next one gets a higher number.
        if let Some(key) = &mut state.key {
            key.clean = false;
        }
        Ok((
            Admitted {
                period: Some(era),
                made_by: Vec::new(),
                strikes: Vec::new(),
            },
            state,
        ))
    }

    fn admit_action(
        &self,
        signed: &Signed,
        period: &Period,
        state: &State,
        member: &Device,
        known: &Bits,
    ) -> Result<Vec<Strike<Author>>> {
        let me = member.id;
        if member.shared {
            // Whoever sits in front of a TV can give it a name, but not add their own devices.
            match &signed.action {
                Action::Update { device, change, .. }
                    if *device == me && change.shared != Some(false) => {}
                _ => {
                    return Err(Error::NotAllowed(
                        "a shared device can’t change the account",
                    ));
                }
            }
        }
        // What was before the era can't be changed any more.
        let before = &self.history.node(period.start).before;
        match &signed.action {
            Action::Genesis { .. } | Action::Recover { .. } => {
                return Err(Error::Malformed("an operation"));
            }
            Action::Add {
                device: certificate,
                ..
            } => {
                let device = certificate.device();
                if *certificate.account() != self.account
                    || certificate.aim() != Aim::Era(state.era)
                {
                    return Err(Error::WrongAccount);
                }
                if !self.is_theirs(before, certificate) {
                    return Err(Error::Signature);
                }
                if state.removed.contains(&device.id) {
                    return Err(Error::NotAllowed(
                        "this device was removed, and needs new keys",
                    ));
                }
                if state.devices.contains_key(&device.id)
                    || state.by_transport(&device.transport).is_some()
                {
                    return Err(Error::NotAllowed("this device is there already"));
                }
                if state.devices.len() >= MOST_DEVICES {
                    return Err(Error::Full);
                }
            }
            Action::Remove(devices) => {
                let mut strikes = Vec::new();
                for (device, last) in devices {
                    if !state.devices.contains_key(device) && !state.removed.contains(device) {
                        return Err(Error::UnknownDevice);
                    }
                    let mut keep = before.clone();
                    keep.put(period.start);
                    if let Some(last) = last {
                        let last = self
                            .history
                            .find(last)
                            .filter(|at| known.has(*at))
                            .ok_or(Error::Malformed("an operation"))?;
                        keep.add(&self.history.up_to(last));
                    }
                    strikes.push(Strike {
                        author: Author {
                            key: *device,
                            recovery: false,
                        },
                        keep,
                    });
                }
                return Ok(strikes);
            }
            Action::Update {
                device,
                transport,
                sign,
                box_key,
                ..
            } => {
                let target = state.devices.get(device).ok_or(Error::UnknownDevice)?;
                if *device != me && (transport.is_some() || sign.is_some() || box_key.is_some()) {
                    return Err(Error::NotAllowed(
                        "only the device itself can exchange its keys",
                    ));
                }
                if let Some((key, proof)) = transport {
                    if !is_transport_proven(key, proof, &self.account, device) {
                        return Err(Error::Signature);
                    }
                    if state.by_transport(key).is_some() {
                        return Err(Error::NotAllowed("this key is in use"));
                    }
                }
                if box_key
                    .as_ref()
                    .is_some_and(|key| !may_replace(target.box_key.suite(), key.suite()))
                {
                    return Err(Error::Weaker);
                }
                if let Some((key, proof)) = sign {
                    if !may_replace(target.sign.suite(), key.suite()) {
                        return Err(Error::Weaker);
                    }
                    if !is_sign_proven(key, proof, &self.account, device) {
                        return Err(Error::Signature);
                    }
                    if *key == target.sign {
                        return Err(Error::NotAllowed("this key is in use"));
                    }
                    // Whoever got the old one can't pretend later that something was done before.
                    let mut keep = before.clone();
                    keep.add(&self.history.closure(&signed.parents).unwrap_or_default());
                    return Ok(vec![Strike {
                        author: signed.author,
                        keep,
                    }]);
                }
            }
            Action::Key {
                generation, check, ..
            } => {
                let fits = match &state.key {
                    None => *generation == 1,
                    Some(key) => {
                        key.generation.checked_add(1) == Some(*generation)
                            || (*generation == key.generation && *check == key.check)
                    }
                };
                if !fits {
                    return Err(Error::Malformed("a key"));
                }
            }
            Action::Recovery(recovery) => {
                if recovery.sign == state.recovery.sign {
                    return Err(Error::NotAllowed("this is the recovery key already"));
                }
            }
            Action::Servers(_)
            | Action::Name(_)
            | Action::Refuse(_)
            | Action::Managed(_)
            | Action::Unknown { .. } => {}
        }
        Ok(Vec::new())
    }

    /// Whether the key of a certificate is that of the device that it names: its first one, or one for which it was exchanged before an era.
    fn is_theirs(&self, before: &Bits, certificate: &Certificate) -> bool {
        let device = certificate.device();
        let exchanged = |at: usize| {
            matches!(&self.history.node(at).body,
                Action::Update { device: one, sign: Some((key, _)), .. } if *one == device.id && *key == device.sign)
        };
        certificate.is_first() || before.iter().any(exchanged)
    }

    /// Adds an operation if it is allowed. Its parents have to be there.
    fn take(&mut self, signed: Signed) -> Result<()> {
        let (admitted, state) = self.admit(&signed)?;
        let Some(era) = admitted.period else {
            return Err(Error::Malformed("an operation"));
        };
        if signed.author.recovery {
            self.keep(signed, admitted, Some(era), state);
            return Ok(());
        }
        let size = signed.bytes.len();
        if let Some(at) = self.push(signed, admitted) {
            let period = &mut self.periods[era];
            period.own.put(at);
            period.size += size;
            period.counts = self.history.effective(&period.own, period.start);
            period.state = state_of(&self.history, &period.base, &period.counts);
        }
        Ok(())
    }

    // Doing something.

    fn append(&mut self, by: &Signer, action: Action) -> Result<()> {
        let mut parents = self.history.heads(&self.period().own);
        parents.truncate(MOST_PARENTS);
        self.take(Signed::new(by, parents, action)?)
    }

    fn act(&mut self, me: &DeviceKeys, action: Action) -> Result<()> {
        if !self.is_member(me) {
            return Err(Error::NotMember);
        }
        self.append(&Signer::Device(me), action)
    }

    /// Does several things, or nothing if one of them can't be done.
    fn all_or_nothing<T>(&mut self, todo: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let mut log = self.clone();
        let done = todo(&mut log)?;
        *self = log;
        Ok(done)
    }

    pub fn add(&mut self, me: &DeviceKeys, new: &Certificate, shared: bool) -> Result<()> {
        if self
            .state()
            .devices
            .get(&new.device().id)
            .is_some_and(|there| there.sign == new.device().sign)
        {
            return if self.is_member(me) {
                Ok(())
            } else {
                Err(Error::NotMember)
            };
        }
        self.all_or_nothing(|log| {
            log.act(
                me,
                Action::Add {
                    device: new.clone(),
                    shared,
                },
            )?;
            log.tidy(me).map(|_| ())
        })
    }

    pub fn remove(&mut self, me: &DeviceKeys, device: &DeviceId) -> Result<()> {
        let author = Author {
            key: *device,
            recovery: false,
        };
        let last = self
            .history
            .last_by(&author, &self.period().counts)
            .map(|at| self.history.node(at).hash);
        self.remove_since(me, device, last)
    }

    pub fn remove_since(
        &mut self,
        me: &DeviceKeys,
        device: &DeviceId,
        last: Option<OpHash>,
    ) -> Result<()> {
        self.all_or_nothing(|log| {
            log.act(me, Action::Remove(vec![(*device, last)]))?;
            // Whoever has left can't make a key for the others. They do that when they see it.
            if log.is_member(me) {
                log.tidy(me).map(|_| ())
            } else {
                Ok(())
            }
        })
    }

    pub fn update(&mut self, me: &DeviceKeys, device: &DeviceId, change: &Change) -> Result<()> {
        let mut change = change.clone();
        change.name = change.name.map(|name| plain_name(&name));
        change.system = change.system.map(|system| plain_name(&system));
        if change.name.as_deref().is_some_and(|name| !fits_name(name)) {
            return Err(Error::Name);
        }
        self.all_or_nothing(|log| {
            log.act(
                me,
                Action::Update {
                    device: *device,
                    change,
                    transport: None,
                    sign: None,
                    box_key: None,
                },
            )?;
            // It has the key of the account if it is shared now.
            log.tidy(me).map(|_| ())
        })
    }

    pub fn new_transport(&mut self, me: &DeviceKeys, new: &TransportSecret) -> Result<()> {
        let transport = Some((new.id(), prove_transport(new, &self.account, &me.id())));
        self.act(
            me,
            Action::Update {
                device: me.id(),
                change: Change::default(),
                transport,
                sign: None,
                box_key: None,
            },
        )
    }

    pub fn new_keys(&mut self, me: &DeviceKeys, new: &DeviceKeys) -> Result<()> {
        if new.id() != me.id() {
            return Err(Error::UnknownDevice);
        }
        let sign = Some((new.sign.public().clone(), prove_sign(new, &self.account)));
        let box_key = Some(new.box_key.public().clone());
        // This is the last time that it can be opened.
        let previous = self.key(me).ok();
        self.all_or_nothing(|log| {
            log.act(
                me,
                Action::Update {
                    device: me.id(),
                    change: Change::default(),
                    transport: None,
                    sign,
                    box_key,
                },
            )?;
            // Without that, someone else has to make a new one, or what was sealed until now would be lost here.
            if previous.is_some() {
                log.make_key(new, previous)
            } else {
                Ok(())
            }
        })
    }

    pub fn rename(&mut self, me: &DeviceKeys, name: &str) -> Result<()> {
        self.act(me, Action::Name(plain_name(name)))
    }

    pub fn set_servers(&mut self, me: &DeviceKeys, servers: &[Server]) -> Result<()> {
        self.act(me, Action::Servers(servers.to_vec()))
    }

    /// The old one still can begin a new era from before this, but all who see this know that it is an old one.
    pub fn set_recovery(&mut self, me: &DeviceKeys, new: &RecoveryKey) -> Result<()> {
        self.all_or_nothing(|log| {
            log.act(me, Action::Recovery(new.public()))?;
            log.tidy(me).map(|_| ())
        })
    }

    /// Begins a new era with this device alone, and with another recovery key. All others have to rejoin.
    pub fn recover(
        &mut self,
        key: &RecoveryKey,
        new: &RecoveryKey,
        keys: &DeviceKeys,
        info: &Info,
        time: u64,
    ) -> Result<()> {
        let public = key.public();
        let fits = |at: &usize| self.periods[*at].state.recovery.sign == public.sign;
        let era = std::iter::once(self.view)
            .chain((0..self.periods.len()).rev())
            .find(fits)
            .ok_or(Error::OtherRecovery)?;
        self.all_or_nothing(|log| {
            log.view = era;
            let before = log.state().era;
            let device = Certificate::aimed(keys, info, &log.account, Aim::After(before))?;
            log.append(
                &Signer::Recovery(key),
                Action::Recover {
                    recovery: new.public(),
                    device,
                    time,
                },
            )?;
            log.view = log.periods.len() - 1;
            let check = log.state().key.as_ref().map(|key| key.check);
            let previous = check.and_then(|check| log.open_key(key.box_secret(), &check));
            log.make_key(keys, previous)
        })
    }

    /// What a device signs that is in another era, so that one of that era can add it. Only after someone has agreed in front of it.
    pub fn rejoin(&self, me: &DeviceKeys, info: &Info, era: &OpHash) -> Result<Certificate> {
        let at = self.find_era(era).ok_or(Error::Malformed("an era"))?;
        let certificate = Certificate::new(me, info, &self.account, era)?;
        if !self.is_theirs(
            &self.history.node(self.periods[at].start).before,
            &certificate,
        ) {
            return Err(Error::NotAllowed(
                "this device has exchanged its keys since then, and has to be added like a new one",
            ));
        }
        Ok(certificate)
    }

    /// After it was added there: see the account from that era.
    pub fn enter(&mut self, me: &DeviceKeys, era: &OpHash) -> Result<()> {
        let at = self
            .find_era(era)
            .filter(|at| self.periods[*at].state.has(me))
            .ok_or(Error::NotMember)?;
        self.view = at;
        Ok(())
    }

    /// “This Wasn’t Me”.
    pub fn refuse(&mut self, me: &DeviceKeys, era: &OpHash) -> Result<()> {
        self.find_era(era).ok_or(Error::Malformed("an era"))?;
        if self
            .state()
            .refused
            .get(era)
            .is_some_and(|refused| refused.contains(&me.id()))
        {
            return Ok(());
        }
        self.act(me, Action::Refuse(*era))
    }

    /// This account is that of a child in a group. Right after `group::Group::accept` with that role, so that devices that don't have the group yet
    /// know it, too.
    pub fn set_managed(&mut self, me: &DeviceKeys, group: &GroupId) -> Result<()> {
        if self.is_member(me) && self.state().managed.contains(group) {
            Ok(())
        } else {
            self.act(me, Action::Managed(*group))
        }
    }

    // The key of the account.

    pub fn tidy(&mut self, me: &DeviceKeys) -> Result<bool> {
        let state = self.state();
        let device = state.devices.get(&me.id()).ok_or(Error::NotMember)?;
        if device.shared {
            return Ok(false);
        }
        let own = me.box_key.public().id();
        let Some(key) = state.key.clone().filter(|key| key.clean) else {
            self.new_key(me)?;
            return Ok(true);
        };
        let Ok(opened) = self.key(me) else {
            // If nobody has given it to us yet, someone will. But what we got can't be opened, so whoever made it wants to keep us out.
            if key.missing.contains(&own) {
                return Ok(false);
            }
            self.new_key(me)?;
            return Ok(true);
        };
        if key.missing.is_empty() {
            return Ok(false);
        }
        let mut wrapped = Vec::new();
        for holder in self.state().key_holders() {
            if key.missing.contains(&holder.id()) {
                wrapped.push((holder.id(), keys::wrap(holder, WRAP, &opened.to_bytes())?));
            }
        }
        wrapped.sort();
        self.act(
            me,
            Action::Key {
                generation: key.generation,
                check: key.check,
                wrapped,
                previous: None,
            },
        )?;
        Ok(true)
    }

    fn new_key(&mut self, me: &DeviceKeys) -> Result<()> {
        let previous = self.key(me).ok();
        self.make_key(me, previous)
    }

    fn make_key(&mut self, me: &DeviceKeys, previous: Option<AccountKey>) -> Result<()> {
        let state = self.state();
        let generation = state
            .key
            .as_ref()
            .map_or(Some(1), |key| key.generation.checked_add(1))
            .ok_or(Error::Full)?;
        let key = AccountKey::generate(&self.account, generation);
        let bytes = key.to_bytes();
        let mut wrapped = Vec::new();
        for holder in state.key_holders() {
            wrapped.push((holder.id(), keys::wrap(holder, WRAP, &bytes)?));
        }
        wrapped.sort();
        wrapped.dedup_by_key(|(whom, _)| *whom);
        let previous = previous
            .map(|previous| key.seal(PREVIOUS, &previous.to_bytes()))
            .transpose()?;
        self.act(
            me,
            Action::Key {
                generation,
                check: key.check,
                wrapped,
                previous,
            },
        )
    }

    /// Keys in this era and those before it. Those of others are none of our business.
    fn key_operations(&self) -> impl Iterator<Item = &Action> {
        let own = self.path().into_iter().flat_map(move |at| {
            self.periods[at]
                .own
                .iter()
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
        });
        own.map(move |at| &self.history.node(at).body)
            .filter(|action| matches!(action, Action::Key { .. }))
    }

    fn open_key(&self, with: &BoxSecret, wanted: &[u8; 32]) -> Option<AccountKey> {
        let own = with.public().id();
        self.key_operations().find_map(|action| {
            let Action::Key { check, wrapped, .. } = action else {
                return None;
            };
            let (_, sealed) = wrapped
                .iter()
                .find(|(whom, _)| check == wanted && *whom == own)?;
            self.unwrap_key(with, sealed)
                .filter(|key| key.check == *wanted)
        })
    }

    fn unwrap_key(&self, with: &BoxSecret, sealed: &[u8]) -> Option<AccountKey> {
        let bytes = keys::unwrap(with, WRAP, sealed).ok()?;
        AccountKey::from_bytes(&self.account, &bytes).ok()
    }

    /// The current one.
    pub fn key(&self, me: &DeviceKeys) -> Result<AccountKey> {
        if !self.is_member(me) {
            return Err(Error::NotMember);
        }
        let check = self.state().key.as_ref().ok_or(Error::NoKey)?.check;
        self.open_key(&me.box_key, &check).ok_or(Error::NoKey)
    }

    /// All that this device can get at, newest first, for what was sealed earlier.
    pub fn keys(&self, me: &DeviceKeys) -> Vec<AccountKey> {
        let own = me.box_key.public().id();
        let mut found: BTreeMap<[u8; 32], AccountKey> = BTreeMap::new();
        // Newest first, so each key is there before the operation with the one before it is looked at.
        for action in self.key_operations() {
            let Action::Key {
                check,
                wrapped,
                previous,
                ..
            } = action
            else {
                continue;
            };
            if !found.contains_key(check)
                && let Some((_, sealed)) = wrapped.iter().find(|(whom, _)| *whom == own)
                && let Some(key) = self
                    .unwrap_key(&me.box_key, sealed)
                    .filter(|key| key.check == *check)
            {
                found.insert(key.check, key);
            }
            if let Some(key) = found.get(check)
                && let Some(previous) = previous
                && let Ok(bytes) = key.open(PREVIOUS, previous).map(Zeroizing::new)
                && let Ok(older) = AccountKey::from_bytes(&self.account, &bytes)
            {
                found.entry(older.check).or_insert(older);
            }
        }
        let mut keys: Vec<AccountKey> = found.into_values().collect();
        keys.sort_by_key(|key| std::cmp::Reverse((key.generation, key.check)));
        keys
    }

    // The recovery key.

    /// For all other devices of one's own, so that each of them can make pieces of it later.
    pub fn share_recovery(
        &self,
        me: &DeviceKeys,
        key: &RecoveryKey,
    ) -> Result<Vec<(DeviceId, Vec<u8>)>> {
        if key.public() != self.state().recovery {
            return Err(Error::OtherRecovery);
        }
        let others = self
            .state()
            .devices
            .values()
            .filter(|device| device.id != me.id() && !device.shared);
        others
            .map(|device| {
                Ok((
                    device.id,
                    keys::seal(me, &device.box_key, RECOVERY, &key.to_bytes()[..])?,
                ))
            })
            .collect()
    }

    pub fn open_recovery(&self, me: &DeviceKeys, sealed: &[u8]) -> Result<RecoveryKey> {
        let opened = keys::open(&me.box_key, RECOVERY, sealed)?;
        let from = self
            .state()
            .devices
            .get(&opened.claims())
            .filter(|device| !device.shared)
            .ok_or(Error::UnknownDevice)?;
        let bytes = Zeroizing::new(opened.verify(&from.sign)?);
        let seed = bytes
            .first_chunk::<32>()
            .filter(|_| bytes.len() == 32)
            .ok_or(Error::Malformed("a recovery key"))?;
        let key = RecoveryKey::from_bytes(seed);
        if key.public() == self.state().recovery {
            Ok(key)
        } else {
            Err(Error::OtherRecovery)
        }
    }
}

/// An operation in JSON.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Packed(#[serde(with = "base64ed")] pub Vec<u8>);

/// What two devices say to each other so that both have the same log. Each sends `Heads`, and answers those of the other.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Sync {
    Heads {
        account: AccountId,
        heads: Vec<OpHash>,
    },
    Operations {
        account: AccountId,
        operations: Vec<Packed>,
        more: bool,
    },
}

impl Sync {
    /// So that it fits a frame after it has become JSON.
    const LARGEST_PART: usize = 512 << 10;

    pub fn heads(log: &Log) -> Sync {
        let mut heads = log.heads();
        heads.truncate(MOST_OPERATIONS);
        Sync::Heads {
            account: log.account,
            heads,
        }
    }

    pub fn answers(log: &Log, heads: &[OpHash]) -> Vec<Sync> {
        Self::parts(log.account, log.since(heads))
    }

    fn parts(account: AccountId, all: impl IntoIterator<Item = Vec<u8>>) -> Vec<Sync> {
        let mut parts = vec![Vec::new()];
        let mut size = 0;
        for operation in all {
            if size + operation.len() > Self::LARGEST_PART && size > 0 {
                parts.push(Vec::new());
                size = 0;
            }
            size += operation.len();
            if let Some(part) = parts.last_mut() {
                part.push(Packed(operation));
            }
        }
        let count = parts.len();
        let parts = parts.into_iter().enumerate();
        parts
            .map(|(at, operations)| Sync::Operations {
                account,
                operations,
                more: at + 1 < count,
            })
            .collect()
    }

    /// Adds what came. `Heads` have nothing to add.
    pub fn take(&self, log: &mut Log) -> Result<Report> {
        match self {
            Sync::Heads { account, .. } | Sync::Operations { account, .. }
                if *account != log.account =>
            {
                Err(Error::WrongAccount)
            }
            Sync::Heads { .. } => Ok(Report::default()),
            Sync::Operations { operations, .. } => {
                Ok(log.insert_all(operations.iter().map(|operation| &operation.0[..])))
            }
        }
    }
}

//! What an account is like once it is clear which operations count.

use std::collections::{BTreeMap, BTreeSet};

use super::operation::{Action, Added, Author, Device, Server};
use crate::bits::Bits;
use crate::channel::Peer;
use crate::history::History;
use crate::keys::{BoxPublic, DeviceKeys, RecoveryPublic};
use crate::{BoxId, DeviceId, GroupId, OpHash, TransportId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub name: String,
    /// When the account was made, as its first device says, in seconds since 1970.
    pub time: u64,
    /// The operation that began this era: the first one, or that of whoever got back in.
    pub era: OpHash,
    pub devices: BTreeMap<DeviceId, Device>,
    /// They never come back.
    pub removed: BTreeSet<DeviceId>,
    pub recovery: RecoveryPublic,
    pub servers: Vec<Server>,
    pub key: Option<KeyState>,
    /// Later eras, and who has said “This Wasn’t Me” about them.
    pub refused: BTreeMap<OpHash, BTreeSet<DeviceId>>,
    /// The groups in which this is the account of a child, or was once: see `group::Groups::need`.
    pub managed: BTreeSet<GroupId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyState {
    pub generation: u32,
    pub check: [u8; 32],
    /// Only those have it who are still in the account.
    pub clean: bool,
    /// Who doesn’t have it yet.
    pub missing: Vec<BoxId>,
}

impl State {
    /// The device at the other end of a connection. All of its keys have to be those of the account.
    pub fn by_peer(&self, peer: &Peer) -> Option<&Device> {
        self.devices
            .get(&peer.device)
            .filter(|device| device.sign == peer.sign && device.transport == peer.transport)
    }

    /// Whom to expect at an address. Whether it is them is another question.
    pub fn by_transport(&self, transport: &TransportId) -> Option<&Device> {
        self.devices
            .values()
            .find(|device| device.transport == *transport)
    }

    pub(crate) fn has(&self, keys: &DeviceKeys) -> bool {
        self.devices
            .get(&keys.id())
            .is_some_and(|device| device.sign == *keys.sign.public())
    }

    /// Everyone who gets the key of the account: own devices that nobody else uses, and the recovery key.
    pub(crate) fn key_holders(&self) -> impl Iterator<Item = &BoxPublic> {
        let own = self
            .devices
            .values()
            .filter(|device| !device.shared)
            .map(|device| &device.box_key);
        own.chain([&self.recovery.box_key])
    }
}

/// Of several values that nobody has replaced, the one with the lowest hash. Operations have to be offered from the newest to the oldest.
struct Race<T> {
    older: Bits,
    best: Option<(OpHash, T)>,
}

impl<T> Default for Race<T> {
    fn default() -> Self {
        Self {
            older: Bits::default(),
            best: None,
        }
    }
}

impl<T> Race<T> {
    fn offer(&mut self, history: &History<Author, Action>, at: usize, value: T) {
        if self.older.has(at) {
            return;
        }
        let node = history.node(at);
        self.older.add(&node.before);
        if self.best.as_ref().is_none_or(|(hash, _)| node.hash < *hash) {
            self.best = Some((node.hash, value));
        }
    }

    fn or(self, before: T) -> T {
        self.best.map_or(before, |(_, value)| value)
    }
}

/// What others wrote about one device.
#[derive(Default)]
struct Draft {
    /// The whole device, if it was added.
    whole: Race<Device>,
    name: Race<String>,
    kind: Race<String>,
    system: Race<String>,
    shared: Race<bool>,
    transport: Race<TransportId>,
    sign: Race<crate::keys::SignPublic>,
    box_key: Race<BoxPublic>,
}

/// The state after some operations of an era. `base` is how it began.
pub(super) fn state_of(history: &History<Author, Action>, base: &State, counts: &Bits) -> State {
    let mut state = base.clone();
    let mut drafts: BTreeMap<DeviceId, Draft> = BTreeMap::new();
    let (mut name, mut servers, mut recovery) = (Race::default(), Race::default(), Race::default());
    // The highest generation, and of two that were made at once the lower one.
    let mut key: Option<(u32, [u8; 32])> = state.key.take().map(|key| (key.generation, key.check));
    let order: Vec<usize> = counts.iter().collect();
    for at in order.iter().copied().rev() {
        let node = history.node(at);
        match &node.body {
            Action::Add { device, shared } => {
                let device = Device {
                    shared: *shared,
                    added: Added::Device(node.author.key),
                    ..device.device().clone()
                };
                drafts
                    .entry(device.id)
                    .or_default()
                    .whole
                    .offer(history, at, device);
            }
            Action::Remove(devices) => state
                .removed
                .extend(devices.iter().map(|(device, _)| *device)),
            Action::Update {
                device,
                change,
                transport,
                sign,
                box_key,
            } => {
                let draft = drafts.entry(*device).or_default();
                if let Some(value) = &change.name {
                    draft.name.offer(history, at, value.clone());
                }
                if let Some(value) = &change.kind {
                    draft.kind.offer(history, at, value.clone());
                }
                if let Some(value) = &change.system {
                    draft.system.offer(history, at, value.clone());
                }
                if let Some(value) = change.shared {
                    draft.shared.offer(history, at, value);
                }
                if let Some((value, _)) = transport {
                    draft.transport.offer(history, at, *value);
                }
                if let Some((value, _)) = sign {
                    draft.sign.offer(history, at, value.clone());
                }
                if let Some(value) = box_key {
                    draft.box_key.offer(history, at, value.clone());
                }
            }
            Action::Servers(value) => servers.offer(history, at, value.clone()),
            Action::Name(value) => name.offer(history, at, value.clone()),
            Action::Recovery(value) => recovery.offer(history, at, value.clone()),
            Action::Key {
                generation, check, ..
            } => {
                let better = key.is_none_or(|(most, lowest)| {
                    *generation > most || (*generation == most && *check < lowest)
                });
                if better {
                    key = Some((*generation, *check));
                }
            }
            Action::Refuse(era) => {
                state
                    .refused
                    .entry(*era)
                    .or_default()
                    .insert(node.author.key);
            }
            Action::Managed(group) => {
                state.managed.insert(*group);
            }
            // Those that begin an era are in `base`.
            Action::Genesis { .. } | Action::Recover { .. } | Action::Unknown { .. } => {}
        }
    }
    state.name = name.or(state.name);
    state.servers = servers.or(state.servers);
    state.recovery = recovery.or(state.recovery);

    for (id, draft) in drafts {
        let Some(device) = draft
            .whole
            .best
            .map(|(_, device)| device)
            .or_else(|| state.devices.get(&id).cloned())
        else {
            continue;
        };
        let device = Device {
            name: draft.name.or(device.name),
            kind: draft.kind.or(device.kind),
            system: draft.system.or(device.system),
            shared: draft.shared.or(device.shared),
            transport: draft.transport.or(device.transport),
            sign: draft.sign.or(device.sign),
            box_key: draft.box_key.or(device.box_key),
            id,
            added: device.added,
        };
        state.devices.insert(id, device);
    }
    state.devices.retain(|id, _| !state.removed.contains(id));

    state.key =
        key.map(|(generation, check)| key_state(history, &state, &order, generation, check));
    state
}

fn key_state(
    history: &History<Author, Action>,
    state: &State,
    order: &[usize],
    generation: u32,
    check: [u8; 32],
) -> KeyState {
    let holders: BTreeSet<BoxId> = state.key_holders().map(BoxPublic::id).collect();
    let mut have = BTreeSet::new();
    let mut clean = false;
    let mut trusted = true;
    for at in order {
        let node = history.node(*at);
        if let Action::Key {
            check: one,
            wrapped,
            ..
        } = &node.body
            && *one == check
        {
            // At least one, as that of an earlier era isn't clean.
            clean = true;
            // Who has made it knows it, whoever it is wrapped for.
            trusted &= state
                .devices
                .get(&node.author.key)
                .is_some_and(|device| !device.shared);
            have.extend(wrapped.iter().map(|(whom, _)| *whom));
        }
    }
    let clean = clean && trusted && have.is_subset(&holders);
    KeyState {
        generation,
        check,
        clean,
        missing: holders.difference(&have).copied().collect(),
    }
}

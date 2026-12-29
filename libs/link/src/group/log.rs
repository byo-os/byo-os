//! The log of a group.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::operation::{About, Action, Author, Card, Rule, Signed, fits};
use super::state::{Body, Invited, Member, Name, Past, State, ordinary, power, state_of};
use super::{
    LARGEST_LOG, MOST_DEVICES, MOST_DEVICES_EACH, MOST_EACH, MOST_MEMBERS, MOST_OPERATIONS,
    MOST_QUESTIONS,
};
use super::{MOST_STRIKES, MOST_STRIKES_IN_ALL};
use crate::account::{Inserted, LARGEST_SIGNED, Packed, Report};
use crate::bits::Bits;
use crate::channel::Peer;
use crate::grants::{Answer, Kind, Role};
use crate::history::{Also, New, Strike};
use crate::keys::{self, AccountKey, DeviceKeys, may_replace};
use crate::wire::{Reader, Writer};
use crate::{AccountId, BoxId, DeviceId, Error, GroupId, OpHash, Result, plain_name};

const WRAP: &str = "byo-group-key-v1";
const PREVIOUS: &str = "byo-group-previous-v1";
const FILE: &[u8] = b"byo-group-log-v1\0";

/// Operations whose parents haven't arrived.
const MOST_WAITING: usize = 256;
const LARGEST_WAITING: usize = 4 << 20;
const MOST_PARENTS: usize = 200;
/// For how many a key is wrapped in one operation. For more, there are several.
const WRAPPED_AT_ONCE: usize = 64;

const NOT_ORGANIZER: Error = Error::NotAllowed("only an organizer can do this");
const NOT_ADULT: Error = Error::NotAllowed("only an adult can do this");

/// Who does something here: this device, for its account.
#[derive(Clone, Copy)]
pub struct Me<'a> {
    pub keys: &'a DeviceKeys,
    pub account: AccountId,
}

#[derive(Clone)]
pub struct Group {
    id: GroupId,
    past: Past,
    size: usize,
    counts: Bits,
    state: State,
    waiting: BTreeMap<OpHash, Signed>,
    waiting_size: usize,
}

impl std::fmt::Debug for Group {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Group({}, {} operations)", self.id, self.len())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub hash: OpHash,
    pub account: AccountId,
    pub device: DeviceId,
    pub what: What,
    /// Otherwise, it was taken back.
    pub counts: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    Created,
    Invited(AccountId, Role),
    Joined(Role),
    Role(AccountId, Role),
    Left,
    Removed(AccountId),
    Renamed(String),
    /// Whether adults may invite others.
    Open(bool),
    Devices,
    Key,
    Limit(AccountId, Rule, Answer),
    Asked(Rule, About),
    Decided(AccountId, Rule, About, bool),
    Unknown,
}

/// What an operation leads to, if it is allowed.
struct Admitted {
    made_by: Vec<usize>,
    also: Option<Also<Name>>,
    strikes: Vec<Strike<Name>>,
    replaces: bool,
    lowers: bool,
}

/// How many operations of a kind there can be. The rest is for those that matter more.
fn room(action: &Action) -> (usize, usize) {
    let quarters = match action {
        Action::Remove(_) | Action::Role { .. } | Action::Leave | Action::Key { .. } => 4,
        // Of a device.
        Action::Devices { add, .. } if add.is_empty() => 4,
        _ => 3,
    };
    (MOST_OPERATIONS / 4 * quarters, LARGEST_LOG / 4 * quarters)
}

/// Keys of accounts and groups can't be mistaken for each other, as both are bound to an ID that is a hash.
fn key_scope(id: &GroupId) -> AccountId {
    AccountId(id.0)
}

impl Group {
    /// `shown` is how the others see one's own name, and `others` how many more devices one has.
    pub fn create(
        me: Me,
        kind: Kind,
        name: &str,
        shown: &str,
        others: u16,
        time: u64,
    ) -> Result<Group> {
        if kind == Kind::List {
            return Err(Error::NotAllowed("a list isn’t shared"));
        }
        let card = Card::new(me.keys, &me.account, &GroupId([0; 32]), false);
        let (name, shown) = (plain_name(name), plain_name(shown));
        let action = Action::Genesis {
            kind,
            name,
            shown,
            card,
            others,
            time,
        };
        let mut group = Self::begin(Signed::new(me.keys, &me.account, Vec::new(), action)?)?;
        group.tidy(me)?;
        Ok(group)
    }

    fn begin(signed: Signed) -> Result<Group> {
        let Action::Genesis { card, .. } = &signed.action else {
            return Err(Error::Malformed("the beginning of a group"));
        };
        if card.device != signed.author.device || card.shared {
            return Err(Error::Signature);
        }
        signed.check(&card.sign)?;
        card.check(&GroupId([0; 32]), &signed.author.account)?;
        let (id, size) = (GroupId(signed.hash.0), signed.bytes.len());
        let mut past = Past::default();
        let author = signed.author;
        let new = New {
            hash: signed.hash,
            parents: Vec::new(),
            bytes: signed.bytes,
            author: Name::Device(author.account, author.device),
            body: Body {
                author: author.account,
                action: signed.action,
                replaces: true,
                lowers: false,
            },
            made_by: Vec::new(),
            strikes: Vec::new(),
        };
        past.push(new);
        let counts = past.all();
        let state = state_of(&past, &counts);
        Ok(Group {
            id,
            past,
            size,
            counts,
            state,
            waiting: BTreeMap::new(),
            waiting_size: 0,
        })
    }

    // What there is.

    pub fn id(&self) -> GroupId {
        self.id
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn len(&self) -> usize {
        self.past.len()
    }

    /// There is always the first operation.
    pub fn is_empty(&self) -> bool {
        false
    }

    /// Whether this device can do something here.
    pub fn is_member(&self, me: Me) -> bool {
        self.card(me).is_some()
    }

    fn card(&self, me: Me) -> Option<&Card> {
        let card = self
            .state
            .members
            .get(&me.account)?
            .devices
            .get(&me.keys.id())?;
        (card.sign == *me.keys.sign.public()).then_some(card)
    }

    pub fn history(&self) -> Vec<Entry> {
        let entry = |at: usize| {
            let node = self.past.node(at);
            let Name::Device(account, device) = node.author else {
                return None;
            };
            let what = match &node.body.action {
                Action::Genesis { .. } => What::Created,
                Action::Invite { account, role, .. } => What::Invited(*account, *role),
                Action::Accept { role, .. } => What::Joined(*role),
                Action::Role { account, role } => What::Role(*account, *role),
                Action::Leave => What::Left,
                Action::Remove(account) => What::Removed(*account),
                Action::Rename(name) => What::Renamed(name.clone()),
                Action::Open(open) => What::Open(*open),
                Action::Devices { .. } => What::Devices,
                Action::Key { .. } => What::Key,
                Action::Limit {
                    child,
                    rule,
                    answer,
                } => What::Limit(*child, *rule, *answer),
                Action::Ask { rule, about, .. } => What::Asked(*rule, *about),
                Action::Decide {
                    child,
                    rule,
                    about,
                    allow,
                } => What::Decided(*child, *rule, *about, *allow),
                Action::Unknown { .. } => What::Unknown,
            };
            Some(Entry {
                hash: node.hash,
                account,
                device,
                what,
                counts: self.counts.has(at),
            })
        };
        (0..self.past.len()).filter_map(entry).collect()
    }

    // What others have.

    pub fn heads(&self) -> Vec<OpHash> {
        self.past.heads(&self.past.all())
    }

    pub fn since(&self, heads: &[OpHash]) -> Vec<Vec<u8>> {
        self.past
            .since(heads)
            .into_iter()
            .map(<[u8]>::to_vec)
            .collect()
    }

    /// What the device at the other end may have of what it doesn't: members and those that are invited everything, and those that were members
    /// what was there until then, so that they learn that they aren't any more. None for everyone else.
    pub fn since_for(&self, peer: &Peer, heads: &[OpHash]) -> Option<Vec<Vec<u8>>> {
        if self.state.by_peer(peer).is_some() || self.state.is_invited(peer) {
            return Some(self.since(heads));
        }
        let (was, account) = (0..self.past.len()).find_map(|at| {
            let node = self.past.node(at);
            let cards = match &node.body.action {
                Action::Genesis { card, .. } => std::slice::from_ref(card),
                Action::Accept { cards, .. } => &cards[..],
                Action::Devices { add, .. } => &add[..],
                _ => return None,
            };
            cards
                .iter()
                .any(|card| card.is_of(peer))
                .then_some((at, node.body.author))
        })?;
        // The first end after that. Whatever came later is none of their business.
        let end = (was..self.past.len()).find(|at| {
            let node = self.past.node(*at);
            let is_end = match &node.body.action {
                Action::Leave => node.body.author == account,
                Action::Remove(whom) => *whom == account,
                Action::Devices { remove, .. } => {
                    node.body.author == account && remove.contains(&peer.device)
                }
                Action::Accept { .. } => node.body.author == account && node.body.replaces,
                _ => false,
            };
            is_end && node.before.has(was) && self.counts.has(*at)
        })?;
        let known = self.past.closure(
            &heads
                .iter()
                .filter(|hash| self.past.find(hash).is_some())
                .copied()
                .collect::<Vec<_>>(),
        );
        let wanted = self.past.up_to(end).without(&known.unwrap_or_default());
        Some(
            wanted
                .iter()
                .map(|at| self.past.node(at).bytes.clone())
                .collect(),
        )
    }

    pub fn missing(&self) -> Vec<OpHash> {
        let parents = self.waiting.values().flat_map(|signed| &signed.parents);
        let is_missing = |parent: &&OpHash| {
            self.past.find(parent).is_none() && !self.waiting.contains_key(*parent)
        };
        let mut missing: Vec<OpHash> = parents.filter(is_missing).copied().collect();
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
        if self.past.find(&signed.hash).is_some() || self.waiting.contains_key(&signed.hash) {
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
            .all(|parent| self.past.find(parent).is_some())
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
        for bytes in self.past.since(&[]) {
            to.u32(bytes.len() as u32);
            to.raw(bytes);
        }
        to.0
    }

    /// All is checked again, so it can also be from others.
    pub fn from_bytes(id: &GroupId, bytes: &[u8]) -> Result<Group> {
        if bytes.len() > LARGEST_LOG + LARGEST_SIGNED {
            return Err(Error::TooLarge);
        }
        let mut from = Reader::new(bytes, "the log of a group");
        if from.raw(FILE.len())? != FILE {
            return Err(from.wrong());
        }
        let length = from.u32()? as usize;
        let mut group = Self::begin(Signed::read(from.raw(length)?)?)?;
        if group.id != *id {
            return Err(Error::WrongAccount);
        }
        while !from.is_empty() {
            let length = from.u32()? as usize;
            if group.insert(from.raw(length)?)? != Inserted::New {
                return Err(Error::Malformed("the log of a group"));
            }
        }
        Ok(group)
    }

    // Who may do what.

    /// Whether this may be done, which only depends on what was before it. So everyone comes to the same answer, whenever they see it.
    fn admit(&self, signed: &Signed) -> Result<Admitted> {
        let known = self
            .past
            .closure(&signed.parents)
            .ok_or(Error::Malformed("an operation of a group"))?;
        let before;
        let state = if signed.parents == self.heads() {
            &self.state
        } else {
            before = state_of(&self.past, &self.past.effective(&known, 0));
            &before
        };
        let Author { account, device } = signed.author;
        let member = state.members.get(&account);
        // The key first, as most that is wrong is wrong here.
        let known_card = member.and_then(|member| member.devices.get(&device));
        let is_theirs = known_card.is_some_and(|card| signed.check(&card.sign).is_ok());
        let admitted = if let Action::Accept { .. } = &signed.action {
            self.admit_accept(signed, state, is_theirs, &known)?
        } else {
            let (Some(member), Some(card)) = (member, known_card) else {
                return Err(Error::NotMember);
            };
            if !is_theirs {
                // Also says what else is wrong with it.
                signed.check(&card.sign)?;
            }
            if card.shared {
                return Err(Error::NotAllowed("a shared device can’t change the group"));
            }
            let (strikes, lowers) =
                self.admit_action(&signed.action, &signed.author, state, member, &known)?;
            let name = Name::Power(account);
            let also = signed.action.needs_power().then(|| Also {
                author: name,
                made_by: member.role_by.clone(),
            });
            let made_by = member.device_by.get(&device).cloned().unwrap_or_default();
            Admitted {
                made_by,
                also,
                strikes,
                replaces: false,
                lowers,
            }
        };
        self.has_room(signed, state, &admitted)?;
        Ok(admitted)
    }

    fn has_room(&self, signed: &Signed, state: &State, admitted: &Admitted) -> Result<()> {
        let (most, largest) = room(&signed.action);
        if self.past.len() >= most || self.size + signed.bytes.len() > largest {
            return Err(Error::Full);
        }
        let account = signed.author.account;
        let is_urgent = matches!(signed.action, Action::Leave);
        if !state.may_organize(&account) && !is_urgent {
            let own = (0..self.past.len())
                .filter(|at| self.past.node(*at).body.author == account)
                .count();
            if own >= MOST_EACH {
                return Err(Error::Full);
            }
        }
        if !admitted.strikes.is_empty() {
            let (own, all) = self.past.strikes_in(
                &Name::Device(account, signed.author.device),
                &self.past.all(),
            );
            if own >= MOST_STRIKES || all >= MOST_STRIKES_IN_ALL {
                return Err(Error::Full);
            }
        }
        Ok(())
    }

    fn admit_accept(
        &self,
        signed: &Signed,
        state: &State,
        is_theirs: bool,
        known: &Bits,
    ) -> Result<Admitted> {
        let Action::Accept {
            invite,
            role,
            cards,
            ..
        } = &signed.action
        else {
            return Err(Error::Unexpected);
        };
        let Author { account, device } = signed.author;
        let invited = state
            .invited
            .get(&account)
            .filter(|invited| invited.invite == *invite);
        let invited = invited.ok_or(Error::NotAllowed("this invitation doesn’t count anymore"))?;
        if invited.role != *role {
            return Err(Error::NotAllowed("the invitation is for something else"));
        }
        if *role != Role::Organizer && state.is_needed(&account) {
            return Err(LAST);
        }
        let mut strikes = Vec::new();
        let mut also = None;
        let member = state.members.get(&account);
        if is_theirs {
            if member
                .and_then(|member| member.devices.get(&device))
                .is_none_or(|card| card.shared)
            {
                return Err(Error::NotAllowed("a shared device can’t change the group"));
            }
            let made_by = member
                .and_then(|member| member.device_by.get(&device))
                .cloned()
                .unwrap_or_default();
            also = Some(Also {
                author: Name::Device(account, device),
                made_by,
            });
            // They are here already, and only take the role.
            if !cards.is_empty() {
                return Err(Error::Malformed("an operation of a group"));
            }
        } else {
            let own = cards
                .iter()
                .find(|card| card.device == device && !card.shared)
                .ok_or(Error::Signature)?;
            signed.check(&own.sign)?;
            if !invited.devices.contains(&(device, own.sign.id())) {
                return Err(Error::NotAllowed("the invitation is for other devices"));
            }
            for card in cards {
                card.check(&self.id, &account)?;
            }
            self.fits_devices(state, &account, cards, &[], true)?;
            // Whoever has the old ones can't go on with them.
            for old in member.into_iter().flat_map(|member| member.devices.keys()) {
                strikes.push(Strike {
                    author: Name::Device(account, *old),
                    keep: known.clone(),
                });
            }
        }
        Ok(Admitted {
            made_by: vec![invited.at],
            also,
            strikes,
            replaces: !is_theirs,
            lowers: false,
        })
    }

    /// Whether these can be added to those that somebody has.
    fn fits_devices(
        &self,
        state: &State,
        account: &AccountId,
        add: &[Card],
        remove: &[DeviceId],
        replaces: bool,
    ) -> Result<()> {
        let stays = |of: &AccountId, card: &Card| {
            let is_replaced = replaces
                || remove.contains(&card.device)
                || add.iter().any(|new| new.device == card.device);
            of != account || !is_replaced
        };
        let there = state
            .members
            .iter()
            .flat_map(|(of, member)| member.devices.values().map(move |card| (of, card)));
        let there: Vec<(&AccountId, &Card)> = there.filter(|(of, card)| stays(of, card)).collect();
        let is_used =
            |one: &Card, two: &Card| one.transport == two.transport || one.sign == two.sign;
        for (at, card) in add.iter().enumerate() {
            if there.iter().any(|(_, other)| is_used(other, card))
                || add[..at].iter().any(|other| is_used(other, card))
            {
                return Err(Error::NotAllowed("this key is in use"));
            }
        }
        let own = there.iter().filter(|(of, _)| *of == account).count() + add.len();
        if own > MOST_DEVICES_EACH || there.len() + add.len() > MOST_DEVICES {
            Err(Error::Full)
        } else {
            Ok(())
        }
    }

    fn admit_action(
        &self,
        action: &Action,
        by: &Author,
        state: &State,
        member: &Member,
        known: &Bits,
    ) -> Result<(Vec<Strike<Name>>, bool)> {
        let me = &by.account;
        let strike = |name: Name| Strike {
            author: name,
            keep: known.clone(),
        };
        let organizes = state.may_organize(me);
        match action {
            Action::Genesis { .. } | Action::Accept { .. } => {
                return Err(Error::Malformed("an operation of a group"));
            }
            Action::Invite { account, role, .. } => {
                let is_there = state.members.contains_key(account);
                let is_open = state.open
                    && power(member.role) >= 1
                    && *role == ordinary(state.kind)
                    && !is_there;
                // An adult can't take the place of what an organizer has done.
                let is_free = state
                    .invited
                    .get(account)
                    .is_none_or(|invited| invited.by == *me);
                if !organizes && !(is_open && is_free) {
                    return Err(NOT_ORGANIZER);
                }
                if !fits(state.kind, *role) {
                    return Err(NO_SUCH_ROLE);
                }
                let new = state
                    .invited
                    .keys()
                    .filter(|one| !state.members.contains_key(*one))
                    .count();
                if !is_there
                    && !state.invited.contains_key(account)
                    && state.members.len() + new >= MOST_MEMBERS
                {
                    return Err(Error::Full);
                }
            }
            Action::Role { account, role } => {
                let target = state.members.get(account).ok_or(NOBODY)?;
                if !organizes {
                    return Err(NOT_ORGANIZER);
                }
                if !fits(state.kind, *role) {
                    return Err(NO_SUCH_ROLE);
                }
                if *role == Role::Child {
                    return Err(Error::NotAllowed(
                        "becoming a child has to be accepted, so it needs an invitation",
                    ));
                }
                if *role != Role::Organizer && state.is_needed(account) {
                    return Err(LAST);
                }
                if power(*role) < power(target.role) && account != me {
                    return Ok((vec![strike(Name::Power(*account))], true));
                }
            }
            Action::Leave => {
                if state.is_needed(me) {
                    return Err(LAST);
                }
                let may = state.decision(me, Rule::Leave, &About::Here) == Some(true)
                    || state.limit(me, Rule::Leave) == Answer::Always;
                if member.role == Role::Child && !may {
                    return Err(Error::NotAllowed("an adult has to agree first"));
                }
            }
            Action::Remove(account) => {
                if account == me {
                    return Err(Error::NotAllowed("this is oneself"));
                }
                let is_there = state.members.contains_key(account);
                let invited = state.invited.get(account);
                if !is_there && invited.is_none() {
                    return Err(NOBODY);
                }
                if !organizes && (is_there || invited.is_none_or(|invited| invited.by != *me)) {
                    return Err(NOT_ORGANIZER);
                }
                if is_there {
                    return Ok((vec![strike(Name::Power(*account))], false));
                }
            }
            Action::Rename(_) | Action::Open(_) => {
                if !organizes {
                    return Err(NOT_ORGANIZER);
                }
            }
            Action::Devices { add, remove, .. } => {
                let mut strikes = Vec::new();
                for card in add {
                    card.check(&self.id, me)?;
                    if let Some(old) = member.devices.get(&card.device) {
                        if card.device != by.device {
                            return Err(Error::NotAllowed(
                                "only the device itself can exchange its keys",
                            ));
                        }
                        if !may_replace(old.sign.suite(), card.sign.suite())
                            || !may_replace(old.box_key.suite(), card.box_key.suite())
                        {
                            return Err(Error::Weaker);
                        }
                        // Whoever got the old one can't pretend later that something was done before.
                        strikes.push(strike(Name::Device(*me, card.device)));
                    }
                }
                for device in remove {
                    if !member.devices.contains_key(device) {
                        return Err(Error::UnknownDevice);
                    }
                    strikes.push(strike(Name::Device(*me, *device)));
                }
                self.fits_devices(state, me, add, remove, false)?;
                return Ok((strikes, false));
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
            Action::Limit { child, .. } | Action::Decide { child, .. } => {
                if !state.is_adult(me) {
                    return Err(NOT_ADULT);
                }
                if state.role(child) != Some(Role::Child) {
                    return Err(NO_CHILD);
                }
            }
            Action::Ask { rule, about, .. } => {
                if member.role != Role::Child {
                    return Err(NO_CHILD);
                }
                let own = || {
                    state
                        .questions
                        .iter()
                        .filter(|question| question.child == *me)
                };
                let is_there =
                    own().any(|question| question.rule == *rule && question.about == *about);
                if !is_there && own().count() >= MOST_QUESTIONS {
                    return Err(Error::Full);
                }
            }
            Action::Unknown { .. } => {}
        }
        Ok((Vec::new(), false))
    }

    /// Adds an operation if it is allowed. Its parents have to be there.
    fn take(&mut self, signed: Signed) -> Result<()> {
        let admitted = self.admit(&signed)?;
        let size = signed.bytes.len();
        let Author { account, device } = signed.author;
        let new = New {
            hash: signed.hash,
            parents: signed.parents,
            bytes: signed.bytes,
            author: Name::Device(account, device),
            body: Body {
                author: account,
                action: signed.action,
                replaces: admitted.replaces,
                lowers: admitted.lowers,
            },
            made_by: admitted.made_by,
            strikes: admitted.strikes,
        };
        if self.past.push_also(new, admitted.also).is_some() {
            self.size += size;
            self.counts = self.past.effective(&self.past.all(), 0);
            self.state = state_of(&self.past, &self.counts);
        }
        Ok(())
    }

    // Doing something.

    fn act(&mut self, me: Me, action: Action) -> Result<()> {
        let mut parents = self.heads();
        parents.truncate(MOST_PARENTS);
        self.take(Signed::new(me.keys, &me.account, parents, action)?)
    }

    /// Does several things, or nothing if one of them can't be done.
    fn all_or_nothing(&mut self, todo: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        let mut group = self.clone();
        todo(&mut group)?;
        *self = group;
        Ok(())
    }

    /// `devices` are those that can accept: all of the account, as its log has them, each with the ID of the key that it has now. By this, one
    /// says to all others that these are the devices of that person. Someone who is a member can be invited as something else, or with new
    /// devices after they have got back in to their account.
    pub fn invite(
        &mut self,
        me: Me,
        who: &AccountId,
        role: Role,
        shown: &str,
        devices: &[(DeviceId, DeviceId)],
    ) -> Result<OpHash> {
        let mut devices = devices.to_vec();
        devices.sort();
        devices.dedup();
        self.act(
            me,
            Action::Invite {
                account: *who,
                role,
                shown: plain_name(shown),
                devices,
            },
        )?;
        self.state
            .invited
            .get(who)
            .map(|invited| invited.invite)
            .ok_or(Error::Unexpected)
    }

    /// The invitation for this device, if there is one.
    pub fn invitation(&self, me: Me) -> Option<&Invited> {
        let key = (me.keys.id(), me.keys.sign.public().id());
        let invited = self.state.invited.get(&me.account)?;
        (invited.devices.contains(&key) || self.card(me).is_some_and(|card| !card.shared))
            .then_some(invited)
    }

    /// `invite` and `role` are what someone has agreed to, so that nothing else is accepted if it has changed meanwhile. `cards` are those of
    /// other own devices that the group may know, and `others` how many more there are.
    pub fn accept(
        &mut self,
        me: Me,
        invite: &OpHash,
        role: Role,
        shown: &str,
        cards: &[Card],
        others: u16,
    ) -> Result<()> {
        let mut all = Vec::new();
        if !self.is_member(me) {
            all.push(Card::new(me.keys, &me.account, &self.id, false));
            all.extend(
                cards
                    .iter()
                    .filter(|card| card.device != me.keys.id())
                    .cloned(),
            );
            all.sort_by_key(|card| card.device);
        }
        self.act(
            me,
            Action::Accept {
                invite: *invite,
                role,
                shown: plain_name(shown),
                cards: all,
                others,
            },
        )
    }

    pub fn set_role(&mut self, me: Me, who: &AccountId, role: Role) -> Result<()> {
        if self.state.role(who) == Some(role) {
            return Ok(());
        }
        self.act(
            me,
            Action::Role {
                account: *who,
                role,
            },
        )
    }

    /// Someone else makes a new key when they see it.
    pub fn leave(&mut self, me: Me) -> Result<()> {
        self.act(me, Action::Leave)
    }

    /// Someone, or an invitation.
    pub fn remove(&mut self, me: Me, who: &AccountId) -> Result<()> {
        self.all_or_nothing(|group| {
            group.act(me, Action::Remove(*who))?;
            group.tidy(me).map(|_| ())
        })
    }

    pub fn rename(&mut self, me: Me, name: &str) -> Result<()> {
        self.act(me, Action::Rename(plain_name(name)))
    }

    /// Whether adults may invite other adults.
    pub fn set_open(&mut self, me: Me, open: bool) -> Result<()> {
        if self.state.open == open {
            Ok(())
        } else {
            self.act(me, Action::Open(open))
        }
    }

    /// Which own devices the group knows. A device that has new keys adds itself again.
    pub fn set_devices(
        &mut self,
        me: Me,
        add: &[Card],
        remove: &[DeviceId],
        others: u16,
    ) -> Result<()> {
        let (mut add, mut remove) = (add.to_vec(), remove.to_vec());
        add.sort_by_key(|card| card.device);
        remove.sort();
        remove.dedup();
        self.all_or_nothing(|group| {
            group.act(
                me,
                Action::Devices {
                    add,
                    remove,
                    others,
                },
            )?;
            if group.is_member(me) {
                group.tidy(me).map(|_| ())
            } else {
                Ok(())
            }
        })
    }

    pub fn set_limit(
        &mut self,
        me: Me,
        child: &AccountId,
        rule: Rule,
        answer: Answer,
    ) -> Result<()> {
        self.act(
            me,
            Action::Limit {
                child: *child,
                rule,
                answer,
            },
        )
    }

    /// Asks the adults. Nothing happens if they were asked already and haven't answered.
    pub fn ask(&mut self, me: Me, rule: Rule, about: About, shown: &str) -> Result<()> {
        let is_that = |question: &&super::Question| {
            question.child == me.account && question.rule == rule && question.about == about
        };
        if self.is_member(me)
            && self
                .state
                .questions
                .iter()
                .any(|question| is_that(&question))
        {
            return Ok(());
        }
        self.act(
            me,
            Action::Ask {
                rule,
                about,
                shown: plain_name(shown),
            },
        )
    }

    /// Answers a question of a child.
    pub fn answer(&mut self, me: Me, question: &OpHash, allow: bool) -> Result<()> {
        let question = self.state.questions.iter().find(|one| one.id == *question);
        let question = question.ok_or(Error::NotAllowed("someone has answered this already"))?;
        let (child, rule, about) = (question.child, question.rule, question.about);
        self.decide(me, &child, rule, about, allow)
    }

    /// Also without having been asked, or to change it later.
    pub fn decide(
        &mut self,
        me: Me,
        child: &AccountId,
        rule: Rule,
        about: About,
        allow: bool,
    ) -> Result<()> {
        self.act(
            me,
            Action::Decide {
                child: *child,
                rule,
                about,
                allow,
            },
        )
    }

    // The key of the group.

    /// Makes sure that everyone in the group has its key, and nobody else. To be called after each change, also by others. Whether it did
    /// something.
    pub fn tidy(&mut self, me: Me) -> Result<bool> {
        let card = self.card(me).ok_or(Error::NotMember)?;
        if card.shared {
            return Ok(false);
        }
        let own = me.keys.box_key.public().id();
        let Some(key) = self.state.key.clone() else {
            self.new_key(me)?;
            return Ok(true);
        };
        let opened = self.key(me);
        if opened.is_err()
            && key.missing.contains(&own)
            && key.missing.len() < self.state.key_holders().count()
        {
            // Someone who has it will give it to us, or make another one that we also can open the older ones with.
            return Ok(false);
        }
        let (Ok(opened), true) = (opened, key.clean) else {
            self.new_key(me)?;
            return Ok(true);
        };
        if key.missing.is_empty() {
            return Ok(false);
        }
        self.wrap_for(me, &opened, Some(&key.missing), None)?;
        Ok(true)
    }

    fn new_key(&mut self, me: Me) -> Result<()> {
        let previous = self.key(me).ok();
        let generation = self
            .state
            .key
            .as_ref()
            .map_or(Some(1), |key| key.generation.checked_add(1))
            .ok_or(Error::Full)?;
        let key = AccountKey::generate(&key_scope(&self.id), generation);
        let previous = previous
            .map(|previous| key.seal(PREVIOUS, &previous.to_bytes()))
            .transpose()?;
        self.wrap_for(me, &key, None, previous)
    }

    fn wrap_for(
        &mut self,
        me: Me,
        key: &AccountKey,
        only: Option<&[BoxId]>,
        previous: Option<Vec<u8>>,
    ) -> Result<()> {
        let bytes = key.to_bytes();
        let mut wrapped = Vec::new();
        for card in self.state.key_holders() {
            let whom = card.box_key.id();
            if only.is_none_or(|only| only.contains(&whom)) {
                wrapped.push((whom, keys::wrap(&card.box_key, WRAP, &bytes)?));
            }
        }
        wrapped.sort();
        wrapped.dedup_by_key(|(whom, _)| *whom);
        self.all_or_nothing(|group| {
            for part in wrapped.chunks(WRAPPED_AT_ONCE) {
                let (generation, check, previous) = (key.generation, key.check, previous.clone());
                group.act(
                    me,
                    Action::Key {
                        generation,
                        check,
                        wrapped: part.to_vec(),
                        previous,
                    },
                )?;
            }
            Ok(())
        })
    }

    /// The current one.
    pub fn key(&self, me: Me) -> Result<AccountKey> {
        if !self.is_member(me) {
            return Err(Error::NotMember);
        }
        let check = self.state.key.as_ref().ok_or(Error::NoKey)?.check;
        self.keys(me)
            .into_iter()
            .find(|key| key.check == check)
            .ok_or(Error::NoKey)
    }

    /// All that this device can get at, newest first, for what was sealed earlier.
    pub fn keys(&self, me: Me) -> Vec<AccountKey> {
        let (own, scope) = (me.keys.box_key.public().id(), key_scope(&self.id));
        let mut found: BTreeMap<[u8; 32], AccountKey> = BTreeMap::new();
        // Newest first, so each key is there before the operation with the one before it is looked at.
        for at in (0..self.past.len()).rev() {
            let Action::Key {
                check,
                wrapped,
                previous,
                ..
            } = &self.past.node(at).body.action
            else {
                continue;
            };
            if !found.contains_key(check)
                && let Some((_, sealed)) = wrapped.iter().find(|(whom, _)| *whom == own)
                && let Ok(bytes) = keys::unwrap(&me.keys.box_key, WRAP, sealed)
                && let Ok(key) = AccountKey::from_bytes(&scope, &bytes)
                && key.check == *check
            {
                found.insert(key.check, key);
            }
            if let Some(key) = found.get(check)
                && let Some(previous) = previous
                && let Ok(bytes) = key.open(PREVIOUS, previous).map(Zeroizing::new)
                && let Ok(older) = AccountKey::from_bytes(&scope, &bytes)
            {
                found.entry(older.check).or_insert(older);
            }
        }
        let mut keys: Vec<AccountKey> = found.into_values().collect();
        keys.sort_by_key(|key| std::cmp::Reverse((key.generation, key.check)));
        keys
    }
}

const LAST: Error = Error::NotAllowed("the group needs an organizer, so name another one first");
const NO_SUCH_ROLE: Error = Error::NotAllowed("this group has no such role");
const NOBODY: Error = Error::NotAllowed("they aren’t in the group");
const NO_CHILD: Error = Error::NotAllowed("this is only for children in the group");

/// What two devices say to each other so that both have the same log. Each sends `Heads`, and answers those of the other.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Sync {
    Heads {
        group: GroupId,
        heads: Vec<OpHash>,
    },
    Operations {
        group: GroupId,
        operations: Vec<Packed>,
        more: bool,
    },
}

impl Sync {
    /// So that it fits a frame after it has become JSON.
    const LARGEST_PART: usize = 512 << 10;

    /// What someone says who has nothing of the group yet.
    pub fn nothing(group: &GroupId) -> Sync {
        Sync::Heads {
            group: *group,
            heads: Vec::new(),
        }
    }

    pub fn heads(group: &Group) -> Sync {
        Sync::Heads {
            group: group.id,
            heads: group.heads(),
        }
    }

    pub fn group(&self) -> &GroupId {
        match self {
            Sync::Heads { group, .. } | Sync::Operations { group, .. } => group,
        }
    }

    /// The answer to the heads of a peer. `NotMember` if the group is none of its business.
    pub fn answers(group: &Group, peer: &Peer, heads: &[OpHash]) -> Result<Vec<Sync>> {
        Ok(Self::parts(
            group,
            group.since_for(peer, heads).ok_or(Error::NotMember)?,
        ))
    }

    /// The same for another device of one's own account, which may have all.
    pub fn answers_own(group: &Group, heads: &[OpHash]) -> Vec<Sync> {
        Self::parts(group, group.since(heads))
    }

    fn parts(group: &Group, operations: Vec<Vec<u8>>) -> Vec<Sync> {
        let mut parts = vec![Vec::new()];
        let mut size = 0;
        for operation in operations {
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
                group: group.id,
                operations,
                more: at + 1 < count,
            })
            .collect()
    }

    /// Adds what came. `Heads` have nothing to add.
    pub fn take(&self, group: &mut Group) -> Result<Report> {
        match self {
            _ if *self.group() != group.id => Err(Error::WrongAccount),
            Sync::Heads { .. } => Ok(Report::default()),
            Sync::Operations { operations, .. } => {
                Ok(group.insert_all(operations.iter().map(|operation| &operation.0[..])))
            }
        }
    }

    /// The first part for a group that we don't have yet. Someone else could have made it up, so only look at it to ask whether to join.
    pub fn start(&self) -> Result<Group> {
        let Sync::Operations {
            group: id,
            operations,
            ..
        } = self
        else {
            return Err(Error::Unexpected);
        };
        let (first, rest) = operations.split_first().ok_or(Error::NotMember)?;
        let mut group = Group::begin(Signed::read(&first.0)?)?;
        if group.id != *id {
            return Err(Error::WrongAccount);
        }
        group.insert_all(rest.iter().map(|operation| &operation.0[..]));
        Ok(group)
    }
}

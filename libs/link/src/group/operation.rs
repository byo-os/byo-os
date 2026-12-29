//! Single operations of a group:
//!
//! ```text
//! version u8 = 1 · kind u8 · parents: count u8, 32 bytes each, ascending
//! author: account and device, 32 bytes each · payload: length u32, then what the kind says · signature: length u16, with its suite
//! ```

use crate::account::{LARGEST_OPERATION, LARGEST_SIGNED};
use crate::channel::Peer;
use crate::grants::{Answer, Kind, Role};
use crate::keys::{self, BoxPublic, DeviceKeys, SignPublic, Signature, TransportProof};
use crate::wire::{Reader, Writer};
use crate::{AccountId, BoxId, DeviceId, Error, GroupId, OpHash, Result, TransportId, is_plain};

const VERSION: u8 = 1;
const PURPOSE: &str = "byo-group-v1";
const CARD: &str = "byo-card-v1";
const LONGEST_KEY: usize = 4 << 10;
const LONGEST_WRAPPED: usize = 4 << 10;

/// What adults decide about a child.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    /// Getting to know someone outside the group. Whoever is allowed this way may do all that the child then allows.
    Contacts,
    /// Being in other groups.
    Groups,
    /// Leaving this one.
    Leave,
    /// Others who may see the screen, control something, or send files, without having been allowed one by one.
    Screen,
    Control,
    Send,
}

impl Rule {
    pub const ALL: [Rule; 6] = [
        Rule::Contacts,
        Rule::Groups,
        Rule::Leave,
        Rule::Screen,
        Rule::Control,
        Rule::Send,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Rule::Contacts => "contacts",
            Rule::Groups => "groups",
            Rule::Leave => "leave",
            Rule::Screen => "screen",
            Rule::Control => "control",
            Rule::Send => "send",
        }
    }

    pub fn parse(text: &str) -> Option<Rule> {
        Rule::ALL.into_iter().find(|rule| rule.name() == text)
    }
}

/// Whom or what a question is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum About {
    /// This group.
    Here,
    Person(AccountId),
    Group(GroupId),
}

impl About {
    fn fits(&self, rule: Rule) -> bool {
        match rule {
            Rule::Leave => *self == About::Here,
            Rule::Groups => matches!(self, About::Group(_)),
            _ => matches!(self, About::Person(_)),
        }
    }
}

/// A device that a group knows. It has signed that it is there for this account, so nobody can say that of the device of someone else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub(super) group: GroupId,
    pub(super) account: AccountId,
    pub(super) device: DeviceId,
    pub(super) sign: SignPublic,
    pub(super) transport: TransportId,
    pub(super) box_key: BoxPublic,
    pub(super) shared: bool,
    by_sign: Signature,
    by_transport: TransportProof,
}

impl Card {
    /// What a device signs to be known to a group. Another one of its account adds it, unless it is the first.
    pub fn new(keys: &DeviceKeys, account: &AccountId, group: &GroupId, shared: bool) -> Card {
        let (transport, box_key) = (keys.transport.id(), keys.box_key.public().clone());
        let signed = Self::signed(group, account, &keys.id(), &transport, &box_key, shared);
        Card {
            group: *group,
            account: *account,
            device: keys.id(),
            sign: keys.sign.public().clone(),
            by_sign: keys.sign.sign(CARD, &signed),
            by_transport: keys.transport.prove(CARD, &signed),
            transport,
            box_key,
            shared,
        }
    }

    fn signed(
        group: &GroupId,
        account: &AccountId,
        device: &DeviceId,
        transport: &TransportId,
        key: &BoxPublic,
        shared: bool,
    ) -> Vec<u8> {
        let mut signed = Writer::default();
        for part in [&group.0, &account.0, &device.0, &transport.0, &key.id().0] {
            signed.raw(part);
        }
        signed.flag(shared);
        signed.0
    }

    pub(super) fn check(&self, group: &GroupId, account: &AccountId) -> Result<()> {
        if self.group != *group || self.account != *account {
            return Err(Error::WrongAccount);
        }
        let signed = Self::signed(
            group,
            account,
            &self.device,
            &self.transport,
            &self.box_key,
            self.shared,
        );
        let is_right = self.sign.verify(CARD, &signed, &self.by_sign)
            && keys::is_proven(&self.transport, CARD, &signed, &self.by_transport);
        if is_right {
            Ok(())
        } else {
            Err(Error::Signature)
        }
    }

    /// As the account calls it.
    pub fn device(&self) -> &DeviceId {
        &self.device
    }

    /// Who that certainly is. After an exchange of keys only the log of its account can say that it is still the same device, so without that
    /// log it is another one. Otherwise, somebody could take the ID of a device that has more rights.
    pub fn proven(&self) -> DeviceId {
        self.sign.id()
    }

    pub fn sign(&self) -> &SignPublic {
        &self.sign
    }

    pub fn transport(&self) -> &TransportId {
        &self.transport
    }

    pub fn box_key(&self) -> &BoxPublic {
        &self.box_key
    }

    pub fn is_shared(&self) -> bool {
        self.shared
    }

    pub fn is_of(&self, peer: &Peer) -> bool {
        self.sign == peer.sign && self.transport == peer.transport
    }

    fn write(&self, to: &mut Writer) {
        for part in [
            &self.group.0,
            &self.account.0,
            &self.device.0,
            &self.transport.0,
        ] {
            to.raw(part);
        }
        to.bytes(self.sign.as_bytes());
        to.bytes(self.box_key.as_bytes());
        to.flag(self.shared);
        to.bytes(self.by_sign.as_bytes());
        to.raw(&self.by_transport.0);
    }

    fn read(from: &mut Reader) -> Result<Card> {
        Ok(Card {
            group: GroupId(from.array()?),
            account: AccountId(from.array()?),
            device: DeviceId(from.array()?),
            transport: TransportId(from.array()?),
            sign: SignPublic::from_bytes(from.bytes(LONGEST_KEY)?)?,
            box_key: BoxPublic::from_bytes(from.bytes(LONGEST_KEY)?)?,
            shared: from.flag()?,
            by_sign: read_signature(from)?,
            by_transport: TransportProof(from.array()?),
        })
    }

    /// For another device of the account. Whoever adds it checks it.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut to = Writer::default();
        self.write(&mut to);
        to.0
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Card> {
        let mut from = Reader::new(bytes, "a device for a group");
        let card = Card::read(&mut from)?;
        from.end()?;
        Ok(card)
    }
}

fn read_signature(from: &mut Reader) -> Result<Signature> {
    Signature::from_bytes(from.bytes(usize::from(u16::MAX))?)
}

/// Who has signed an operation: a device for an account.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Author {
    pub account: AccountId,
    pub device: DeviceId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Action {
    /// The group of the card is zero, as it doesn't exist before this.
    Genesis {
        kind: Kind,
        name: String,
        shown: String,
        card: Card,
        others: u16,
        time: u64,
    },
    /// `devices` are those that can accept, with the ID of the key that each has now. Whoever invites says that they are of this account.
    Invite {
        account: AccountId,
        role: Role,
        shown: String,
        devices: Vec<(DeviceId, DeviceId)>,
    },
    /// `cards` has the device itself, too. `others` is how many more there are.
    Accept {
        invite: OpHash,
        role: Role,
        shown: String,
        cards: Vec<Card>,
        others: u16,
    },
    Role {
        account: AccountId,
        role: Role,
    },
    Leave,
    /// Also takes back an invitation.
    Remove(AccountId),
    Rename(String),
    /// Whether adults may invite others.
    Open(bool),
    /// Which of their own devices the group knows.
    Devices {
        add: Vec<Card>,
        remove: Vec<DeviceId>,
        others: u16,
    },
    Key {
        generation: u32,
        check: [u8; 32],
        wrapped: Vec<(BoxId, Vec<u8>)>,
        previous: Option<Vec<u8>>,
    },
    Limit {
        child: AccountId,
        rule: Rule,
        answer: Answer,
    },
    /// By a child.
    Ask {
        rule: Rule,
        about: About,
        shown: String,
    },
    Decide {
        child: AccountId,
        rule: Rule,
        about: About,
        allow: bool,
    },
    /// From a later version. It is kept and sent on, but does nothing here.
    Unknown {
        kind: u8,
        payload: Vec<u8>,
    },
}

fn write_one<T: PartialEq>(to: &mut Writer, all: &[T], one: &T) {
    let at = all
        .iter()
        .position(|other| other == one)
        .unwrap_or(usize::from(u8::MAX));
    to.u8(at as u8);
}

fn read_one<T: Copy>(from: &mut Reader, all: &[T]) -> Result<T> {
    let at = usize::from(from.u8()?);
    // Without knowing who may do what, nothing after it can be judged.
    all.get(at).copied().ok_or(Error::Newer)
}

/// The order is a part of the format, so new ones go to the end.
const ROLES: [Role; 5] = [
    Role::Organizer,
    Role::Administrator,
    Role::Adult,
    Role::Child,
    Role::Member,
];
const KINDS: [Kind; 3] = [Kind::Family, Kind::Household, Kind::Team];
const ANSWERS: [Answer; 3] = [Answer::Always, Answer::Ask, Answer::Never];

fn write_cards(to: &mut Writer, cards: &[Card]) {
    to.u8(u8::try_from(cards.len()).unwrap_or(u8::MAX));
    for card in cards {
        card.write(to);
    }
}

fn read_cards(from: &mut Reader) -> Result<Vec<Card>> {
    (0..from.u8()?).map(|_| Card::read(from)).collect()
}

fn write_about(to: &mut Writer, about: &About) {
    match about {
        About::Here => to.u8(0),
        About::Person(person) => {
            to.u8(1);
            to.raw(&person.0);
        }
        About::Group(group) => {
            to.u8(2);
            to.raw(&group.0);
        }
    }
}

fn read_about(from: &mut Reader) -> Result<About> {
    Ok(match from.u8()? {
        0 => About::Here,
        1 => About::Person(AccountId(from.array()?)),
        2 => About::Group(GroupId(from.array()?)),
        _ => return Err(from.wrong()),
    })
}

/// The roles that there are in a kind of group.
pub(super) fn fits(kind: Kind, role: Role) -> bool {
    match role {
        Role::Organizer => true,
        Role::Adult | Role::Child => kind == Kind::Family,
        Role::Administrator => kind == Kind::Team,
        Role::Member => kind != Kind::Family,
    }
}

impl Action {
    fn kind(&self) -> u8 {
        match self {
            Action::Genesis { .. } => 0,
            Action::Invite { .. } => 1,
            Action::Accept { .. } => 2,
            Action::Role { .. } => 3,
            Action::Leave => 4,
            Action::Remove(_) => 5,
            Action::Rename(_) => 6,
            Action::Open(_) => 7,
            Action::Devices { .. } => 8,
            Action::Key { .. } => 9,
            Action::Limit { .. } => 10,
            Action::Ask { .. } => 11,
            Action::Decide { .. } => 12,
            Action::Unknown { kind, .. } => *kind,
        }
    }

    /// Whether this is about others, so that it is taken back if whoever did it loses that right at the same time.
    pub fn needs_power(&self) -> bool {
        match self {
            Action::Invite { .. } | Action::Role { .. } | Action::Remove(_) | Action::Rename(_) => {
                true
            }
            Action::Open(_) | Action::Limit { .. } | Action::Decide { .. } => true,
            Action::Genesis { .. }
            | Action::Accept { .. }
            | Action::Leave
            | Action::Devices { .. } => false,
            Action::Key { .. } | Action::Ask { .. } | Action::Unknown { .. } => false,
        }
    }

    fn write(&self, to: &mut Writer) {
        match self {
            Action::Genesis {
                kind,
                name,
                shown,
                card,
                others,
                time,
            } => {
                write_one(to, &KINDS, kind);
                to.bytes(name.as_bytes());
                to.bytes(shown.as_bytes());
                card.write(to);
                to.u16(*others);
                to.u64(*time);
            }
            Action::Invite {
                account,
                role,
                shown,
                devices,
            } => {
                to.raw(&account.0);
                write_one(to, &ROLES, role);
                to.bytes(shown.as_bytes());
                to.u8(u8::try_from(devices.len()).unwrap_or(u8::MAX));
                for (device, key) in devices {
                    to.raw(&device.0);
                    to.raw(&key.0);
                }
            }
            Action::Accept {
                invite,
                role,
                shown,
                cards,
                others,
            } => {
                to.raw(&invite.0);
                write_one(to, &ROLES, role);
                to.bytes(shown.as_bytes());
                write_cards(to, cards);
                to.u16(*others);
            }
            Action::Role { account, role } => {
                to.raw(&account.0);
                write_one(to, &ROLES, role);
            }
            Action::Leave => {}
            Action::Remove(account) => to.raw(&account.0),
            Action::Rename(name) => to.bytes(name.as_bytes()),
            Action::Open(open) => to.flag(*open),
            Action::Devices {
                add,
                remove,
                others,
            } => {
                write_cards(to, add);
                to.u8(u8::try_from(remove.len()).unwrap_or(u8::MAX));
                for device in remove {
                    to.raw(&device.0);
                }
                to.u16(*others);
            }
            Action::Key {
                generation,
                check,
                wrapped,
                previous,
            } => {
                to.u32(*generation);
                to.raw(check);
                to.u8(u8::try_from(wrapped.len()).unwrap_or(u8::MAX));
                for (whom, sealed) in wrapped {
                    to.raw(&whom.0);
                    to.bytes(sealed);
                }
                to.maybe(previous.as_deref(), |to, previous| to.bytes(previous));
            }
            Action::Limit {
                child,
                rule,
                answer,
            } => {
                to.raw(&child.0);
                write_one(to, &Rule::ALL, rule);
                write_one(to, &ANSWERS, answer);
            }
            Action::Ask { rule, about, shown } => {
                write_one(to, &Rule::ALL, rule);
                write_about(to, about);
                to.bytes(shown.as_bytes());
            }
            Action::Decide {
                child,
                rule,
                about,
                allow,
            } => {
                to.raw(&child.0);
                write_one(to, &Rule::ALL, rule);
                write_about(to, about);
                to.flag(*allow);
            }
            Action::Unknown { payload, .. } => to.raw(payload),
        }
    }

    fn read(kind: u8, payload: &[u8]) -> Result<Action> {
        let mut reader = Reader::new(payload, "an operation of a group");
        let from = &mut reader;
        let action = match kind {
            0 => Action::Genesis {
                kind: read_one(from, &KINDS)?,
                name: from.text(256)?,
                shown: from.text(256)?,
                card: Card::read(from)?,
                others: from.u16()?,
                time: from.u64()?,
            },
            1 => {
                let (account, role, shown) = (
                    AccountId(from.array()?),
                    read_one(from, &ROLES)?,
                    from.text(256)?,
                );
                let mut devices = Vec::new();
                for _ in 0..from.u8()? {
                    devices.push((DeviceId(from.array()?), DeviceId(from.array()?)));
                }
                Action::Invite {
                    account,
                    role,
                    shown,
                    devices,
                }
            }
            2 => Action::Accept {
                invite: OpHash(from.array()?),
                role: read_one(from, &ROLES)?,
                shown: from.text(256)?,
                cards: read_cards(from)?,
                others: from.u16()?,
            },
            3 => Action::Role {
                account: AccountId(from.array()?),
                role: read_one(from, &ROLES)?,
            },
            4 => Action::Leave,
            5 => Action::Remove(AccountId(from.array()?)),
            6 => Action::Rename(from.text(256)?),
            7 => Action::Open(from.flag()?),
            8 => {
                let add = read_cards(from)?;
                let mut remove = Vec::new();
                for _ in 0..from.u8()? {
                    remove.push(DeviceId(from.array()?));
                }
                Action::Devices {
                    add,
                    remove,
                    others: from.u16()?,
                }
            }
            9 => {
                let (generation, check) = (from.u32()?, from.array()?);
                let mut wrapped = Vec::new();
                for _ in 0..from.u8()? {
                    wrapped.push((BoxId(from.array()?), from.bytes(LONGEST_WRAPPED)?.to_vec()));
                }
                Action::Key {
                    generation,
                    check,
                    wrapped,
                    previous: from.maybe(|from| from.bytes(LONGEST_WRAPPED).map(<[u8]>::to_vec))?,
                }
            }
            10 => Action::Limit {
                child: AccountId(from.array()?),
                rule: read_one(from, &Rule::ALL)?,
                answer: read_one(from, &ANSWERS)?,
            },
            11 => Action::Ask {
                rule: read_one(from, &Rule::ALL)?,
                about: read_about(from)?,
                shown: from.text(256)?,
            },
            12 => Action::Decide {
                child: AccountId(from.array()?),
                rule: read_one(from, &Rule::ALL)?,
                about: read_about(from)?,
                allow: from.flag()?,
            },
            _ => Action::Unknown {
                kind,
                payload: from.rest().to_vec(),
            },
        };
        reader.end()?;
        Ok(action)
    }

    /// What can be said without knowing the rest of the log.
    fn check(&self) -> Result<()> {
        let malformed = Error::Malformed("an operation of a group");
        let name = match self {
            Action::Genesis { name, .. } | Action::Rename(name) => Some(name),
            _ => None,
        };
        let shown = match self {
            Action::Genesis { shown, .. }
            | Action::Invite { shown, .. }
            | Action::Accept { shown, .. } => Some(shown),
            Action::Ask { shown, .. } if !shown.is_empty() => Some(shown),
            _ => None,
        };
        if !name.into_iter().chain(shown).all(|name| is_plain(name)) {
            return Err(Error::Name);
        }
        let sorted_cards = |cards: &[Card]| cards.is_sorted_by(|one, two| one.device < two.device);
        let is_fine = match self {
            Action::Invite { devices, .. } => {
                !devices.is_empty() && devices.is_sorted_by(|(one, _), (two, _)| one < two)
            }
            Action::Accept { cards, .. } => sorted_cards(cards),
            Action::Devices { add, remove, .. } => {
                sorted_cards(add)
                    && remove.is_sorted_by(|one, two| one < two)
                    && !add.iter().any(|card| remove.contains(&card.device))
            }
            Action::Key {
                generation,
                wrapped,
                ..
            } => {
                *generation > 0
                    && !wrapped.is_empty()
                    && wrapped.is_sorted_by(|(one, _), (two, _)| one < two)
            }
            Action::Limit { answer, .. } => ANSWERS.contains(answer),
            Action::Ask { rule, about, .. } | Action::Decide { rule, about, .. } => {
                about.fits(*rule)
            }
            _ => true,
        };
        if is_fine { Ok(()) } else { Err(malformed) }
    }
}

/// An operation as it was read. Until `check` was called, it can be from anyone.
#[derive(Clone, Debug)]
pub(super) struct Signed {
    pub hash: OpHash,
    pub bytes: Vec<u8>,
    pub parents: Vec<OpHash>,
    pub author: Author,
    pub action: Action,
    signature: Signature,
    /// How many of the bytes are signed.
    covered: usize,
}

impl Signed {
    pub fn new(
        keys: &DeviceKeys,
        account: &AccountId,
        mut parents: Vec<OpHash>,
        action: Action,
    ) -> Result<Signed> {
        action.check()?;
        parents.sort();
        parents.dedup();
        let author = Author {
            account: *account,
            device: keys.id(),
        };
        let mut to = Writer::default();
        to.u8(VERSION);
        to.u8(action.kind());
        to.u8(u8::try_from(parents.len()).map_err(|_| Error::Full)?);
        for parent in &parents {
            to.raw(&parent.0);
        }
        to.raw(&author.account.0);
        to.raw(&author.device.0);
        let mut payload = Writer::default();
        action.write(&mut payload);
        to.u32(u32::try_from(payload.0.len()).map_err(|_| Error::TooLarge)?);
        to.raw(&payload.0);
        let covered = to.0.len();
        if covered > LARGEST_OPERATION {
            return Err(Error::TooLarge);
        }
        let signature = keys.sign.sign(PURPOSE, &to.0);
        to.bytes(signature.as_bytes());
        Ok(Signed {
            hash: OpHash(*blake3::hash(&to.0).as_bytes()),
            bytes: to.0,
            parents,
            author,
            action,
            signature,
            covered,
        })
    }

    pub fn read(bytes: &[u8]) -> Result<Signed> {
        if bytes.len() > LARGEST_SIGNED {
            return Err(Error::TooLarge);
        }
        let mut from = Reader::new(bytes, "an operation of a group");
        if from.u8()? != VERSION {
            return Err(Error::Newer);
        }
        let kind = from.u8()?;
        let mut parents = Vec::new();
        for _ in 0..from.u8()? {
            parents.push(OpHash(from.array()?));
        }
        if !parents.is_sorted_by(|one, two| one < two) || parents.is_empty() != (kind == 0) {
            return Err(from.wrong());
        }
        let author = Author {
            account: AccountId(from.array()?),
            device: DeviceId(from.array()?),
        };
        let length = from.u32()? as usize;
        let payload = from.raw(length)?;
        let covered = 1 + 1 + 1 + 32 * parents.len() + 64 + 4 + length;
        if covered > LARGEST_OPERATION {
            return Err(Error::TooLarge);
        }
        let signature = read_signature(&mut from)?;
        from.end()?;
        let action = Action::read(kind, payload)?;
        Ok(Signed {
            hash: OpHash(*blake3::hash(bytes).as_bytes()),
            bytes: bytes.to_vec(),
            parents,
            author,
            action,
            signature,
            covered,
        })
    }

    /// Whether it was signed with this key, and makes sense by itself.
    pub fn check(&self, key: &SignPublic) -> Result<()> {
        if !key.verify(PURPOSE, &self.bytes[..self.covered], &self.signature) {
            return Err(Error::Signature);
        }
        self.action.check()
    }
}

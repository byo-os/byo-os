//! What a group is like once it is clear which operations count.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::Hash;

use super::operation::{About, Action, Card, Rule, fits};
use crate::account::KeyState;
use crate::bits::Bits;
use crate::channel::Peer;
use crate::grants::{Answer, Kind, Role};
use crate::history::History;
use crate::{AccountId, BoxId, DeviceId, OpHash};

/// Whose operations can be taken back: those of a device, or all that an account did with its power over others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Name {
    Device(AccountId, DeviceId),
    Power(AccountId),
}

/// An operation, and what was found out about it from those before it.
pub(super) struct Body {
    pub author: AccountId,
    pub action: Action,
    /// Of `Accept`: it is from a device that wasn't there, so those that were there are gone.
    pub replaces: bool,
    /// Of `Role`: someone else had more power before.
    pub lowers: bool,
}

pub(super) type Past = History<Name, Body>;

/// `role_by` and `device_by` are places in the history, which differ from device to device, so they don't count if two are compared.
#[derive(Clone, Debug)]
pub struct Member {
    /// As they call themselves.
    pub name: String,
    pub role: Role,
    /// Who has invited them, and says that this is their account. None for whoever made the group.
    pub by: Option<AccountId>,
    /// Those that the group knows.
    pub devices: BTreeMap<DeviceId, Card>,
    /// How many others they have.
    pub others: u16,
    /// The operations that gave them this role, and those that added each device.
    pub(super) role_by: Vec<usize>,
    pub(super) device_by: BTreeMap<DeviceId, Vec<usize>>,
}

impl PartialEq for Member {
    fn eq(&self, other: &Self) -> bool {
        let Member {
            name,
            role,
            by,
            devices,
            others,
            role_by: _,
            device_by: _,
        } = self;
        (name, role, by, devices, others)
            == (
                &other.name,
                &other.role,
                &other.by,
                &other.devices,
                &other.others,
            )
    }
}

impl Eq for Member {}

/// `at` doesn't count, either.
#[derive(Clone, Debug)]
pub struct Invited {
    pub invite: OpHash,
    pub by: AccountId,
    pub role: Role,
    /// As the one who invited calls them.
    pub name: String,
    /// Which devices can accept, and the ID of the key of each.
    pub(super) devices: Vec<(DeviceId, DeviceId)>,
    pub(super) at: usize,
}

impl PartialEq for Invited {
    fn eq(&self, other: &Self) -> bool {
        let Invited {
            invite,
            by,
            role,
            name,
            devices,
            at: _,
        } = self;
        (invite, by, role, name, devices)
            == (
                &other.invite,
                &other.by,
                &other.role,
                &other.name,
                &other.devices,
            )
    }
}

impl Eq for Invited {}

/// Something that a child wants, and that an adult has to allow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub id: OpHash,
    pub child: AccountId,
    pub rule: Rule,
    pub about: About,
    /// What the child calls that person or group.
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub kind: Kind,
    pub name: String,
    /// When it was made, as whoever made it says, in seconds since 1970.
    pub time: u64,
    pub members: BTreeMap<AccountId, Member>,
    pub invited: BTreeMap<AccountId, Invited>,
    /// Adults may invite adults.
    pub open: bool,
    pub key: Option<KeyState>,
    /// What adults have changed. Everything else is `ask`.
    pub limits: BTreeMap<(AccountId, Rule), Answer>,
    pub decided: BTreeMap<(AccountId, Rule, About), bool>,
    pub questions: Vec<Question>,
}

/// What someone is who has no special power.
pub(super) fn ordinary(kind: Kind) -> Role {
    if fits(kind, Role::Adult) {
        Role::Adult
    } else {
        Role::Member
    }
}

pub(super) fn power(role: Role) -> u8 {
    match role {
        Role::Child => 0,
        Role::Adult | Role::Member => 1,
        Role::Administrator => 2,
        Role::Organizer => 3,
    }
}

impl State {
    /// The member at the other end of a connection, and the device.
    pub fn by_peer(&self, peer: &Peer) -> Option<(&AccountId, &Card)> {
        self.members.iter().find_map(|(account, member)| {
            Some((
                account,
                member.devices.values().find(|card| card.is_of(peer))?,
            ))
        })
    }

    /// Whether the device at the other end can accept an invitation.
    pub fn is_invited(&self, peer: &Peer) -> bool {
        self.invited
            .values()
            .any(|invited| invited.devices.contains(&(peer.device, peer.sign.id())))
    }

    pub fn role(&self, account: &AccountId) -> Option<Role> {
        self.members.get(account).map(|member| member.role)
    }

    /// Whether someone may do what organizers do. If there is none left, all adults may.
    pub fn may_organize(&self, account: &AccountId) -> bool {
        let is = |role: Role| self.role(account) == Some(role);
        is(Role::Organizer)
            || (!self.has_organizer() && power(self.role(account).unwrap_or(Role::Child)) >= 1)
    }

    fn has_organizer(&self) -> bool {
        self.members
            .values()
            .any(|member| member.role == Role::Organizer)
    }

    /// Whether the group would have no organizer without this one, but others in it.
    pub(super) fn is_needed(&self, account: &AccountId) -> bool {
        self.role(account) == Some(Role::Organizer)
            && self.members.len() > 1
            && !self
                .members
                .iter()
                .any(|(other, member)| other != account && member.role == Role::Organizer)
    }

    /// Whether someone decides about the children.
    pub fn is_adult(&self, account: &AccountId) -> bool {
        self.kind == Kind::Family
            && matches!(self.role(account), Some(Role::Organizer | Role::Adult))
    }

    /// Who can help a child to get back in to its account.
    pub fn adults(&self) -> impl Iterator<Item = &AccountId> {
        self.members.keys().filter(|account| self.is_adult(account))
    }

    /// What applies to a child here, if it is one. None if nothing was decided about that person or group.
    pub fn decision(&self, child: &AccountId, rule: Rule, about: &About) -> Option<bool> {
        self.decided.get(&(*child, rule, *about)).copied()
    }

    pub fn limit(&self, child: &AccountId, rule: Rule) -> Answer {
        self.limits
            .get(&(*child, rule))
            .copied()
            .unwrap_or(Answer::Ask)
    }

    /// Everyone who gets the key of the group.
    pub(super) fn key_holders(&self) -> impl Iterator<Item = &Card> {
        self.members
            .values()
            .flat_map(|member| member.devices.values())
            .filter(|card| !card.shared)
    }
}

/// Whether one operation comes after another.
fn is_before(past: &Past, one: usize, two: usize) -> bool {
    past.node(two).before.has(one)
}

fn at_once(past: &Past, one: usize, two: usize) -> bool {
    one != two && !is_before(past, one, two) && !is_before(past, two, one)
}

/// Those that none of the others comes after, the lowest hash first.
fn newest<T: Copy>(past: &Past, all: &[(usize, T)]) -> Vec<(usize, T)> {
    let mut newest: Vec<(usize, T)> = all
        .iter()
        .filter(|(at, _)| !all.iter().any(|(other, _)| is_before(past, *at, *other)))
        .copied()
        .collect();
    newest.sort_by_key(|(at, _)| past.node(*at).hash);
    newest
}

/// The value that counts of several, and which one that is.
fn latest<T: Copy>(past: &Past, all: &[(usize, T)]) -> Option<(usize, T)> {
    newest(past, all).into_iter().next()
}

/// Someone has come in.
#[derive(Clone, Copy)]
struct Entrance<'a> {
    invite: usize,
    role: Role,
    shown: &'a str,
    cards: &'a [Card],
    others: u16,
    replaces: bool,
    by: Option<AccountId>,
}

/// Someone else, or the person, has ended that.
struct End {
    at: usize,
    whom: AccountId,
    is_removal: bool,
    /// Two have removed each other, or one has removed the other who has lowered the role of the first. Then, both stay, without power.
    is_mutual: bool,
}

type Of<'a, K, T> = BTreeMap<K, Vec<(usize, T)>>;

/// The state after these operations. The first one always counts.
pub(super) fn state_of(past: &Past, counts: &Bits) -> State {
    let mut state = State {
        kind: Kind::Household,
        name: String::new(),
        time: 0,
        members: BTreeMap::new(),
        invited: BTreeMap::new(),
        open: false,
        key: None,
        limits: BTreeMap::new(),
        decided: BTreeMap::new(),
        questions: Vec::new(),
    };
    let mut names: Vec<(usize, &str)> = Vec::new();
    let mut open: Vec<(usize, bool)> = Vec::new();
    let mut invites: Of<AccountId, &Action> = BTreeMap::new();
    let mut used: BTreeSet<OpHash> = BTreeSet::new();
    let mut entrances: Of<AccountId, Entrance> = BTreeMap::new();
    let mut roles: Of<AccountId, Role> = BTreeMap::new();
    let mut devices: Of<AccountId, (&[Card], &[DeviceId], u16)> = BTreeMap::new();
    let mut limits: Of<(AccountId, Rule), Answer> = BTreeMap::new();
    let mut decided: Of<(AccountId, Rule, About), bool> = BTreeMap::new();
    let mut asked: Of<(AccountId, Rule, About), &str> = BTreeMap::new();
    let mut ends: Vec<End> = Vec::new();
    // Who has lost power by whom.
    let mut hits: Vec<(usize, AccountId)> = Vec::new();

    for at in counts.iter() {
        let node = past.node(at);
        let author = node.body.author;
        match &node.body.action {
            Action::Genesis {
                kind,
                name,
                shown,
                card,
                others,
                time,
            } => {
                (state.kind, state.time) = (*kind, *time);
                names.push((at, name));
                let cards = std::slice::from_ref(card);
                let entrance = Entrance {
                    invite: at,
                    role: Role::Organizer,
                    shown,
                    cards,
                    others: *others,
                    replaces: true,
                    by: None,
                };
                entrances.entry(author).or_default().push((at, entrance));
            }
            action @ Action::Invite { account, .. } => {
                invites.entry(*account).or_default().push((at, action))
            }
            Action::Accept {
                invite,
                role,
                shown,
                cards,
                others,
            } => {
                used.insert(*invite);
                let Some(invite) = past.find(invite) else {
                    continue;
                };
                let by = Some(past.node(invite).body.author);
                let entrance = Entrance {
                    invite,
                    role: *role,
                    shown,
                    cards,
                    others: *others,
                    replaces: node.body.replaces,
                    by,
                };
                entrances.entry(author).or_default().push((at, entrance));
            }
            Action::Role { account, role } => {
                roles.entry(*account).or_default().push((at, *role));
                if node.body.lowers {
                    hits.push((at, *account));
                }
            }
            Action::Leave => ends.push(End {
                at,
                whom: author,
                is_removal: false,
                is_mutual: false,
            }),
            Action::Remove(account) => {
                hits.push((at, *account));
                ends.push(End {
                    at,
                    whom: *account,
                    is_removal: true,
                    is_mutual: false,
                });
            }
            Action::Rename(name) => names.push((at, name)),
            Action::Open(value) => open.push((at, *value)),
            Action::Devices {
                add,
                remove,
                others,
            } => {
                devices
                    .entry(author)
                    .or_default()
                    .push((at, (&add[..], &remove[..], *others)));
            }
            Action::Limit {
                child,
                rule,
                answer,
            } => limits
                .entry((*child, *rule))
                .or_default()
                .push((at, *answer)),
            Action::Ask { rule, about, shown } => asked
                .entry((author, *rule, *about))
                .or_default()
                .push((at, shown)),
            Action::Decide {
                child,
                rule,
                about,
                allow,
            } => decided
                .entry((*child, *rule, *about))
                .or_default()
                .push((at, *allow)),
            Action::Key { .. } | Action::Unknown { .. } => {}
        }
    }
    for end in ends.iter_mut().filter(|end| end.is_removal) {
        let author = past.node(end.at).body.author;
        end.is_mutual = hits
            .iter()
            .any(|(at, whom)| *whom == author && at_once(past, *at, end.at));
    }

    state.name = latest(past, &names)
        .map(|(_, name)| name.to_owned())
        .unwrap_or_default();
    state.open = latest(past, &open).is_some_and(|(_, open)| open);
    for (account, mut all) in entrances {
        let ended = |at: usize, invite: usize| {
            let by = |end: &&End| {
                is_before(past, at, end.at) || (end.is_removal && is_before(past, invite, end.at))
            };
            ends.iter()
                .filter(|end| end.whom == account && !end.is_mutual)
                .any(|end| by(&end))
        };
        all.retain(|(at, entrance)| !ended(*at, entrance.invite));
        // Someone who was there and only took another role is gone, too, if they were removed at the same time.
        let starts: Vec<usize> = all
            .iter()
            .filter(|(_, entrance)| entrance.replaces)
            .map(|(at, _)| *at)
            .collect();
        all.retain(|(at, entrance)| {
            entrance.replaces || starts.iter().any(|start| is_before(past, *start, *at))
        });
        let roles = roles.remove(&account).unwrap_or_default();
        let devices = devices.remove(&account).unwrap_or_default();
        if let Some(member) = member_of(past, state.kind, &account, &all, &roles, &devices, &ends) {
            state.members.insert(account, member);
        }
    }
    for (account, all) in invites {
        let is_gone = |at: usize| {
            ends.iter()
                .any(|end| end.whom == account && end.is_removal && is_before(past, at, end.at))
        };
        // One that comes after another takes its place, also if it was used.
        let Some((
            at,
            Action::Invite {
                role,
                shown,
                devices,
                ..
            },
        )) = latest(past, &all)
        else {
            continue;
        };
        let node = past.node(at);
        if !used.contains(&node.hash) && !is_gone(at) {
            let (invite, by, name) = (node.hash, node.body.author, shown.clone());
            state.invited.insert(
                account,
                Invited {
                    invite,
                    by,
                    role: *role,
                    name,
                    devices: devices.clone(),
                    at,
                },
            );
        }
    }

    let children = state
        .members
        .iter()
        .filter(|(_, member)| member.role == Role::Child);
    let children: BTreeSet<AccountId> = children.map(|(account, _)| *account).collect();
    let is_child = |account: &AccountId| children.contains(account);
    for ((child, rule), all) in limits.into_iter().filter(|((child, _), _)| is_child(child)) {
        if let Some(answer) = newest(past, &all)
            .into_iter()
            .map(|(_, answer)| answer)
            .max()
        {
            state.limits.insert((child, rule), answer);
        }
    }
    for ((child, rule, about), all) in asked.into_iter().filter(|((child, ..), _)| is_child(child))
    {
        let Some((at, name)) = latest(past, &all) else {
            continue;
        };
        let answers = decided.get(&(child, rule, about)).into_iter().flatten();
        if answers
            .into_iter()
            .all(|(answer, _)| is_before(past, *answer, at))
        {
            state.questions.push(Question {
                id: past.node(at).hash,
                child,
                rule,
                about,
                name: name.to_owned(),
            });
        }
    }
    for ((child, rule, about), all) in decided
        .into_iter()
        .filter(|((child, ..), _)| is_child(child))
    {
        // If two adults answer at once, both have to allow it.
        state.decided.insert(
            (child, rule, about),
            newest(past, &all).into_iter().all(|(_, allow)| allow),
        );
    }
    state.key = key_of(past, counts, &state);
    state
}

fn member_of(
    past: &Past,
    kind: Kind,
    account: &AccountId,
    entrances: &[(usize, Entrance)],
    roles: &[(usize, Role)],
    devices: &[(usize, (&[Card], &[DeviceId], u16))],
    ends: &[End],
) -> Option<Member> {
    let (_, entrance) = latest(past, entrances)?;
    // Of several at once, the one with the least power.
    let mut all_roles: Vec<(usize, Role)> = entrances
        .iter()
        .map(|(at, entrance)| (*at, entrance.role))
        .collect();
    all_roles.extend(roles);
    let given = newest(past, &all_roles);
    let mut role = given
        .iter()
        .map(|(_, role)| *role)
        .min_by_key(|role| power(*role))?;
    let role_by: Vec<usize> = given
        .iter()
        .filter(|(_, one)| *one == role)
        .map(|(at, _)| *at)
        .collect();
    let is_lowered = |end: &End| {
        end.whom == *account
            && end.is_mutual
            && !role_by.iter().all(|at| is_before(past, end.at, *at))
    };
    if power(role) > 1 && ends.iter().any(is_lowered) {
        role = ordinary(kind);
    }

    // Whatever was before someone came in with a new device doesn't count any more.
    let starts: Vec<usize> = entrances
        .iter()
        .filter(|(_, entrance)| entrance.replaces)
        .map(|(at, _)| *at)
        .collect();
    let counts = |at: usize| !starts.iter().any(|start| is_before(past, at, *start));
    let mut added: BTreeMap<DeviceId, Vec<(usize, &Card)>> = BTreeMap::new();
    let mut removed: Vec<(usize, DeviceId)> = Vec::new();
    let mut others: Vec<(usize, u16)> = Vec::new();
    for (at, entrance) in entrances.iter().filter(|(at, _)| counts(*at)) {
        for card in entrance.cards {
            added.entry(card.device).or_default().push((*at, card));
        }
        others.push((*at, entrance.others));
    }
    for (at, (add, remove, more)) in devices.iter().filter(|(at, _)| counts(*at)) {
        for card in *add {
            added.entry(card.device).or_default().push((*at, card));
        }
        removed.extend(remove.iter().map(|device| (*at, *device)));
        others.push((*at, *more));
    }
    let (mut known, mut device_by) = (BTreeMap::new(), BTreeMap::new());
    for (device, mut all) in added {
        all.retain(|(at, _)| {
            !removed
                .iter()
                .any(|(end, whom)| *whom == device && is_before(past, *at, *end))
        });
        if let Some((_, card)) = latest(past, &all) {
            known.insert(device, card.clone());
            device_by.insert(
                device,
                all.iter()
                    .filter(|(_, one)| *one == card)
                    .map(|(at, _)| *at)
                    .collect(),
            );
        }
    }
    Some(Member {
        name: entrance.shown.to_owned(),
        role,
        by: entrance.by,
        devices: known,
        others: latest(past, &others).map_or(0, |(_, others)| others),
        role_by,
        device_by,
    })
}

fn key_of(past: &Past, counts: &Bits, state: &State) -> Option<KeyState> {
    let keys = || {
        counts
            .iter()
            .filter_map(|at| match &past.node(at).body.action {
                Action::Key {
                    generation,
                    check,
                    wrapped,
                    ..
                } => Some((past.node(at).body.author, *generation, *check, wrapped)),
                _ => None,
            })
    };
    // The highest generation, and of two that were made at once the lower one.
    let (generation, check) = keys()
        .map(|(_, generation, check, _)| (generation, check))
        .min_by_key(|(at, check)| (std::cmp::Reverse(*at), *check))?;
    let holders: BTreeSet<BoxId> = state.key_holders().map(|card| card.box_key.id()).collect();
    let (mut have, mut clean) = (BTreeSet::new(), true);
    for (author, _, _, wrapped) in keys().filter(|(_, _, one, _)| *one == check) {
        // Whoever has made it knows it, whoever it is wrapped for.
        clean &= state.members.contains_key(&author);
        have.extend(wrapped.iter().map(|(whom, _)| *whom));
    }
    Some(KeyState {
        generation,
        check,
        clean: clean && have.is_subset(&holders),
        missing: holders.difference(&have).copied().collect(),
    })
}

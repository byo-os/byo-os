//! All shared groups that one is in, and what follows from them on this device.

use std::collections::{BTreeMap, BTreeSet};

use super::log::Group;
use super::operation::{About, Rule};
use super::state::State;
use crate::account::Log;
use crate::channel::Peer;
use crate::grants::{Answer, Feature, Membership, Role, Who};
use crate::people::{People, PersonState};
use crate::{AccountId, Error, GroupId, Result};

const MOST_GROUPS: usize = 64;

/// Whether a child can do something by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Need {
    /// Nobody has to be asked, also if this isn't a child.
    Nothing,
    /// The adults of these. One of them is enough.
    Ask(Vec<GroupId>),
    /// They have decided against it.
    Refused,
}

#[derive(Clone, Debug)]
pub struct Groups {
    account: AccountId,
    all: BTreeMap<GroupId, Group>,
    /// Whose administrators may manage this device, without this account being in them.
    watched: BTreeMap<GroupId, Group>,
}

fn is_child(state: &State, account: &AccountId) -> bool {
    state.role(account) == Some(Role::Child)
}

fn put(groups: &mut BTreeMap<GroupId, Group>, group: Group) -> Result<()> {
    if let Some(known) = groups.get_mut(&group.id()) {
        let new = group.since(&known.heads());
        known.insert_all(new.iter().map(|operation| &operation[..]));
        return Ok(());
    }
    if groups.len() >= MOST_GROUPS {
        return Err(Error::Full);
    }
    groups.insert(group.id(), group);
    Ok(())
}

impl Groups {
    pub fn new(account: AccountId) -> Groups {
        Groups {
            account,
            all: BTreeMap::new(),
            watched: BTreeMap::new(),
        }
    }

    pub fn get(&self, id: &GroupId) -> Option<&Group> {
        self.all.get(id)
    }

    pub fn get_mut(&mut self, id: &GroupId) -> Option<&mut Group> {
        self.all.get_mut(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Group> {
        self.all.values()
    }

    /// One that this device made or got. If it is there, both are put together.
    pub fn put(&mut self, group: Group) -> Result<()> {
        put(&mut self.all, group)
    }

    /// A team that manages this device, see `visit::enroll`. It gives nobody anything but `manage`, and only if there is a grant for it.
    pub fn watch(&mut self, group: Group) -> Result<()> {
        put(&mut self.watched, group)
    }

    pub fn unwatch(&mut self, id: &GroupId) {
        self.watched.remove(id);
    }

    pub fn watched(&self) -> impl Iterator<Item = &Group> {
        self.watched.values()
    }

    /// For the feature `manage` alone, if `who` knows nobody: an administrator of a team that manages this device.
    pub fn manager(&self, peer: &Peer) -> Option<Who> {
        let mut found: Option<Who> = None;
        for group in self.watched.values() {
            let Some((account, card)) = group.state().by_peer(peer) else {
                continue;
            };
            // An organizer can do whatever an administrator does.
            if card.is_shared()
                || !matches!(
                    group.state().role(account),
                    Some(Role::Administrator | Role::Organizer)
                )
            {
                continue;
            }
            let who = found.get_or_insert_with(|| Who {
                device: card.proven(),
                person: *account,
                own: false,
                confirmed: false,
                shared: false,
                doubted: false,
                groups: Vec::new(),
            });
            if who.person != *account {
                return None;
            }
            who.groups.push(Membership {
                group: group.id().to_string(),
                kind: group.state().kind,
                role: Role::Administrator,
            });
        }
        found
    }

    /// After one has left, or doesn't want to join. Other devices still may send it.
    pub fn drop(&mut self, id: &GroupId) {
        self.all.remove(id);
    }

    /// Those that someone is in together with this account.
    fn shared_with<'a>(
        &'a self,
        account: &'a AccountId,
    ) -> impl Iterator<Item = (&'a Group, Role)> {
        let mine = self
            .all
            .values()
            .filter(|group| group.state().members.contains_key(&self.account));
        mine.filter_map(|group| Some((group, group.state().role(account)?)))
    }

    /// Who is at the other end: `People::who`, with the groups that both are in, and members that are only known from there. A group only counts
    /// for the devices that it knows.
    pub fn who(&self, own: &Log, people: &People, peer: &Peer) -> Option<Who> {
        let known = people.who(own, peer);
        if known.as_ref().is_some_and(|who| who.own) {
            return known;
        }
        let mut found = known;
        for group in self
            .all
            .values()
            .filter(|group| group.state().members.contains_key(&self.account))
        {
            let Some((account, card)) = group.state().by_peer(peer) else {
                continue;
            };
            if *account == self.account {
                // Our own log doesn't have it, so it was removed there, or somebody pretends.
                return None;
            }
            let is_known = |who: &Who| who.person == *account;
            match &found {
                // The same device for two people. One of them isn't telling the truth.
                Some(who) if !is_known(who) => return None,
                Some(_) => {}
                None => {
                    if people
                        .notes
                        .person(account)
                        .is_some_and(|person| person.state == PersonState::Blocked)
                    {
                        return None;
                    }
                    found = Some(Who {
                        device: card.proven(),
                        person: *account,
                        own: false,
                        confirmed: false,
                        shared: card.is_shared(),
                        // We know their account, and this device isn't in it.
                        doubted: people
                            .log(account)
                            .is_some_and(|log| log.state().by_peer(peer).is_none()),
                        groups: Vec::new(),
                    });
                }
            }
            if let (Some(who), Some(role)) = (&mut found, group.state().role(account)) {
                who.shared |= card.is_shared();
                who.groups.push(Membership {
                    group: group.id().to_string(),
                    kind: group.state().kind,
                    role,
                });
            }
        }
        found
    }

    // Children.

    /// The groups in which this account is a child. `managed` is what its own log says (`account::State::managed`): of one that isn't here yet,
    /// nobody knows whether that has changed.
    fn families<'a>(&'a self, managed: &'a BTreeSet<GroupId>) -> Vec<(GroupId, Option<&'a State>)> {
        let mut families: Vec<(GroupId, Option<&State>)> = self
            .all
            .values()
            .filter(|group| is_child(group.state(), &self.account))
            .map(|group| (group.id(), Some(group.state())))
            .collect();
        families.extend(
            managed
                .iter()
                .filter(|id| !self.all.contains_key(*id))
                .map(|id| (*id, None)),
        );
        families
    }

    pub fn is_child(&self, managed: &BTreeSet<GroupId>) -> bool {
        !self.families(managed).is_empty()
    }

    /// Whether this account can do something, or has to ask adults first, for each family with `Group::ask`.
    pub fn need(&self, managed: &BTreeSet<GroupId>, rule: Rule, about: &About) -> Need {
        // Those in the family are no strangers, and neither is the family itself.
        let is_inside = match about {
            About::Person(person) => {
                *person == self.account
                    || self
                        .shared_with(person)
                        .any(|(group, _)| is_child(group.state(), &self.account))
            }
            _ => false,
        };
        let mut families = self.families(managed);
        if let (Rule::Leave, About::Group(leaving)) = (rule, about) {
            families.retain(|(id, _)| id == leaving);
        }
        if families.is_empty() || is_inside {
            return Need::Nothing;
        }
        let about = if rule == Rule::Leave {
            &About::Here
        } else {
            about
        };
        let decisions: Vec<bool> = families
            .iter()
            .filter_map(|(_, state)| state.as_ref()?.decision(&self.account, rule, about))
            .collect();
        if !decisions.is_empty() {
            // Of two families, one that is against it is enough.
            return if decisions.iter().all(|allow| *allow) {
                Need::Nothing
            } else {
                Need::Refused
            };
        }
        let limit = |state: &Option<&State>| {
            state.map_or(Answer::Ask, |state| state.limit(&self.account, rule))
        };
        match families.iter().map(|(_, state)| limit(state)).max() {
            Some(Answer::Always) => Need::Nothing,
            Some(Answer::Never) => Need::Refused,
            _ => Need::Ask(
                families
                    .into_iter()
                    .filter(|(_, state)| state.is_some())
                    .map(|(id, _)| id)
                    .collect(),
            ),
        }
    }

    /// What others get at most on the device of a child, whatever its grants say: the stricter of this and `Grants::answer` counts.
    pub fn at_least(&self, managed: &BTreeSet<GroupId>, who: &Who, feature: Feature) -> Answer {
        if who.own || !self.is_child(managed) {
            return Answer::Always;
        }
        if matches!(feature, Feature::Shell) {
            return Answer::Never;
        }
        let is_inside = self.shared_with(&who.person).any(|(group, _)| {
            is_child(group.state(), &self.account)
                && who
                    .groups
                    .iter()
                    .any(|one| one.group == group.id().to_string())
        });
        if is_inside {
            return Answer::Always;
        }
        let person = About::Person(who.person);
        if self.need(managed, Rule::Contacts, &person) != Need::Nothing {
            return Answer::Never;
        }
        let rule = match feature {
            Feature::Screen | Feature::App => Rule::Screen,
            Feature::Control => Rule::Control,
            Feature::Send => Rule::Send,
            Feature::Manage | Feature::Agents | Feature::Search => return Answer::Never,
            _ => return Answer::Always,
        };
        let families = self.families(managed);
        // Only if an adult has agreed to this person, not if children may add anyone.
        let is_agreed = families.iter().any(|(_, state)| {
            state.is_some_and(|state| {
                state.decision(&self.account, Rule::Contacts, &person) == Some(true)
            })
        });
        let is_refused =
            |state: &State| state.decision(&self.account, rule, &person) == Some(false);
        if is_agreed
            && !families
                .iter()
                .any(|(_, state)| state.is_some_and(is_refused))
        {
            return Answer::Always;
        }
        if self.need(managed, rule, &person) == Need::Nothing {
            Answer::Always
        } else {
            Answer::Never
        }
    }
}

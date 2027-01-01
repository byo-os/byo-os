//! Shared groups: families, households and teams. Each is a signed log that all members have, and pass on to each other. What a
//! group says about its members only counts for devices that it knows, and what each member lets the others do is still up to them.
//! This also has what children have to ask for.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::flag_if;
use byo_kit::props::get;
use byo_kit::tr;
use byo_link::account::{Device, Log};
use byo_link::channel::Peer;
use byo_link::grants::{Answer, Kind, Role, Who};
use byo_link::group::{About, Card, Group, Groups, Me, Need, Rule, State, Sync, What};
use byo_link::people::{Person, PersonState};
use byo_link::{AccountId, DeviceId, GroupId, OpHash, TransportId, plain_name};

use super::letters::Letter;
use super::objects::All;
use super::talk::Say;
use super::{Service, now, pair};
use crate::clock;
use crate::store::{Found, Raising};

type Answered = Result<Vec<Prop>, &'static str>;

const DONE: Answered = Ok(Vec::new());
/// How many groups can be on their way to us at once
const MOST_COMING: usize = 8;
/// How long someone who isn't in a group any more has to hear that
const GOODBYE: Duration = Duration::from_secs(10);
/// How long a group is kept that we have left, so that the others can still hear of it, in seconds
const LEFT: u64 = 30 * 86_400;
const MOST_KEPT: usize = 2000;
/// How long a new device waits for the family that its child should be in, in seconds
const RAISING: u64 = 600;
const MOST_ADDRESSES: usize = 16;
/// How many adults get a piece of the recovery key of a child by themselves
const HELPERS: usize = 2;

pub(super) struct Work {
    pub all: Groups,
    /// Whose groups these are
    account: Option<AccountId>,
    /// Those of which only a part is there
    coming: BTreeMap<(TransportId, GroupId), Group>,
    closing: BTreeMap<TransportId, Instant>,
    /// Finding these means reading the whole history.
    decisions: BTreeMap<GroupId, Vec<Decision>>,
    /// Devices of ours that a group should know once they are there
    wanted: BTreeMap<GroupId, BTreeSet<DeviceId>>,
}

impl Work {
    pub fn new(account: Option<AccountId>, there: Vec<Group>) -> Self {
        let mut all = Groups::new(account.unwrap_or(AccountId([0; 32])));
        let mut decisions = BTreeMap::new();
        for group in there {
            decisions.insert(group.id(), decided(&group));
            if let Err(e) = all.put(group) {
                tracing::error!("a group can't be used: {e}");
            }
        }
        Self {
            all,
            account,
            coming: BTreeMap::new(),
            closing: BTreeMap::new(),
            decisions,
            wanted: BTreeMap::new(),
        }
    }

    /// Members that aren't any more, but still have to hear that
    pub fn closing(&self) -> impl Iterator<Item = &TransportId> {
        self.closing.keys()
    }
}

/// How adults have answered, which counts now
struct Decision {
    id: OpHash,
    by: AccountId,
    child: AccountId,
    rule: Rule,
    about: About,
    is_allowed: bool,
}

fn decided(group: &Group) -> Vec<Decision> {
    let mut latest = BTreeMap::new();
    for entry in group.history() {
        if let What::Decided(child, rule, about, is_allowed) = entry.what
            && entry.counts
            && group.state().decided.get(&(child, rule, about)) == Some(&is_allowed)
        {
            let decision = Decision {
                id: entry.hash,
                by: entry.account,
                child,
                rule,
                about,
                is_allowed,
            };
            latest.insert((child, rule, about), decision);
        }
    }
    latest.into_values().collect()
}

/// For programs. Getting to know someone is about people for them.
fn rule_word(rule: Rule) -> &'static str {
    match rule {
        Rule::Contacts => "people",
        other => other.name(),
    }
}

fn rule_of(word: &str) -> Option<Rule> {
    Rule::ALL.into_iter().find(|r| rule_word(*r) == word)
}

/// Whether the group would be without an organizer if this one wasn't
fn is_last(state: &State, account: &AccountId) -> bool {
    let is = |member: &AccountId| state.role(member) == Some(Role::Organizer);
    is(account) && state.members.len() > 1 && !state.members.keys().any(|m| m != account && is(m))
}

fn about_id(about: &About) -> Option<String> {
    match about {
        About::Here => None,
        About::Person(person) => Some(person.to_string()),
        About::Group(group) => Some(group.to_string()),
    }
}

/// The devices that can accept an invitation, each with the key that it has now
fn invitable(log: &Log) -> Vec<(DeviceId, DeviceId)> {
    let devices = log.state().devices.values().filter(|d| !d.shared);
    devices.map(|d| (d.id, d.sign.id())).collect()
}

impl Service {
    // -- Who is there ------------------------------------------------------------------------------------------------

    fn is_in(&self, group: &State) -> bool {
        self.account()
            .is_some_and(|a| group.members.contains_key(&a))
    }

    /// Those that this account is a member of
    fn own_groups(&self) -> impl Iterator<Item = &Group> {
        self.groups.all.iter().filter(|g| self.is_in(g.state()))
    }

    /// The devices of others that we only know from groups or also from there. Those of our own account are in our log.
    fn cards(&self) -> impl Iterator<Item = (&AccountId, &Card)> {
        let own = self.account();
        let members = self.own_groups().flat_map(|g| &g.state().members);
        let members = members.filter(move |(account, _)| Some(**account) != own);
        members
            .flat_map(|(account, member)| member.devices.values().map(move |card| (account, card)))
    }

    pub(super) fn card_of(&self, key: &TransportId) -> Option<(&AccountId, &Card)> {
        self.cards().find(|(_, card)| card.transport() == key)
    }

    pub(super) fn card_of_device(&self, device: &DeviceId) -> Option<(&AccountId, &Card)> {
        self.cards().find(|(_, card)| card.proven() == *device)
    }

    /// A device that we know, from the log of its account or from a group
    pub(super) fn peer_by_id(&self, id: &DeviceId) -> Option<Peer> {
        let device = self.by_id(id).map(|d| (d.id, &d.sign, d.transport));
        let device = device.or_else(|| {
            self.card_of_device(id)
                .map(|(_, c)| (c.proven(), c.sign(), *c.transport()))
        });
        device.map(|(device, sign, transport)| Peer {
            device,
            sign: sign.clone(),
            transport,
        })
    }

    /// As its account calls it. Members only say it themselves.
    pub(super) fn name_of_device(&self, id: &DeviceId) -> Option<String> {
        let known = self.by_id(id).map(|d| d.name.clone());
        known.or_else(|| {
            let (_, card) = self.card_of_device(id)?;
            self.kept
                .abouts
                .get(card.transport())
                .map(|a| a.name.clone())
                .filter(|n| !n.is_empty())
        })
    }

    pub(super) fn kind_of_group(&self, id: &str) -> Option<Kind> {
        self.groups
            .all
            .get(&id.parse().ok()?)
            .map(|g| g.state().kind)
    }

    pub(super) fn devices_of_member(&self, person: &AccountId) -> Vec<TransportId> {
        self.cards()
            .filter(|(p, _)| *p == person)
            .map(|(_, card)| *card.transport())
            .collect()
    }

    /// All devices of other members, once each
    pub(super) fn devices_of_members(&self) -> BTreeSet<TransportId> {
        self.cards().map(|(_, card)| *card.transport()).collect()
    }

    /// What a member calls themselves. Someone in our contacts has the name from there.
    pub(super) fn name_of_person(&self, person: &AccountId) -> Option<String> {
        let known = self.people.notes.person(person).map(|p| p.name);
        known.or_else(|| {
            let members = self.groups.all.iter().find_map(|g| {
                let state = g.state();
                let member = state.members.get(person).map(|m| m.name.clone());
                member.or_else(|| state.invited.get(person).map(|i| i.name.clone()))
            });
            members.filter(|name| !name.is_empty())
        })
    }

    /// Someone whom we have agreed to connect with ourselves
    pub(super) fn is_contact(&self, person: &AccountId) -> bool {
        self.people
            .notes
            .person(person)
            .is_some_and(|p| p.state == PersonState::Accepted)
    }

    /// Whether the account of this device is that of a child
    pub(super) fn is_child(&self) -> bool {
        self.log
            .as_ref()
            .is_some_and(|l| self.groups.all.is_child(&l.state().managed))
    }

    /// What counts whatever the grants say: the switch for notifications, and what adults have decided about this one, if we are
    /// a child
    pub(super) fn at_least(&self, who: &Who, feature: byo_link::grants::Feature) -> Answer {
        if feature == byo_link::grants::Feature::Notifications && !self.gives_notifications {
            return Answer::Never;
        }
        let managed = self.log.as_ref().map(|l| &l.state().managed);
        managed.map_or(Answer::Never, |m| self.groups.all.at_least(m, who, feature))
    }

    /// What someone is in the groups that we share, which programs may have been told
    pub(super) fn roles_of(who: &Who) -> Vec<(String, Role)> {
        let shared = who.groups.iter().filter(|g| g.kind != Kind::List);
        let mut roles: Vec<(String, Role)> = shared.map(|g| (g.group.clone(), g.role)).collect();
        roles.sort_by(|a, b| a.0.cmp(&b.0));
        roles
    }

    // -- Children ----------------------------------------------------------------------------------------------------

    /// Whether we may do something. If adults have to allow it, they are asked, and someone has to try again later.
    fn permitted(&mut self, rule: Rule, about: About, shown: &str) -> Result<(), &'static str> {
        let managed = self
            .log
            .as_ref()
            .map(|l| l.state().managed.clone())
            .unwrap_or_default();
        match self.groups.all.need(&managed, rule, &about) {
            Need::Nothing => Ok(()),
            Need::Refused => Err("not-allowed"),
            Need::Ask(groups) if groups.is_empty() => Err("not-ready"),
            Need::Ask(groups) => {
                let about = if rule == Rule::Leave {
                    About::Here
                } else {
                    about
                };
                for group in groups {
                    self.change_group(&group, |group, me| group.ask(me, rule, about, shown))?;
                }
                Err("asked")
            }
        }
    }

    /// Before someone becomes a contact
    pub(super) fn may_know(&mut self, person: &AccountId, name: &str) -> Result<(), &'static str> {
        self.permitted(Rule::Contacts, About::Person(*person), name)
    }

    /// The first of our devices does what only one of them has to.
    fn is_first(&self) -> bool {
        let log = self.log.as_ref();
        let first = log.and_then(|l| {
            l.state()
                .devices
                .values()
                .filter(|d| !d.shared)
                .map(|d| d.id)
                .min()
        });
        first == Some(self.me())
    }

    /// Adults can help a child to get back in, without anyone having to think of that before.
    pub(super) fn trust_adults(&mut self) {
        if self.recovery.is_none() || !self.is_child() || !self.is_first() {
            return;
        }
        let Some(own) = self.account() else {
            return;
        };
        // Each of them needs our log to open its piece, so only contacts can.
        let families = self
            .own_groups()
            .map(Group::state)
            .filter(|s| s.role(&own) == Some(Role::Child));
        let adults: BTreeSet<AccountId> = families.flat_map(|s| s.adults().copied()).collect();
        for adult in adults {
            if self.kept.ways.people.len() >= HELPERS {
                return;
            }
            let is_new = !self.kept.ways.people.contains_key(&adult);
            // Without the log of their account, nobody can say which devices are theirs.
            if is_new
                && self.is_contact(&adult)
                && self.people.log(&adult).is_some()
                && let Err(e) = self.trust(&[val("person", adult.to_string())])
            {
                tracing::warn!("an adult can't help to recover this account: {e}");
            }
        }
    }

    // -- The first device of a child ---------------------------------------------------------------------------------

    pub(super) fn can_set_up_child(&self, props: &[Prop]) -> bool {
        let group = self
            .group_id(props)
            .and_then(|id| self.groups.all.get(&id))
            .map(Group::state);
        let may = |s: &State| {
            s.kind == Kind::Family && self.account().is_some_and(|a| s.may_organize(&a))
        };
        group.is_some_and(may) && !plain_name(get(props, "name").unwrap_or_default()).is_empty()
    }

    /// The account of the child is new, and is called as its device until it is in the family.
    pub(super) fn name_child(&mut self, child: &AccountId, name: &str) {
        let Some(mut person) = self.people.notes.person(child).filter(|_| !name.is_empty()) else {
            return;
        };
        name.clone_into(&mut person.name);
        if let Err(e) = self.people.notes.put_person(&person, clock::wall()) {
            tracing::warn!("a child can't be named: {e}");
        }
    }

    pub(super) fn invite_child(
        &mut self,
        group: &GroupId,
        child: &AccountId,
    ) -> Result<(), &'static str> {
        let props = [
            val("group", group.to_string()),
            val("person", child.to_string()),
            val("role", Role::Child.name()),
        ];
        self.invite_member(&props).map(|_| ())
    }

    pub(super) fn wait_for_family(&mut self, adult: &AccountId) {
        self.kept.raising = Some(Raising {
            by: Some(*adult),
            until: now() + RAISING,
        });
        self.dirty.kept = true;
    }

    /// Someone here has agreed to become a child in the family of that adult just now.
    fn join_family(&mut self, id: &GroupId, state: &State, account: &AccountId) -> bool {
        let adult = self.kept.raising.as_ref().and_then(|r| r.by);
        let invited = state
            .invited
            .get(account)
            .filter(|i| i.role == Role::Child && Some(i.by) == adult);
        let Some(invited) = invited.filter(|_| state.kind == Kind::Family) else {
            return false;
        };
        self.kept.raising = None;
        self.dirty.kept = true;
        let name = plain_name(&invited.name);
        if let Some(log) = self.log.as_mut().filter(|_| !name.is_empty()) {
            match log.rename(&self.keys, &name) {
                Ok(()) => self.log_changed(),
                Err(e) => tracing::warn!("the account of a child can't be named: {e}"),
            }
        }
        let (invite, others) = (invited.invite, others(self.count_of_devices(), 1));
        let joined = self.change_group(id, |group, me| {
            group.accept(me, &invite, Role::Child, &name, &[], others)
        });
        if let Err(why) = joined {
            tracing::error!("this child can't join its family: {why}");
        } else {
            self.raised_by(adult);
        }
        joined.is_ok()
    }

    /// If nothing came of it, the account that was only made for this goes away again.
    fn tick_raising(&mut self) {
        let Some(raising) = &self.kept.raising else {
            return;
        };
        let is_over = raising.by.is_none() || raising.until < now();
        if !is_over || self.has_open_child() {
            return;
        }
        let was_agreed = raising.by.is_some();
        // The app still shows why it has failed.
        let invites = std::mem::take(&mut self.invites);
        self.sign_out(false);
        self.invites = invites;
        if was_agreed {
            self.notify_about(
                &super::questions::settings("account"),
                tr!("This device wasn’t set up for a child"),
                tr!("The family didn’t answer. Try it again."),
            );
        }
    }

    /// Not a child any more, so the pieces that the adults have shouldn't open anything.
    fn grown_up(&mut self, state: &State) {
        self.notify(
            tr!("You’re no longer a child in your family"),
            tr!("The account is yours alone now."),
        );
        if self.is_child() || !self.is_first() {
            return;
        }
        let before = self.kept.ways.people.len();
        self.kept
            .ways
            .people
            .retain(|person, _| !state.is_adult(person));
        if self.kept.ways.people.len() < before {
            self.kept.ways.time = clock::wall();
            self.dirty.kept = true;
        }
        self.renew_recovery();
    }

    // -- Changes ------------------------------------------------------------------------------------------------------

    fn change_group<T>(
        &mut self,
        id: &GroupId,
        change: impl FnOnce(&mut Group, Me) -> byo_link::Result<T>,
    ) -> Result<T, &'static str> {
        let account = self
            .account()
            .filter(|_| self.is_ready())
            .ok_or("not-ready")?;
        let me = Me {
            keys: &self.keys,
            account,
        };
        let group = self.groups.all.get_mut(id).ok_or("unknown")?;
        let before = group.state().clone();
        let result = change(group, me).map_err(|e| match e {
            byo_link::Error::NotAllowed(why) => {
                tracing::info!("a group can't be changed: {why}");
                "not-allowed"
            }
            e => pair::word(&e),
        })?;
        self.group_changed(id, Some(&before), true);
        Ok(result)
    }

    /// Something in a group is new. `before` is nothing if we didn't have it, and `is_here` says that someone here did that.
    fn group_changed(&mut self, id: &GroupId, before: Option<&State>, is_here: bool) {
        let Some(account) = self.account() else {
            return;
        };
        let state = self.tidy_group(id, &account);
        let Some(state) = state else {
            return;
        };
        if self.join_family(id, &state, &account) {
            return;
        }
        self.dirty.groups.insert(*id);
        self.dirty.network = true;
        self.dirty.shown = true;
        if let Some(group) = self.groups.all.get(id) {
            let decisions = decided(group);
            self.groups.decisions.insert(*id, decisions);
        }
        let was = before.and_then(|b| b.role(&account));
        let is = state.role(&account);
        // Others should never see a child whose own account doesn't say so.
        if is == Some(Role::Child)
            && !self.is_shared()
            && let Some(log) = &mut self.log
            && !log.state().managed.contains(id)
        {
            match log.set_managed(&self.keys, id) {
                Ok(()) => self.log_changed(),
                Err(e) => tracing::error!("this account can't become that of a child: {e}"),
            }
        }
        if was == Some(Role::Child) && matches!(is, Some(Role::Adult | Role::Organizer)) {
            self.grown_up(&state);
        }
        self.keep_track(id, &state, was, is);
        self.tell_news(&state, before, &account, is_here);
        if let Some(before) = before {
            self.say_goodbye(id, before, &state, &account, is_here);
        }
        self.review();
        self.send_group(id);
        self.greet_all();
        self.set_guests();
        self.offer_card(id);
        self.trust_adults();
    }

    /// Give the group a new key if it needs one, and take out devices of ours that aren't in our account any more.
    fn tidy_group(&mut self, id: &GroupId, account: &AccountId) -> Option<State> {
        let is_shared = self.is_shared();
        let own: BTreeSet<DeviceId> = self.log.as_ref()?.state().devices.keys().copied().collect();
        let count = self.count_of_devices();
        let me = Me {
            keys: &self.keys,
            account: *account,
        };
        let group = self.groups.all.get_mut(id)?;
        if !is_shared && group.is_member(me) {
            let known = group
                .state()
                .members
                .get(account)
                .map(|m| m.devices.keys().copied().collect::<Vec<_>>());
            let known = known.unwrap_or_default();
            let gone: Vec<DeviceId> = known.iter().filter(|d| !own.contains(d)).copied().collect();
            let result = match gone.is_empty() {
                true => group.tidy(me).map(|_| ()),
                false => {
                    let others = others(count, known.len() - gone.len());
                    group.set_devices(me, &[], &gone, others)
                }
            };
            if let Err(e) = result {
                tracing::warn!("a group can't be tidied up: {e}");
            }
        }
        Some(group.state().clone())
    }

    fn count_of_devices(&self) -> usize {
        let devices = self
            .log
            .as_ref()
            .map(|l| l.state().devices.values().filter(|d| !d.shared).count());
        devices.unwrap_or_default()
    }

    /// What isn't in the log of the group: when we heard of something, and what it was about.
    fn keep_track(&mut self, id: &GroupId, state: &State, was: Option<Role>, is: Option<Role>) {
        for question in &state.questions {
            if let Some(about) = about_id(&question.about)
                && self.kept.child_names.len() < MOST_KEPT
            {
                self.kept
                    .child_names
                    .insert(about, plain_name(&question.name));
            }
        }
        for decision in self.groups.decisions.get(id).into_iter().flatten() {
            if self.kept.decided.len() < MOST_KEPT {
                self.kept.decided.entry(decision.id).or_insert_with(now);
            }
        }
        if is.is_some() {
            self.kept.left.remove(id);
        } else if was.is_some() {
            self.kept.left.insert(*id, now());
        }
        self.dirty.kept = true;
    }

    fn tell_news(
        &mut self,
        state: &State,
        before: Option<&State>,
        account: &AccountId,
        is_here: bool,
    ) {
        let name = &state.name;
        let is_there = |a: &AccountId| state.members.contains_key(a);
        if let Some(invited) = state.invited.get(account) {
            let old = before
                .and_then(|b| b.invited.get(account))
                .map(|i| i.invite);
            if old != Some(invited.invite) && !self.kept.declined.contains(&invited.invite) {
                let by = self
                    .name_of_person(&invited.by)
                    .unwrap_or_else(|| tr!("Someone").into());
                let title = match (is_there(account), invited.role) {
                    (true, _) => tr!("“{by}” wants to change your role in “{name}”", by, name),
                    (false, _) => tr!("“{by}” has invited you to “{name}”", by, name),
                };
                let place = super::questions::settings("people");
                self.notify_about(&place, &title, tr!("Accept or decline it."));
            }
        }
        let Some(before) = before else {
            return;
        };
        if before.members.contains_key(account) && !is_there(account) && !is_here {
            self.notify(&tr!("You’re no longer in “{name}”", name), "");
        }
        if state.is_adult(account) {
            for question in state
                .questions
                .iter()
                .filter(|q| !before.questions.iter().any(|b| b.id == q.id))
            {
                let child = self
                    .name_of_person(&question.child)
                    .unwrap_or_else(|| tr!("A child").into());
                let about = plain_name(&question.name);
                let title = match question.rule {
                    Rule::Contacts => {
                        tr!("“{child}” wants to connect with “{about}”", child, about)
                    }
                    Rule::Groups => tr!("“{child}” wants to join “{about}”", child, about),
                    Rule::Leave => tr!("“{child}” wants to leave “{name}”", child, name),
                    Rule::Screen | Rule::Control | Rule::Send => {
                        tr!("“{child}” has asked for something", child)
                    }
                };
                let place = super::questions::settings("family");
                self.notify_about(&place, &title, tr!("Allow or refuse it."));
            }
        }
        if state.role(account) == Some(Role::Child) {
            let mine = state
                .decided
                .iter()
                .filter(|((child, ..), _)| child == account);
            for ((_, rule, about), is_allowed) in mine {
                if before.decided.get(&(*account, *rule, *about)) == Some(is_allowed) {
                    continue;
                }
                let what = about_id(about).and_then(|a| self.kept.child_names.get(&a).cloned());
                let what = what.unwrap_or_else(|| name.clone());
                let title = match is_allowed {
                    true => tr!("An adult has allowed what you asked for: “{what}”", what),
                    false => tr!("An adult hasn’t allowed what you asked for: “{what}”", what),
                };
                self.notify(
                    &title,
                    if *is_allowed {
                        tr!("Try it again now.")
                    } else {
                        ""
                    },
                );
            }
        }
    }

    /// Those that aren't in it any more get the log until then, and nothing that comes later.
    fn say_goodbye(
        &mut self,
        id: &GroupId,
        before: &State,
        state: &State,
        account: &AccountId,
        is_here: bool,
    ) {
        let is_there = |key: &TransportId| {
            let mut cards = state.members.values().flat_map(|m| m.devices.values());
            cards.any(|c| c.transport() == key)
        };
        let is_own_end = !state.members.contains_key(account);
        let mut gone = Vec::new();
        for card in before
            .members
            .iter()
            .filter(|(a, _)| *a != account)
            .flat_map(|(_, m)| m.devices.values())
        {
            // If we have left, all others have to hear that.
            if is_own_end || !is_there(card.transport()) {
                gone.push(Peer {
                    device: card.proven(),
                    sign: card.sign().clone(),
                    transport: *card.transport(),
                });
            }
        }
        let Some(group) = self.groups.all.get(id) else {
            return;
        };
        let mut letters = Vec::new();
        for peer in &gone {
            let is_connected = self
                .lines
                .get(&peer.transport)
                .is_some_and(|l| l.talk.is_some());
            for part in Sync::answers(group, peer, &[]).unwrap_or_default() {
                match is_connected {
                    true => self.say(&peer.transport, &Say::Group(part)),
                    // Otherwise, each member would send one.
                    false if is_here => letters.push((peer.transport, Letter::Group(part))),
                    false => {}
                }
            }
        }
        for (key, letter) in letters {
            self.post(&key, &letter);
        }
        for peer in gone {
            self.groups.closing.insert(peer.transport, Instant::now());
        }
    }

    // -- Between devices ---------------------------------------------------------------------------------------------

    /// Someone of whom we may take a group that isn't here yet: another one of our devices, or a contact
    fn may_bring_groups(&self, who: &Who) -> bool {
        match who.own {
            true => who.confirmed && !who.shared,
            false => self.is_contact(&who.person),
        }
    }

    pub(super) fn greet_groups(&mut self, peer: &TransportId) {
        let all: Vec<GroupId> = self.groups.all.iter().map(Group::id).collect();
        for id in &all {
            self.send_group_to(peer, id);
            self.offer_card(id);
        }
        self.want_cards(peer);
        self.pass_on_places(peer);
    }

    fn send_group(&mut self, id: &GroupId) {
        for peer in self.talking() {
            self.send_group_to(&peer, id);
        }
    }

    /// What we have of it, if that is any of their business
    fn send_group_to(&mut self, key: &TransportId, id: &GroupId) {
        let (Some(who), Some(peer), Some(group)) =
            (self.who_is(key), self.peer(key), self.groups.all.get(id))
        else {
            return;
        };
        let state = group.state();
        let may = match who.own {
            true => who.confirmed,
            false => state.by_peer(&peer).is_some() || state.is_invited(&peer),
        };
        if !may {
            return;
        }
        let (sync, heads) = (Sync::heads(group), group.heads());
        // Otherwise, two that can't agree would go on forever.
        let line = self.lines.get_mut(key).filter(|l| l.talk.is_some());
        if line.is_some_and(|l| l.groups.insert(*id, heads.clone()) != Some(heads)) {
            self.say(key, &Say::Group(sync));
        }
    }

    pub(super) fn group_synced(&mut self, key: &TransportId, who: &Who, sync: &Sync) {
        if who.own && !who.confirmed {
            return;
        }
        let id = *sync.group();
        let Sync::Heads { heads, .. } = sync else {
            // A shared device has no say.
            if !(who.own && who.shared) {
                let may_begin = self.may_bring_groups(who);
                self.take_group(key, sync, who.own, may_begin);
            }
            return;
        };
        let Some(group) = self.groups.all.get(&id) else {
            if self.may_bring_groups(who) {
                self.say(key, &Say::Group(Sync::nothing(&id)));
            }
            return;
        };
        if group.heads() == *heads {
            // Now they know who else is in it.
            return self.pass_on_places(key);
        }
        let both = (group.heads(), heads.clone());
        let answers = match (who.own, self.peer(key)) {
            (true, _) => Sync::answers_own(group, heads),
            (false, Some(peer)) => Sync::answers(group, &peer, heads).unwrap_or_default(),
            (false, None) => return,
        };
        for answer in answers {
            self.say(key, &Say::Group(answer));
        }
        // They only send what we don't have after they have heard what we do. Once for each state of both is enough.
        if let Some(line) = self.lines.get_mut(key)
            && line.answered_groups.insert(id, both.clone()) != Some(both)
        {
            line.groups.remove(&id);
        }
        self.send_group_to(key, &id);
    }

    /// A part of a group. All of it is signed, so it doesn't matter who has sent it, but not everybody may bring a new one.
    pub(super) fn take_group(
        &mut self,
        key: &TransportId,
        sync: &Sync,
        is_own: bool,
        may_begin: bool,
    ) {
        let id = *sync.group();
        if let Some(group) = self.groups.all.get_mut(&id) {
            let before = group.state().clone();
            if sync.take(group).is_ok_and(|r| r.new > 0) {
                self.group_changed(&id, Some(&before), false);
            }
            return;
        }
        let Sync::Operations { more, .. } = sync else {
            return;
        };
        if !may_begin {
            return;
        }
        let slot = (*key, id);
        let group = match self.groups.coming.remove(&slot) {
            Some(mut group) => sync.take(&mut group).map(|_| group),
            None => sync.start(),
        };
        let group = match group {
            Ok(group) => group,
            Err(e) => return tracing::info!("a group makes no sense: {e}"),
        };
        if *more {
            if self.groups.coming.len() >= MOST_COMING {
                self.groups.coming.clear();
            }
            self.groups.coming.insert(slot, group);
            return;
        }
        self.keep_group(group, is_own);
    }

    /// One that we didn't have. From others, it has to be an invitation by someone that we know.
    fn keep_group(&mut self, group: Group, is_own: bool) {
        let Some(account) = self.account().filter(|_| self.is_ready()) else {
            return;
        };
        let me = Me {
            keys: &self.keys,
            account,
        };
        let state = group.state();
        let invitation = group.invitation(me);
        let is_fine = match is_own {
            true => self.is_in(state) || state.invited.contains_key(&account),
            false => invitation.is_some_and(|i| self.is_really(state, &i.by)),
        };
        let is_declined = !self.is_in(state)
            && invitation.is_some_and(|i| self.kept.declined.contains(&i.invite));
        if !is_fine || is_declined {
            return;
        }
        let id = group.id();
        match self.groups.all.put(group) {
            Ok(()) => self.group_changed(&id, None, false),
            Err(e) => tracing::warn!("there are too many groups: {e}"),
        }
    }

    /// Anybody can make a group in which someone has the ID of our contact. Only that person's devices can sign for being in this one.
    fn is_really(&self, state: &State, person: &AccountId) -> bool {
        let (Some(log), Some(member)) = (self.people.log(person), state.members.get(person)) else {
            return false;
        };
        let is_theirs = |card: &Card| {
            let device = log.state().by_transport(card.transport());
            device.is_some_and(|d| d.sign == *card.sign())
        };
        self.is_contact(person) && member.devices.values().any(is_theirs)
    }

    pub(super) fn tick_groups(&mut self) {
        self.tick_raising();
        let before = self.groups.closing.len();
        self.groups
            .closing
            .retain(|_, since| since.elapsed() < GOODBYE);
        self.dirty.network |= self.groups.closing.len() < before;
    }

    /// Those that we have left long ago, and what was kept about others
    pub(super) fn tidy_groups(&mut self) {
        let time = now();
        let old: Vec<GroupId> = self
            .kept
            .left
            .iter()
            .filter(|(_, l)| time.saturating_sub(**l) > LEFT)
            .map(|(g, _)| *g)
            .collect();
        for id in old {
            self.kept.left.remove(&id);
            self.drop_group(&id);
        }
        let there: BTreeSet<OpHash> = self
            .groups
            .decisions
            .values()
            .flatten()
            .map(|d| d.id)
            .collect();
        self.kept.decided.retain(|id, _| there.contains(id));
        if self.kept.child_names.len() >= MOST_KEPT {
            self.kept.child_names.clear();
        }
    }

    fn drop_group(&mut self, id: &GroupId) {
        self.groups.all.drop(id);
        self.groups.decisions.remove(id);
        self.groups.wanted.remove(id);
        self.dirty.groups.insert(*id);
        self.dirty.shown = true;
        self.dirty.network = true;
    }

    /// The log of our account has changed: perhaps it is another account, or a device is gone.
    pub(super) fn follow_groups(&mut self) {
        if self.groups.account != self.account() {
            if self.groups.account.is_some() {
                self.dirty
                    .groups
                    .extend(self.groups.all.iter().map(Group::id));
            }
            // Teams can manage a device before it has an account.
            let is_first = self.groups.account.is_none();
            let watched = self.groups.all.watched().filter(|_| is_first).cloned();
            let watched: Vec<Group> = watched.collect();
            self.groups = Work::new(self.account(), Vec::new());
            for group in watched {
                if let Err(e) = self.groups.all.watch(group) {
                    tracing::error!("a team that manages this device can't be kept: {e}");
                }
            }
            return;
        }
        let (Some(log), Some(account)) = (&self.log, self.account()) else {
            return;
        };
        let is_gone = |group: &Group| {
            let member = group.state().members.get(&account);
            member.is_some_and(|m| {
                m.devices
                    .keys()
                    .any(|d| !log.state().devices.contains_key(d))
            })
        };
        let old: Vec<(GroupId, State)> = self
            .groups
            .all
            .iter()
            .filter(|g| is_gone(g))
            .map(|g| (g.id(), g.state().clone()))
            .collect();
        for (id, before) in old {
            self.group_changed(&id, Some(&before), false);
        }
    }

    // -- Which of our devices a group knows ----------------------------------------------------------------------------------

    /// A family knows all of our devices. Each has to sign for itself, and another one adds it.
    fn offer_card(&mut self, id: &GroupId) {
        let is_family = self
            .groups
            .all
            .get(id)
            .is_some_and(|g| g.state().kind == Kind::Family);
        if is_family {
            self.give_card(id);
        }
    }

    /// Whether there was someone who can add this device
    fn give_card(&self, id: &GroupId) -> bool {
        let (Some(account), Some(group)) = (self.account(), self.groups.all.get(id)) else {
            return false;
        };
        let Some(member) = group.state().members.get(&account) else {
            return false;
        };
        if member.devices.contains_key(&self.me()) {
            return true;
        }
        let is_known = |key: &TransportId| {
            member
                .devices
                .values()
                .any(|c| !c.is_shared() && c.transport() == key)
        };
        let is_trusted = |key: &TransportId| {
            self.who_is(key)
                .is_some_and(|w| w.own && w.confirmed && !w.shared)
        };
        let Some(peer) = self
            .talking()
            .into_iter()
            .find(|p| is_known(p) && is_trusted(p))
        else {
            return false;
        };
        let card = Card::new(&self.keys, &account, id, self.is_shared()).to_bytes();
        self.say(&peer, &Say::Card { group: *id, card });
        true
    }

    /// Another one of our devices should be known to a group, too.
    pub(super) fn take_card(&mut self, who: &Who, id: &GroupId, card: &[u8]) {
        let (Ok(card), Some(log), Some(account)) =
            (Card::from_bytes(card), &self.log, self.account())
        else {
            return;
        };
        let device = log.state().devices.get(&who.device);
        let is_theirs = device.is_some_and(|d| {
            d.id == *card.device()
                && d.sign == *card.sign()
                && d.transport == *card.transport()
                && d.shared == card.is_shared()
        });
        let member = self
            .groups
            .all
            .get(id)
            .and_then(|g| g.state().members.get(&account));
        let Some(known) = member.map(|m| m.devices.len()).filter(|_| is_theirs) else {
            return;
        };
        if member.is_some_and(|m| m.devices.contains_key(card.device())) {
            return;
        }
        if let Some(wanted) = self.groups.wanted.get_mut(id) {
            wanted.remove(card.device());
        }
        let others = others(self.count_of_devices(), known + 1);
        if let Err(e) =
            self.change_group(id, |group, me| group.set_devices(me, &[card], &[], others))
        {
            tracing::warn!("a group can't get to know a device: {e}");
        }
    }

    pub(super) fn card_wanted(&self, id: &GroupId) {
        self.give_card(id);
    }

    fn want_cards(&self, peer: &TransportId) {
        let Some(who) = self.who_is(peer).filter(|w| w.own && w.confirmed) else {
            return;
        };
        for (group, _) in self
            .groups
            .wanted
            .iter()
            .filter(|(_, w)| w.contains(&who.device))
        {
            self.say(peer, &Say::WantCard { group: *group });
        }
    }

    /// `?group-devices`
    pub(super) fn set_group_devices(&mut self, props: &[Prop]) -> Answered {
        let id = self.group_id(props).ok_or("unknown")?;
        let own = self
            .log
            .as_ref()
            .map(|l| l.state().devices.keys().copied().collect::<BTreeSet<_>>());
        let own = own.unwrap_or_default();
        let chosen = get(props, "devices").unwrap_or_default().split_whitespace();
        let chosen = chosen.map(|d| {
            d.rsplit(':')
                .next()?
                .parse::<DeviceId>()
                .ok()
                .filter(|d| own.contains(d))
        });
        let chosen = chosen.collect::<Option<BTreeSet<_>>>().ok_or("unknown")?;
        let account = self.account().ok_or("not-ready")?;
        let state = self.groups.all.get(&id).ok_or("unknown")?.state();
        let member = state.members.get(&account).ok_or("unknown")?;
        // Without any, nobody could sign for us in it, not even to leave it.
        if chosen.is_empty() || state.kind == Kind::Family {
            return Err("wrong");
        }
        let known: BTreeSet<DeviceId> = member.devices.keys().copied().collect();
        let me = self.me();
        if !known.contains(&me) {
            // Only one that the group knows can change that, and all others already can be asked there.
            let is_only_this = chosen.contains(&me)
                && known.iter().all(|d| chosen.contains(d))
                && chosen.len() == known.len() + 1;
            return match is_only_this {
                true if self.give_card(&id) => DONE,
                true => Err("offline"),
                false => Err("not-ready"),
            };
        }
        let gone: Vec<DeviceId> = known.difference(&chosen).copied().collect();
        // Those that stay have to be there already, or nobody would be left.
        if gone.len() == known.len() {
            return Err("offline");
        }
        let wanted: BTreeSet<DeviceId> = chosen.difference(&known).copied().collect();
        self.groups.wanted.insert(id, wanted);
        if !gone.is_empty() {
            let others = others(self.count_of_devices(), known.len() - gone.len());
            self.change_group(&id, |group, me| group.set_devices(me, &[], &gone, others))?;
        }
        for peer in self.talking() {
            self.want_cards(&peer);
        }
        DONE
    }

    // -- Where others are ------------------------------------------------------------------------------------------------------

    /// Members may never have met. Whoever knows both says where the others are. That is only a hint, as each still has to show who it is.
    fn pass_on_places(&self, peer: &TransportId) {
        let Some(who) = self.who_is(peer) else {
            return;
        };
        if who.own && !who.confirmed {
            return;
        }
        let both = self
            .own_groups()
            .filter(|g| who.own || g.state().members.contains_key(&who.person));
        let cards = both
            .flat_map(|g| g.state().members.values())
            .flat_map(|m| m.devices.values());
        let keys: BTreeSet<&TransportId> =
            cards.map(Card::transport).filter(|k| *k != peer).collect();
        let places: BTreeMap<TransportId, Found> = keys
            .into_iter()
            .filter_map(|k| Some((*k, self.kept.places.get(k)?.clone())))
            .collect();
        if !places.is_empty() {
            self.say(peer, &Say::Places(places));
        }
    }

    pub(super) fn take_places(&mut self, who: &Who, places: BTreeMap<TransportId, Found>) {
        let both = self
            .own_groups()
            .filter(|g| who.own || g.state().members.contains_key(&who.person));
        let cards = both
            .flat_map(|g| g.state().members.values())
            .flat_map(|m| m.devices.values());
        let known: BTreeSet<TransportId> = cards.map(|c| *c.transport()).collect();
        let own = self.keys.transport.id();
        for (key, new) in places {
            if !known.contains(&key) || key == own || self.lines.contains_key(&key) {
                continue;
            }
            let new = new.checked();
            let found = self.kept.places.entry(key).or_default();
            let before = found.clone();
            found.relay = found.relay.take().or(new.relay);
            found.server = found.server.take().or(new.server);
            let more: Vec<_> = new
                .addresses
                .into_iter()
                .filter(|a| !found.addresses.contains(a))
                .collect();
            found.addresses.extend(more);
            found.addresses.truncate(MOST_ADDRESSES);
            if *found != before {
                self.dirty.kept = true;
                self.dirty.network = true;
            }
        }
    }

    // -- Requests ---------------------------------------------------------------------------------------------------------------

    pub(super) fn group_id(&self, props: &[Prop]) -> Option<GroupId> {
        let id = get(props, "group")?.rsplit(':').next()?.parse().ok()?;
        self.groups.all.get(&id).map(Group::id)
    }

    fn own_shown(&self) -> String {
        self.log
            .as_ref()
            .map(|l| l.state().name.clone())
            .unwrap_or_default()
    }

    /// `None` if it isn't about a shared group
    pub(super) fn group_request(&mut self, kind: &str, props: &[Prop]) -> Option<Answered> {
        Some(match kind {
            "create-group" => self.create_group(props),
            "invite-member" => self.invite_member(props),
            "join-group" => self.join_group(props),
            "refuse-role" => self.refuse_role(props),
            "leave-group" => self.leave_group(props),
            "role" => self.set_role(props),
            "remove-member" => self.remove_member(props),
            "open-group" => self.open_group(props),
            "group-devices" => self.set_group_devices(props),
            "answer-child" => self.answer_child(props),
            "limit" => self.set_limit(props),
            _ => return None,
        })
    }

    /// Whether someone has to type the password of this computer first
    pub(super) fn is_strong_for_group(&self, kind: &str, props: &[Prop]) -> bool {
        match kind {
            "role" | "remove-member" | "limit" => true,
            "invite-member" => matches!(get(props, "role"), Some("organizer" | "administrator")),
            "join-group" => self.asked_role(props) == Some(Role::Child),
            _ => false,
        }
    }

    pub(super) fn asked_role(&self, props: &[Prop]) -> Option<Role> {
        let (id, account) = (self.group_id(props)?, self.account()?);
        Some(
            self.groups
                .all
                .get(&id)?
                .state()
                .invited
                .get(&account)?
                .role,
        )
    }

    /// Title, text and button of the question for the password
    pub(super) fn about_group(
        &self,
        kind: &str,
        props: &[Prop],
    ) -> Option<(String, &'static str, &'static str)> {
        if kind == "limit" {
            let child = self.name_of_person(&self.child(props)?)?;
            return Some((
                tr!("Change the limits for “{child}”?", child),
                tr!("They apply in all families in which you’re both."),
                tr!("Change"),
            ));
        }
        let id = self.group_id(props)?;
        let group = &self.groups.all.get(&id)?.state().name;
        if kind == "join-group" {
            return Some((
                tr!("Join “{group}” as a child?", group),
                tr!(
                    "Adults in it then decide whom you can connect with, and which groups you can join or leave. They can also help you get back in to your account."
                ),
                // Translators: The button to become a member of a group
                tr!("Join"),
            ));
        }
        let person = self.name_of_person(&self.person(props)?)?;
        if kind == "remove-member" {
            return Some((
                tr!("Remove “{person}” from “{group}”?", person, group),
                tr!("They lose what the group can use on the devices of its members."),
                tr!("Remove"),
            ));
        }
        let (title, text) = match get(props, "role").and_then(Role::parse)? {
            Role::Organizer => (
                tr!("Make “{person}” an organizer in “{group}”?", person, group),
                tr!("Organizers can invite and remove everyone, and change their roles."),
            ),
            Role::Administrator => (
                tr!(
                    "Make “{person}” an administrator in “{group}”?",
                    person,
                    group
                ),
                tr!("Administrators can get access to manage the devices of members who allow it."),
            ),
            Role::Adult => (
                tr!("Make “{person}” an adult in “{group}”?", person, group),
                tr!("Adults decide what children can do."),
            ),
            Role::Child => (
                tr!("Make “{person}” a child in “{group}”?", person, group),
                tr!(
                    "Adults decide whom children can connect with. They have to agree to it first."
                ),
            ),
            Role::Member => (
                tr!("Make “{person}” a member in “{group}”?", person, group),
                tr!("They can’t change the group."),
            ),
        };
        Some((title, text, tr!("Continue")))
    }

    fn create_group(&mut self, props: &[Prop]) -> Answered {
        let kind = get(props, "kind")
            .and_then(Kind::parse)
            .filter(|k| *k != Kind::List)
            .ok_or("wrong")?;
        let name = plain_name(get(props, "name").unwrap_or_default());
        if name.is_empty() {
            return Err("name");
        }
        let account = self
            .account()
            .filter(|_| self.is_ready())
            .ok_or("not-ready")?;
        if self.is_shared() {
            return Err("denied");
        }
        let me = Me {
            keys: &self.keys,
            account,
        };
        let others = others(self.count_of_devices(), 1);
        let group = Group::create(me, kind, &name, &self.own_shown(), others, now())
            .map_err(|e| pair::word(&e))?;
        let id = group.id();
        // Adults can only be asked about groups that others have made, so a child needs to be allowed all of them.
        let managed = self
            .log
            .as_ref()
            .map(|l| l.state().managed.clone())
            .unwrap_or_default();
        if self
            .groups
            .all
            .need(&managed, Rule::Groups, &About::Group(id))
            != Need::Nothing
        {
            return Err("not-allowed");
        }
        self.groups.all.put(group).map_err(|e| pair::word(&e))?;
        self.group_changed(&id, None, true);
        Ok(vec![val("group", id.to_string())])
    }

    fn invite_member(&mut self, props: &[Prop]) -> Answered {
        let id = self.group_id(props).ok_or("unknown")?;
        let person = self.person(props).ok_or("unknown")?;
        let role = get(props, "role").and_then(Role::parse).ok_or("wrong")?;
        if !self.is_contact(&person) {
            return Err("unknown");
        }
        let log = self.people.log(&person).ok_or("unknown")?;
        let devices = invitable(log);
        let keys: Vec<TransportId> = log
            .state()
            .devices
            .values()
            .filter(|d| !d.shared)
            .map(|d| d.transport)
            .collect();
        let name = self.name_of_person(&person).unwrap_or_default();
        self.change_group(&id, |group, me| {
            group.invite(me, &person, role, &name, &devices)
        })?;
        let parts = self
            .groups
            .all
            .get(&id)
            .map(|g| Sync::answers_own(g, &[]))
            .unwrap_or_default();
        // Those that are connected have heard of it.
        for key in keys {
            if self.lines.get(&key).is_some_and(|l| l.talk.is_some()) {
                continue;
            }
            for part in &parts {
                self.post(&key, &Letter::Group(part.clone()));
            }
        }
        DONE
    }

    fn join_group(&mut self, props: &[Prop]) -> Answered {
        let id = self.group_id(props).ok_or("unknown")?;
        let account = self.account().ok_or("not-ready")?;
        let state = self.groups.all.get(&id).ok_or("unknown")?.state();
        let invited = state.invited.get(&account).ok_or("unknown")?;
        let (invite, role, name) = (invited.invite, invited.role, state.name.clone());
        if !self.is_in(state) {
            self.permitted(Rule::Groups, About::Group(id), &name)?;
        }
        let shown = self.own_shown();
        let known = self
            .groups
            .all
            .get(&id)
            .and_then(|g| g.state().members.get(&account))
            .map_or(1, |m| m.devices.len());
        let others = others(self.count_of_devices(), known);
        self.change_group(&id, |group, me| {
            group.accept(me, &invite, role, &shown, &[], others)
        })?;
        DONE
    }

    /// Stay what one is.
    fn refuse_role(&mut self, props: &[Prop]) -> Answered {
        let id = self.group_id(props).ok_or("unknown")?;
        let account = self.account().ok_or("not-ready")?;
        let state = self.groups.all.get(&id).ok_or("unknown")?.state();
        let invite = state
            .invited
            .get(&account)
            .map(|i| i.invite)
            .ok_or("unknown")?;
        self.say_to_full(&Say::Declined { invite });
        self.declined(invite);
        DONE
    }

    /// Someone has said no here or on another one of our devices.
    pub(super) fn declined(&mut self, invite: OpHash) {
        let Some(account) = self.account() else {
            return;
        };
        if self.kept.declined.len() >= MOST_KEPT {
            self.kept.declined.clear();
        }
        self.kept.declined.insert(invite);
        self.dirty.kept = true;
        self.dirty.shown = true;
        let is_it = |g: &&Group| {
            g.state()
                .invited
                .get(&account)
                .is_some_and(|i| i.invite == invite)
        };
        let group = self.groups.all.iter().find(is_it);
        if let Some(id) = group.filter(|g| !self.is_in(g.state())).map(Group::id) {
            self.drop_group(&id);
        }
    }

    fn leave_group(&mut self, props: &[Prop]) -> Answered {
        let id = self.group_id(props).ok_or("unknown")?;
        let account = self.account().ok_or("not-ready")?;
        let state = self.groups.all.get(&id).ok_or("unknown")?.state();
        if !self.is_in(state) {
            return self.refuse_role(props);
        }
        if is_last(state, &account) {
            return Err("last-organizer");
        }
        let name = state.name.clone();
        self.permitted(Rule::Leave, About::Group(id), &name)?;
        self.change_group(&id, |group, me| group.leave(me))?;
        DONE
    }

    fn set_role(&mut self, props: &[Prop]) -> Answered {
        let id = self.group_id(props).ok_or("unknown")?;
        let person = self.person(props).ok_or("unknown")?;
        let role = get(props, "role").and_then(Role::parse).ok_or("wrong")?;
        // That needs a yes from who should become one.
        if role == Role::Child {
            return self.invite_member(props);
        }
        let state = self.groups.all.get(&id).ok_or("unknown")?.state();
        if role != Role::Organizer && is_last(state, &person) {
            return Err("last-organizer");
        }
        self.change_group(&id, |group, me| group.set_role(me, &person, role))?;
        DONE
    }

    fn remove_member(&mut self, props: &[Prop]) -> Answered {
        let id = self.group_id(props).ok_or("unknown")?;
        let person = self.person(props).ok_or("unknown")?;
        self.change_group(&id, |group, me| group.remove(me, &person))?;
        DONE
    }

    /// Whether adults may invite other adults
    fn open_group(&mut self, props: &[Prop]) -> Answered {
        let id = self.group_id(props).ok_or("unknown")?;
        let is_open = get(props, "on") != Some("false");
        self.change_group(&id, |group, me| group.set_open(me, is_open))?;
        DONE
    }

    pub(super) fn rename_group(&mut self, id: &GroupId, name: &str) -> Answered {
        self.change_group(id, |group, me| group.rename(me, name))?;
        DONE
    }

    fn answer_child(&mut self, props: &[Prop]) -> Answered {
        let id = get(props, "question")
            .and_then(|q| q.rsplit(':').next()?.parse::<OpHash>().ok())
            .ok_or("unknown")?;
        let is_allowed = match get(props, "allow") {
            Some("true") => true,
            Some("false") => false,
            _ => return Err("wrong"),
        };
        let group = self
            .groups
            .all
            .iter()
            .find(|g| g.state().questions.iter().any(|q| q.id == id));
        let group = group.map(Group::id).ok_or("unknown")?;
        self.change_group(&group, |group, me| group.answer(me, &id, is_allowed))?;
        DONE
    }

    /// The child that a request is about, if we are one of the adults
    pub(super) fn child(&self, props: &[Prop]) -> Option<AccountId> {
        let child = get(props, "child")?.rsplit(':').next()?.parse().ok()?;
        let own = self.account()?;
        let is_ours = |s: &State| s.is_adult(&own) && s.role(&child) == Some(Role::Child);
        self.groups
            .all
            .iter()
            .any(|g| is_ours(g.state()))
            .then_some(child)
    }

    fn set_limit(&mut self, props: &[Prop]) -> Answered {
        let child = self.child(props).ok_or("unknown")?;
        let rule = get(props, "what").and_then(rule_of).ok_or("wrong")?;
        let answer = get(props, "answer")
            .and_then(Answer::parse)
            .filter(|a| *a != Answer::Once)
            .ok_or("wrong")?;
        let own = self.account().ok_or("not-ready")?;
        let is_it = |s: &State| s.is_adult(&own) && s.role(&child) == Some(Role::Child);
        let families: Vec<GroupId> = self
            .groups
            .all
            .iter()
            .filter(|g| is_it(g.state()))
            .map(Group::id)
            .collect();
        for id in families {
            self.change_group(&id, |group, me| group.set_limit(me, &child, rule, answer))?;
        }
        DONE
    }

    /// Someone that we only know from a group can be blocked, too, which needs an entry of our own for them.
    pub(super) fn note_member(&mut self, person: &AccountId) {
        if self.people.notes.person(person).is_some() {
            return;
        }
        let Some(name) = self.name_of_person(person) else {
            return;
        };
        let person = Person {
            account: *person,
            name,
            groups: Vec::new(),
            contact: None,
            verified: false,
            state: PersonState::Accepted,
            address: None,
        };
        if let Err(e) = self.people.notes.put_person(&person, clock::wall()) {
            tracing::warn!("a member can't be noted: {e}");
        }
    }

    // -- Objects -----------------------------------------------------------------------------------------------------------------

    pub(super) fn group_objects(&self, all: &mut All) {
        let Some(account) = self.account() else {
            return;
        };
        for group in self.groups.all.iter() {
            self.show_group(group, &account, all);
        }
        self.show_limits(&account, all);
        for person in self.cards().map(|(p, _)| *p).collect::<BTreeSet<_>>() {
            if self.people.notes.person(&person).is_none() {
                let name = self.name_of_person(&person).unwrap_or_default();
                let props = vec![
                    val("name", name),
                    val("groups", ""),
                    val("state", "accepted"),
                    flag("member"),
                ];
                all.insert(person.to_string(), ("linked-person", props));
            }
        }
        for (person, card) in self.cards() {
            // Those of contacts are there already, with more about them.
            if self.device(card.transport()).is_none() && self.who_is(card.transport()).is_some() {
                all.insert(
                    card.proven().to_string(),
                    ("linked-device", self.member_device(person, card)),
                );
            }
        }
    }

    fn member_device(&self, person: &AccountId, card: &Card) -> Vec<Prop> {
        let about = self.kept.abouts.get(card.transport());
        let name = about.map(|a| a.name.clone()).filter(|n| !n.is_empty());
        let device = Device {
            name: name.unwrap_or_else(|| tr!("Unnamed Device").into()),
            kind: about.map(|a| a.kind.clone()).unwrap_or_default(),
            system: about.map(|a| a.system.clone()).unwrap_or_default(),
            id: card.proven(),
            sign: card.sign().clone(),
            transport: *card.transport(),
            box_key: card.box_key().clone(),
            shared: card.is_shared(),
            added: byo_link::account::Added::First,
        };
        self.device_props(&device, person, false)
    }

    fn show_group(&self, group: &Group, account: &AccountId, all: &mut All) {
        let (id, state) = (group.id(), group.state());
        let own = state.members.get(account);
        let asked = state
            .invited
            .get(account)
            .filter(|i| !self.kept.declined.contains(&i.invite));
        let (role, word) = match (own, asked) {
            (Some(member), _) => (member.role, "member"),
            (None, Some(asked)) => (asked.role, "invited"),
            // We have left it.
            (None, None) => return,
        };
        let mut props = vec![
            val("name", state.name.clone()),
            val("kind", state.kind.name()),
            flag("shared"),
            val("role", role.name()),
            val("state", word),
        ];
        if let Some(asked) = asked {
            props.push(val("by", asked.by.to_string()));
            if own.is_some() {
                props.push(val("asked-role", asked.role.name()));
            }
        }
        flag_if(&mut props, "adults-invite", state.open);
        if let Some(own) = own {
            let known: Vec<String> = own.devices.keys().map(ToString::to_string).collect();
            props.push(val("devices", known.join(" ")));
        }
        all.insert(id.to_string(), ("linked-group", props));

        let mut show =
            |person: &AccountId, name: &str, role: Role, word: &str, by: Option<&AccountId>| {
                let name = match person == account {
                    true => name.to_owned(),
                    false => self
                        .people
                        .notes
                        .person(person)
                        .map_or_else(|| name.to_owned(), |p| p.name),
                };
                let mut props = vec![
                    val("group", id.to_string()),
                    val("person", person.to_string()),
                    val("name", name),
                    val("role", role.name()),
                    val("state", word),
                ];
                props.extend(by.map(|b| val("by", b.to_string())));
                flag_if(&mut props, "own", person == account);
                all.insert(format!("member-{id}-{person}"), ("group-member", props));
            };
        for (person, member) in &state.members {
            show(
                person,
                &member.name,
                member.role,
                "member",
                member.by.as_ref(),
            );
        }
        for (person, invited) in state
            .invited
            .iter()
            .filter(|(p, _)| !state.members.contains_key(*p))
        {
            show(
                person,
                &invited.name,
                invited.role,
                "invited",
                Some(&invited.by),
            );
        }
        for question in state.questions.iter().filter(|_| state.is_adult(account)) {
            let about = match question.rule {
                Rule::Leave => state.name.clone(),
                _ => plain_name(&question.name),
            };
            let props = vec![
                val("group", id.to_string()),
                val("child", question.child.to_string()),
                val("what", rule_word(question.rule)),
                val("about", about),
            ];
            all.insert(question.id.to_string(), ("group-question", props));
        }
    }

    /// What was decided for children, for the adults and for the child itself, who has no name in it
    fn show_limits(&self, account: &AccountId, all: &mut All) {
        let shown = |state: &State, child: &AccountId| match child == account {
            true => Some(String::new()),
            false => state.is_adult(account).then(|| child.to_string()),
        };
        let mut limits: BTreeMap<(String, Rule), Answer> = BTreeMap::new();
        for group in self.groups.all.iter() {
            let state = group.state();
            for ((child, rule), answer) in &state.limits {
                let Some(child) = shown(state, child) else {
                    continue;
                };
                // Of two families, the stricter one counts.
                let limit = limits.entry((child, *rule)).or_insert(*answer);
                *limit = (*limit).max(*answer);
            }
            for decision in self.groups.decisions.get(&group.id()).into_iter().flatten() {
                let Some(child) = shown(state, &decision.child) else {
                    continue;
                };
                let about = about_id(&decision.about);
                let name = about.and_then(|a| {
                    let known = person_in(&decision.about).and_then(|p| self.name_of_person(&p));
                    known.or_else(|| self.kept.child_names.get(&a).cloned())
                });
                let mut props = vec![
                    val("child", child),
                    val("what", rule_word(decision.rule)),
                    val("about", name.unwrap_or_else(|| state.name.clone())),
                    val("by", decision.by.to_string()),
                    val(
                        "time",
                        self.kept
                            .decided
                            .get(&decision.id)
                            .copied()
                            .unwrap_or_default()
                            .to_string(),
                    ),
                ];
                flag_if(&mut props, "allow", decision.is_allowed);
                all.insert(
                    format!("decided-{}", decision.id),
                    ("child-decision", props),
                );
            }
        }
        for ((child, rule), answer) in limits {
            let id = format!("limit-{}-{child}", rule.name());
            let props = vec![
                val("child", child),
                val("what", rule_word(rule)),
                val("answer", answer.name()),
            ];
            all.insert(id.trim_end_matches('-').to_owned(), ("child-limit", props));
        }
    }
}

fn person_in(about: &About) -> Option<AccountId> {
    match about {
        About::Person(person) => Some(*person),
        _ => None,
    }
}

/// How many devices a group doesn't know, which is all that it hears of them
fn others(all: usize, known: usize) -> u16 {
    u16::try_from(all.saturating_sub(known)).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_for_programs() {
        for rule in Rule::ALL {
            assert_eq!(rule_of(rule_word(rule)), Some(rule));
        }
        assert_eq!(rule_word(Rule::Contacts), "people");
        assert_eq!(rule_of("fly"), None);
    }

    #[test]
    fn how_many_others() {
        assert_eq!(
            (others(3, 1), others(1, 2), others(100_000, 0)),
            (2, 0, u16::MAX)
        );
    }
}

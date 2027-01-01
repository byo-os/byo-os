//! What two devices tell each other by themselves, in one stream for as long as they are connected.

use std::collections::BTreeMap;

use byo_link::account::{Device, KINDS, Log, Sync};
use byo_link::grants::{Answer, Feature, Who};
use byo_link::group;
use byo_link::{AccountId, DeviceId, GroupId, OpHash, TransportId, plain_name};
use serde::{Deserialize, Serialize};

use super::manage::Manageable;
use super::questions::About;
use super::streams::is_service;
use super::{Service, backups};
use crate::clock;
use crate::net::api::text;
use crate::store::{self, Elsewhere, Lost, Remote, Ways};
use crate::wake;
use byo_kit::tr;

/// What a device can have, and how many addresses
const MOST_SERVICES: usize = 60;
const MOST_ADDRESSES: usize = 16;
const MOST_CARDS: usize = 8;
/// This one is ours.
const RING: &str = "ring";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Say {
    Hello(Hello),
    /// The log of the account of one of both
    Sync(Sync),
    /// The log of a group that both are in, or that one is invited to
    Group(group::Sync),
    /// Where other members of our groups are
    Places(BTreeMap<TransportId, store::Found>),
    /// Whether the other one has the same notes
    Digest([u8; 32]),
    Notes(#[serde(with = "text")] Vec<u8>),
    /// How to get back in. Only between our own devices that have confirmed each other, as is everything until `Tried`.
    Ways {
        ways: Ways,
        /// The recovery key, sealed for the other one
        #[serde(default, with = "text")]
        key: Vec<u8>,
    },
    Remote(Box<Remote>),
    Tried {
        device: String,
        there: String,
    },
    /// Before a stream of something strong
    Access {
        feature: Feature,
    },
    May {
        feature: Feature,
        answer: String,
    },
    /// The passphrase was typed. What follows is that of `byo_link::passphrase`.
    Begin {
        feature: Feature,
    },
    Check {
        feature: Feature,
        #[serde(with = "text")]
        data: Vec<u8>,
    },
    Prove {
        #[serde(with = "text")]
        data: Vec<u8>,
    },
    Proven {
        feature: Feature,
        #[serde(with = "text")]
        data: Vec<u8>,
    },
    Wrong {
        feature: Feature,
    },
    Ring,
    /// This is what the device at the other end should do as it is lost, or was found: sealed for it by one of us
    Lost(#[serde(with = "text")] Vec<u8>),
    /// It has.
    LostHeard {
        time: u64,
    },
    /// Which ones are lost
    AllLost(BTreeMap<DeviceId, Lost>),
    /// Wake this one, if it is in your network.
    Wake {
        device: DeviceId,
    },
    Woken {
        device: DeviceId,
    },
    /// A piece of the recovery key of a person, for one of those that they trust
    Piece(#[serde(with = "text")] Vec<u8>),
    /// Someone in front of that device has agreed to join us again: a certificate, sealed
    Rejoin(#[serde(with = "text")] Vec<u8>),
    /// The new device of a recovered account wants to read the backups there, and what comes of it
    WantBackups,
    Backups(backups::Status),
    /// It wants to read those at the device that says this: sealed for the other one
    Reading(#[serde(with = "text")] Vec<u8>),
    /// It doesn't any more, or can't.
    ReadingOver,
    /// One of us doesn't want that: sealed as well
    NoReading(#[serde(with = "text")] Vec<u8>),
    /// Someone has chosen on another device after how many days that would be possible.
    BackupRecovery {
        days: Option<u8>,
    },
    /// Add this device of ours to a group, or give us your card for that.
    Card {
        group: GroupId,
        #[serde(with = "text")]
        card: Vec<u8>,
    },
    WantCard {
        group: GroupId,
    },
    /// Someone doesn't want to join.
    Declined {
        invite: OpHash,
    },
    /// For a program there
    Post {
        service: String,
        #[serde(with = "text")]
        data: Vec<u8>,
    },
    /// What the other one may do here to manage this device. Nothing if it may not.
    Manageable(Manageable),
    /// Someone has entered the passphrase there, which it has checked by itself, and wants to manage this device.
    Manage,
    Managing {
        error: Option<String>,
    },
    Task {
        number: u64,
        task: String,
        #[serde(default)]
        app: String,
        /// How far the log here went when that one last heard of it
        #[serde(default)]
        end: Option<(u64, OpHash)>,
    },
    Began {
        number: u64,
        /// The log isn't what it was.
        #[serde(default)]
        is_changed: bool,
    },
    Done {
        number: u64,
        text: String,
        error: Option<String>,
        end: Option<(u64, OpHash)>,
    },
    /// Whoever sets up this device for a child wants to manage it.
    WantManage,
    /// Someone asks for help, and gets an answer.
    WantHelp {
        number: u64,
    },
    GiveHelp {
        number: u64,
    },
    NoHelp {
        number: u64,
    },
    /// Whoever helps can begin.
    HelpReady,
    HelpOver,
    /// Whoever helps needs administrator access, and gets an answer.
    WantAccess,
    AccessGiven {
        error: Option<String>,
    },
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Hello {
    about: store::About,
    relay: Option<String>,
    addresses: Vec<std::net::SocketAddr>,
    server: Option<store::Place>,
    /// It doesn't have the recovery key.
    needs_key: bool,
}

impl Service {
    pub(super) fn say(&self, peer: &TransportId, what: &Say) {
        let stream = self.lines.get(peer).and_then(|l| l.talk);
        let Some(stream) = stream else {
            return;
        };
        match serde_json::to_vec(what) {
            Ok(data) => self.send(stream, data),
            Err(e) => tracing::error!("a message can't be written: {e}"),
        }
    }

    pub(super) fn talking(&self) -> Vec<TransportId> {
        let all = self.lines.iter().filter(|(_, l)| l.talk.is_some());
        all.map(|(peer, _)| *peer).collect()
    }

    pub(super) fn say_to_full(&self, what: &Say) {
        for peer in self.talking() {
            if self.is_full(&peer) {
                self.say(&peer, what);
            }
        }
    }

    pub(super) fn own_name(&self) -> String {
        let log = self.log.as_ref();
        let device = log.and_then(|l| l.state().devices.get(&self.me()));
        device.map_or_else(|| self.outside.info.name.clone(), |d| d.name.clone())
    }

    // -- Beginning -----------------------------------------------------------------------------------------------

    pub(super) fn greet(&mut self, peer: &TransportId, stream: u64) {
        let Some(line) = self.lines.get_mut(peer) else {
            return;
        };
        line.talk = Some(stream);
        line.sent.clear();
        line.groups.clear();
        line.answered.clear();
        line.answered_groups.clear();
        if self.greet_former(peer) || self.greet_returning(peer) {
            return;
        }
        if self.who_is(peer).is_none() {
            return self.greet_team(peer);
        }
        self.hello(peer);
        self.send_heads_to(peer);
        if self.is_full(peer) {
            self.say(peer, &Say::Digest(self.people.notes.digest()));
            self.say_ways(peer, false);
            self.say(peer, &Say::Remote(Box::new(self.kept.remote.clone())));
        }
        self.greet_groups(peer);
        self.greet_lost(peer);
        self.tell_about_reading(Some(peer));
        self.give_pieces(peer);
        self.greet_team(peer);
        self.greet_child(peer);
        self.greet_help(peer);
        self.dirty.shown = true;
    }

    fn hello(&self, peer: &TransportId) {
        let Some(who) = self.who_is(peer) else {
            return self.greet_team(peer);
        };
        let is_unconfirmed = who.own && !who.confirmed;
        let may = |f: &Feature| !is_unconfirmed && self.answer(&who, *f) != Answer::Never;
        let served = self
            .served
            .iter()
            .filter(|(name, features)| self.serving.contains(*name) && features.iter().any(&may));
        let mut services: Vec<String> = served.map(|(name, _)| name.clone()).collect();
        if who.own && who.confirmed {
            services.push(RING.into());
        }
        let features = Feature::ALL.iter().filter(|f| may(f));
        let is_granted =
            |f: &&Feature| may(f) && self.decision(&who, **f) == byo_link::grants::Decision::Allow;
        let granted = Feature::ALL.iter().filter(is_granted);
        let device = self
            .log
            .as_ref()
            .and_then(|l| l.state().devices.get(&self.me()));
        let server = self.own_server().map(|s| store::Place {
            key: s.key,
            relay: s.relay,
        });
        let hello = Hello {
            about: store::About {
                name: self.own_name(),
                kind: device.map(|d| d.kind.clone()).unwrap_or_default(),
                system: device.map(|d| d.system.clone()).unwrap_or_default(),
                services,
                may: features.map(|f| f.name().to_owned()).collect(),
                granted: granted.map(|f| f.name().to_owned()).collect(),
                is_unconfirmed,
                backup_recovery: if who.own && who.confirmed {
                    self.own_backup_recovery()
                } else {
                    String::new()
                },
                cards: if who.own && who.confirmed {
                    wake::cards().macs
                } else {
                    Vec::new()
                },
                address: match !who.own && self.is_helper(&who.person) {
                    true => self.own_address().unwrap_or_default(),
                    false => String::new(),
                },
            },
            relay: self.relay(),
            // Where someone is only matters to those who may know whether they are there.
            addresses: self
                .here
                .addresses
                .iter()
                .take(MOST_ADDRESSES)
                .copied()
                .collect(),
            server,
            needs_key: who.own && self.recovery.is_none(),
        };
        self.say(peer, &Say::Hello(hello));
        self.say_manageable(peer);
    }

    pub(super) fn greet_all(&self) {
        for peer in self.talking() {
            self.hello(&peer);
        }
    }

    pub(super) fn lost_talk(&mut self, peer: &TransportId) {
        self.lost_wanted(peer);
        self.lost_management(peer);
    }

    // -- What the others say ----------------------------------------------------------------------------------------

    pub(super) fn talked(&mut self, peer: &TransportId, data: &[u8]) {
        // Newer versions may say more.
        let Ok(what) = serde_json::from_slice::<Say>(data) else {
            return;
        };
        let Some(who) = self.who_is(peer) else {
            // Someone who isn't in a group with us any more is still here for a moment, and gets nothing.
            if self.is_former(peer) {
                return;
            }
            match self.returning().iter().any(|(key, _)| key == peer) {
                true => self.returning_said(peer, what),
                false => self.team_said(peer, what),
            }
            return;
        };
        let is_full = self.is_full(peer);
        match what {
            Say::Hello(hello) => self.take_hello(peer, hello, is_full),
            Say::Sync(sync) => self.synced(peer, &who, &sync),
            Say::Group(sync) => {
                if !self.team_synced(peer, &sync) {
                    self.group_synced(peer, &who, &sync);
                }
            }
            Say::Places(places) if !who.own || who.confirmed => self.take_places(&who, places),
            // From here on, only what our own devices say to each other, and only if we trust that one
            Say::Digest(digest) if is_full && digest != self.people.notes.digest() => {
                self.say(peer, &Say::Notes(self.people.notes.to_bytes()));
            }
            Say::Notes(data) if is_full => self.take_notes(&data),
            Say::Ways { ways, key } if is_full => self.take_ways(ways, key),
            Say::Remote(remote) if is_full && remote.time > self.kept.remote.time => {
                self.kept.remote = *remote;
                self.forget_allowed();
                self.dirty.kept = true;
                self.dirty.shown = true;
            }
            Say::Tried { device, there } if is_full => {
                let name = byo_link::plain_name;
                self.tried(&name(&device), &name(&there));
            }
            Say::Card { group, card } if who.own && who.confirmed => {
                self.take_card(&who, &group, &card)
            }
            Say::WantCard { group } if is_full => self.card_wanted(&group),
            Say::Declined { invite } if is_full => self.declined(invite),
            Say::Ring if who.own && who.confirmed => {
                let name = self.shown_peer(&who, None).name;
                self.ring_here(&name);
            }
            Say::Lost(sealed) if who.own => self.take_lost(&sealed),
            Say::Reading(sealed) if who.own => self.reading_begun(&sealed),
            Say::ReadingOver if who.own => self.reading_over(&who.device),
            Say::NoReading(sealed) if who.own => self.reading_refused(&sealed),
            Say::BackupRecovery { days } if who.own && who.confirmed => {
                self.backup_recovery_wanted(&who, days);
            }
            Say::LostHeard { time } if who.own => self.lost_heard(&who.device, time),
            Say::AllLost(all) if is_full => self.take_all_lost(peer, all),
            Say::Wake { device } if is_full => self.wake_for(peer, device),
            Say::Woken { device } if is_full => self.woken(&device),
            Say::Access { feature } if who.own => self.access_asked(peer, &who, feature),
            Say::Begin { feature } if who.own => self.begin_check(peer, &who, feature),
            Say::Prove { data } if who.own => self.check(peer, &who, &data),
            Say::May { feature, answer } if who.own => self.may(peer, feature, &answer),
            Say::Check { feature, data } if who.own => self.prove_it(peer, feature, &data),
            Say::Proven { feature, data } if who.own => self.proven(peer, feature, &data),
            Say::Wrong { feature } if who.own => self.wrong(peer, feature),
            Say::Piece(sealed) if !who.own && self.is_contact(&who.person) => {
                self.take_piece(&who.person, &sealed)
            }
            Say::Post { service, data } => drop(self.take_post(&who, &service, &data)),
            Say::WantManage if !who.own => self.adult_offers(&who),
            what @ (Say::WantHelp { .. }
            | Say::GiveHelp { .. }
            | Say::NoHelp { .. }
            | Say::HelpReady
            | Say::HelpOver
            | Say::WantAccess
            | Say::AccessGiven { .. })
                if !who.own =>
            {
                self.help_said(peer, &who, &what);
            }
            what @ (Say::Manageable(_)
            | Say::Manage
            | Say::Managing { .. }
            | Say::Task { .. }
            | Say::Began { .. }
            | Say::Done { .. })
                if !who.own || who.confirmed =>
            {
                self.management_said(peer, what);
            }
            _ => {}
        }
    }

    fn take_hello(&mut self, peer: &TransportId, hello: Hello, is_full: bool) {
        let mut about = hello.about;
        about.services.retain(|s| is_service(s));
        about.services.truncate(MOST_SERVICES);
        about.may.retain(|f| Feature::parse(f).is_some());
        about.may.truncate(Feature::ALL.len());
        about.granted.retain(|f| Feature::parse(f).is_some());
        about.granted.truncate(Feature::ALL.len());
        about.cards.truncate(MOST_CARDS);
        if !is_full || !backups::is_choice(&about.backup_recovery) {
            about.backup_recovery.clear();
        }
        if super::letters::split_address(&about.address).is_none() {
            about.address.clear();
        }
        about.name = plain_name(&about.name);
        about.system = plain_name(&about.system);
        if !KINDS.contains(&&*about.kind) {
            about.kind.clear();
        }
        // While someone hasn't confirmed us, or we are lost, they don't say it.
        if about.cards.is_empty()
            && let Some(before) = self.kept.abouts.get(peer)
        {
            about.cards.clone_from(&before.cards);
        }
        let is_new = self.kept.abouts.get(peer) != Some(&about);
        let was_unconfirmed = self.kept.abouts.get(peer).is_some_and(|a| a.is_unconfirmed);
        if was_unconfirmed && !about.is_unconfirmed {
            self.send_heads_to(peer);
            // What it got before that, it has ignored.
            if let Some(line) = self.lines.get_mut(peer) {
                line.groups.clear();
                line.answered_groups.clear();
            }
            self.greet_groups(peer);
        }
        self.kept.abouts.insert(*peer, about);
        let found = store::Found {
            relay: hello.relay,
            addresses: hello.addresses,
            server: hello.server,
        };
        let found = found.checked();
        if self.kept.places.get(peer) != Some(&found) {
            self.kept.places.insert(*peer, found);
            self.dirty.kept = true;
            self.dirty.network = true;
        }
        if hello.needs_key && is_full {
            self.say_ways(peer, true);
        }
        if is_new {
            self.dirty.kept = true;
            self.dirty.shown = true;
        }
    }

    // -- Logs --------------------------------------------------------------------------------------------------------

    fn log_of(&self, account: &AccountId) -> Option<&Log> {
        match self.is_own(account) {
            true => self.log.as_ref(),
            false => self.people.log(account),
        }
    }

    pub(super) fn send_heads(&mut self) {
        for peer in self.talking() {
            self.send_heads_to(&peer);
        }
    }

    /// What we have of our account and of theirs. Whoever has more sends it.
    fn send_heads_to(&mut self, peer: &TransportId) {
        let Some(who) = self.who_is(peer) else {
            return;
        };
        // Our devices are none of the business of those that are only in a group with us.
        if !who.own && !self.is_contact(&who.person) {
            return;
        }
        for account in self
            .account()
            .into_iter()
            .chain((!who.own).then_some(who.person))
        {
            self.send_heads_of(peer, &account);
        }
    }

    fn send_heads_of(&mut self, peer: &TransportId, account: &AccountId) {
        let Some(log) = self.log_of(account) else {
            return;
        };
        let (sync, heads) = (Sync::heads(log), log.heads());
        // Otherwise, two that can't agree would go on forever.
        let line = self.lines.get_mut(peer).filter(|l| l.talk.is_some());
        let is_new = line.is_some_and(|l| l.sent.insert(*account, heads.clone()) != Some(heads));
        if is_new {
            self.say(peer, &Say::Sync(sync));
        }
    }

    fn synced(&mut self, peer: &TransportId, who: &Who, sync: &Sync) {
        let account = match sync {
            Sync::Heads { account, .. } | Sync::Operations { account, .. } => *account,
        };
        if !who.own && !self.is_contact(&who.person) {
            return;
        }
        let is_theirs = account == who.person;
        if !is_theirs && !self.is_own(&account) {
            return;
        }
        match sync {
            Sync::Heads { heads, .. } => {
                let Some(log) = self.log_of(&account) else {
                    return;
                };
                if log.heads() == *heads {
                    return;
                }
                let both = (log.heads(), heads.clone());
                for answer in Sync::answers(log, heads) {
                    self.say(peer, &Say::Sync(answer));
                }
                // They only send what we don't have after they have heard what we do. Once for each state of both is enough.
                if let Some(line) = self.lines.get_mut(peer)
                    && line.answered.insert(account, both.clone()) != Some(both)
                {
                    line.sent.remove(&account);
                }
                self.send_heads_of(peer, &account);
            }
            Sync::Operations { .. } if self.is_own(&account) => {
                self.merge_own(|log| sync.take(log).is_ok_and(|r| r.new > 0));
            }
            Sync::Operations { .. } => {
                self.merge_person(&account, |log| sync.take(log).is_ok_and(|r| r.new > 0));
            }
        }
    }

    /// Something of our own account from another device or the server. `merge` says whether there was anything new.
    pub(super) fn merge_own(&mut self, merge: impl FnOnce(&mut Log) -> bool) {
        let Some(log) = &mut self.log else {
            return;
        };
        let was_in = log.is_member(&self.keys);
        let before = log.state().clone();
        if !merge(log) {
            return;
        }
        let is_in = log.is_member(&self.keys);
        if was_in && !is_in {
            return self.sign_out(true);
        }
        let state = log.state();
        let is_new = |d: &&Device| !before.devices.contains_key(&d.id) && d.id != self.keys.id();
        let new: Vec<(DeviceId, String)> = state
            .devices
            .values()
            .filter(is_new)
            .map(|d| (d.id, d.name.clone()))
            .collect();
        let refused = state
            .refused
            .iter()
            .filter(|(era, by)| before.refused.get(era).is_none_or(|b| b.len() < by.len()));
        let is_refused = refused.count() > 0;
        // Someone has got back in without this device.
        let known = self.kept.elsewhere.as_ref().map(|e| e.era);
        let last = log.eras().into_iter().max_by_key(|e| e.time);
        let last =
            last.filter(|e| known != Some(e.id) && !self.kept.looked_at.contains(&e.device.id));
        self.log_changed();
        // Everyone hears about new ones, so nobody can add one secretly.
        for (id, name) in new {
            let title = tr!("“{name}” was added to your account", name);
            let place = format!("byo-devices:{id}");
            self.notify_about(&place, &title, tr!("If that wasn’t you, remove it."));
        }
        if is_refused {
            let title = tr!("Someone says that they haven’t recovered your account");
            self.notify(title, tr!("Another one of your devices doesn’t want to rejoin. Look at your devices before you do."));
        }
        if let Some(era) = last {
            self.kept.looked_at.insert(era.device.id);
            self.kept.elsewhere = Some(Elsewhere {
                era: era.id,
                device: era.device.id,
                is_refused: !era.current,
                agreed: None,
                allows: Vec::new(),
            });
            self.dirty.kept = true;
            self.dirty.network = true;
            if era.current {
                self.ask(About::Rejoin);
            } else {
                let title = tr!(
                    "“{device}” has used an old recovery key",
                    device = &*era.device.name
                );
                self.notify(&title, tr!("That key was replaced, so someone else may have it. The device gets nothing from this one."));
            }
        }
        self.has_rejoined();
    }

    pub(super) fn merge_person(
        &mut self,
        account: &AccountId,
        merge: impl FnOnce(&mut Log) -> bool,
    ) {
        let Some(log) = self.people.log_mut(account) else {
            return;
        };
        if !merge(log) {
            return;
        }
        let new: Vec<DeviceId> = log.eras().into_iter().map(|e| e.device.id).collect();
        let is_known = |d: &DeviceId| self.kept.looked_at.contains(d);
        if !new.iter().all(is_known) {
            self.kept.looked_at.extend(new);
            self.kept.recovered.insert(*account);
            self.dirty.kept = true;
            if let Some(mut person) = self.people.notes.person(account) {
                person.verified = false;
                if let Err(e) = self.people.notes.put_person(&person, clock::wall()) {
                    tracing::warn!("a person can't be changed: {e}");
                }
                let name = &*person.name;
                let title = tr!("{name}’s account was recovered", name);
                let body = tr!(
                    "Check with {name} that it was them, and compare the numbers again.",
                    name
                );
                let place = super::questions::settings_of("person", account);
                self.notify_about(&place, &title, &body);
            }
        }
        self.dirty.people.insert(*account);
        self.people_changed();
        // Perhaps they have a new device that doesn't have its piece yet.
        for peer in self.talking() {
            self.give_pieces(&peer);
        }
    }

    // -- What our own devices share -------------------------------------------------------------------------------------

    pub(super) fn send_notes(&self) {
        self.say_to_full(&Say::Digest(self.people.notes.digest()));
    }

    fn take_notes(&mut self, data: &[u8]) {
        match self.people.notes.merge(data, clock::wall()) {
            Ok(merged) if merged.changed > 0 => {
                self.people.follow();
                if self.people.notes.give_grants(&mut self.grants) {
                    self.save_grants();
                }
                self.people_changed();
            }
            Ok(_) => {}
            Err(e) => tracing::warn!("the notes of another device can't be read: {e}"),
        }
    }

    fn say_ways(&self, peer: &TransportId, needs_key: bool) {
        let device = self.peer(peer).map(|p| p.device);
        let sealed = || {
            let (log, key) = (self.log.as_ref()?, self.recovery.as_ref()?);
            let all = log.share_recovery(&self.keys, key).ok()?;
            all.into_iter()
                .find(|(d, _)| Some(*d) == device)
                .map(|(_, sealed)| sealed)
        };
        let ways = self.kept.ways.clone();
        let key = needs_key.then(sealed).flatten().unwrap_or_default();
        self.say(peer, &Say::Ways { ways, key });
    }

    pub(super) fn send_ways(&self) {
        for peer in self.talking() {
            if self.is_full(&peer) {
                self.say_ways(&peer, true);
            }
        }
    }

    pub(super) fn send_remote(&self) {
        self.say_to_full(&Say::Remote(Box::new(self.kept.remote.clone())));
    }

    fn take_ways(&mut self, ways: Ways, key: Vec<u8>) {
        if ways.time > self.kept.ways.time {
            self.kept.ways = ways;
            self.dirty.kept = true;
            self.dirty.shown = true;
        }
        let Some(log) = self.log.clone().filter(|_| !key.is_empty()) else {
            return;
        };
        let keys = self.keys.clone();
        // Only the current one of the account is taken, and that takes a second to know.
        self.work(move || {
            let key = log.open_recovery(&keys, &key);
            move |service: &mut Self| match key {
                Ok(key) => service.keep_recovery(key),
                Err(e) => tracing::info!("another device has an old recovery key: {e}"),
            }
        });
    }

    // -- What programs send ------------------------------------------------------------------------------------------------

    /// Keep something for a program until it takes it.
    pub(super) fn take_post(&mut self, who: &Who, service: &str, data: &[u8]) -> bool {
        const LONGEST: usize = 1 << 20;
        const MOST: usize = 2000;
        let feature = Feature::Chat;
        let is_fine = is_service(service) && data.len() <= LONGEST && self.kept.mail.len() < MOST;
        let is_theirs = !(who.own && !who.confirmed) && self.answer(who, feature) != Answer::Never;
        if !is_fine || !is_theirs {
            return false;
        }
        self.kept.next_mail += 1;
        let number = self.kept.next_mail;
        if let Err(e) = self.store.put_mail(number, data) {
            tracing::error!("a message can't be kept: {e}");
            return false;
        }
        let mail = store::Mail {
            device: who.device,
            service: service.to_owned(),
        };
        self.kept.mail.insert(number, mail);
        self.dirty.kept = true;
        self.dirty.shown = true;
        true
    }
}

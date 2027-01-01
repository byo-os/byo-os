//! Accounts: making one, its server, and the ways to get back in to it when all devices are lost.
//!
//! The recovery key is split into pieces, any two of which are enough. The first one is for the server, the second one for the
//! password, and the others for people that someone trusts. See “Getting back in” in `CONNECTED.md`.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::props::get;
use byo_kit::tr;
use byo_link::account::{Certificate, Log, Sync};
use byo_link::channel::Peer;
use byo_link::grants::Feature;
use byo_link::keys::{self, BoxPublic, DeviceKeys, RecoveryKey};
use byo_link::password::{self, Stretched, Stretching};
use byo_link::pieces::{self, Piece};
use byo_link::recover::{Asking, Helping};
use byo_link::{AccountId, DeviceId, OpHash, TransportId, plain_name};
use zeroize::Zeroizing;

use super::letters::{Letter, address_of, ask_about, find_address, find_server, host, trouble};
use super::questions::{About, InPerson};
use super::talk::Say;
use super::{Service, now, pair};
use crate::clock;
use crate::net::Places;
use crate::net::api::{self, Reply, Request, Trouble};
use crate::store::{Asker, Back, HelpAsked, Holding, Kept, Place, Way, Ways};

/// The most that there can be
const PIECES: usize = 16;
const OF_SERVER: usize = 0;
const OF_PASSWORD: usize = 1;
/// How long the devices of someone can say no before we help a new one, in seconds
const REFUSE: u64 = 600;
/// How often to ask the server again whether its piece can be had
const AGAIN: Duration = Duration::from_secs(1800);
/// How long the password is known after it was used, so that nobody chooses the same as passphrase
const FORGET: Duration = Duration::from_secs(900);
/// How long to wait for those who are asked before a program hears that the digits come later
const DIGITS: Duration = Duration::from_secs(25);
/// How long an account that was made here is new
const NEW: Duration = Duration::from_secs(3600);
const FETCH: u32 = 60;
/// What it is sealed for when a device wants to be in an account again
const REJOIN: &str = "byo-rejoin";
const SEALED: usize = 64 << 10;

#[derive(Default)]
pub(super) struct Work {
    password: Option<(Zeroizing<String>, Instant)>,
    /// When the account was made on this device, if that was since the start
    made: Option<Instant>,
    /// Someone has signed in with the right password.
    signed_in: Option<SignedIn>,
    /// The relay of the server that is asked, while this device has none of its own
    asking: Option<(String, Instant)>,
    /// A program waits for the digits.
    waiting: Option<(u64, Instant)>,
    /// By the names of the devices that have them
    pub digits: Vec<(String, String)>,
    /// Those that ask for messages at the servers of others now
    fetching: BTreeSet<TransportId>,
    pause: Option<Instant>,
    asked: Option<Instant>,
    /// The key is being made or used.
    is_busy: bool,
    /// People that help a device in our name
    pub helped: BTreeSet<TransportId>,
    returning: BTreeMap<DeviceId, Certificate>,
    /// When we have asked last to join again
    rejoined: Option<Instant>,
}

struct SignedIn {
    address: String,
    name: String,
    account: AccountId,
    server: api::Address,
    stretched: Stretched,
}

impl Work {
    pub fn password(&self) -> Option<Zeroizing<String>> {
        self.password.as_ref().map(|(p, _)| p.clone())
    }

    /// Getting back in needs a server, whose relay nobody else has told us.
    pub fn relay(&self) -> Option<String> {
        let signed_in = self.signed_in.as_ref().and_then(|s| s.server.relay.clone());
        signed_in.or_else(|| self.asking.as_ref().map(|(relay, _)| relay.clone()))
    }

    /// Returns whether connections need it from now on. Other servers can be reached with any relay, so the first one stays.
    pub fn begin_asking(&mut self, server: &api::Address) -> bool {
        match (&mut self.asking, &server.relay) {
            (Some((_, since)), _) => *since = Instant::now(),
            (None, Some(relay)) => {
                self.asking = Some((relay.clone(), Instant::now()));
                return true;
            }
            (None, None) => {}
        }
        false
    }

    pub fn end_asking(&mut self) {
        self.asking = None;
    }
}

impl From<&Place> for api::Address {
    fn from(place: &Place) -> Self {
        Self {
            key: place.key,
            relay: place.relay.clone(),
            addresses: Vec::new(),
        }
    }
}

fn place(server: &api::Address) -> Place {
    Place {
        key: server.key,
        relay: server.relay.clone(),
    }
}

/// A name for an address, made of that of a person
fn suggested(name: &str) -> String {
    let plain = name.chars().filter_map(|c| match c {
        c if c.is_ascii_alphanumeric() => Some(c.to_ascii_lowercase()),
        ' ' | '-' | '.' => Some('.'),
        _ => None,
    });
    let name: String = plain.take(30).collect();
    match name.trim_matches('.') {
        "" => "user".into(),
        name => name.to_owned(),
    }
}

impl Service {
    // -- An account ------------------------------------------------------------------------------------------------------

    pub(super) fn create_account(&mut self, seq: u64, name: &str) {
        self.make_account(name, move |service, result| match result {
            Ok(()) => service.respond("create-account", seq, &[]),
            Err(why) => service.fail("create-account", seq, why),
        });
    }

    pub(super) fn make_account(
        &mut self,
        name: &str,
        then: impl FnOnce(&mut Self, Result<(), &'static str>) + Send + 'static,
    ) {
        let name = plain_name(name);
        if self.is_ready() || self.back.is_busy {
            return then(self, Err("both"));
        }
        if name.is_empty() {
            return then(self, Err("name"));
        }
        self.stop_joining();
        self.back.is_busy = true;
        let (keys, info) = (self.keys.clone(), self.outside.info.clone());
        let time = now();
        // Making the key takes a second or so.
        self.work(move || {
            let key = RecoveryKey::generate();
            let log = Log::create(&keys, &info, &key, &name, time);
            move |service: &mut Self| {
                service.back.is_busy = false;
                match log {
                    Ok(log) => {
                        service.keep_recovery(key);
                        service.kept.is_signed_out = false;
                        service.set_new_log(log);
                        service.back.made = Some(Instant::now());
                        then(service, Ok(()));
                    }
                    Err(e) => then(service, Err(pair::word(&e))),
                }
            }
        });
    }

    /// Whether someone is setting up an account right now that has nothing yet, and only this device. Then there is nothing that the
    /// password of this computer would protect, so nobody has to type it for the first way back in of each kind.
    pub(super) fn is_first_way(&self, kind: &str) -> bool {
        let is_new = self.back.made.is_some_and(|made| made.elapsed() < NEW);
        let is_alone = self
            .log
            .as_ref()
            .is_some_and(|log| log.state().devices.len() == 1)
            && self.people.notes.persons().is_empty();
        let ways = &self.kept.ways;
        let has_none = match kind {
            "set-password" => ways.email.is_empty(),
            "recovery-kit" => !ways.has_kit,
            _ => false,
        };
        is_new && is_alone && has_none
    }

    /// This device isn't in the account any more. What is about others is deleted, as someone else may have it now.
    pub(super) fn sign_out(&mut self, by_others: bool) {
        self.end_management();
        self.streams.clear();
        self.invites.clear();
        self.passes = super::passes::Work::default();
        self.guests = byo_link::visit::guest::Guests::default();
        let is_paused = self.kept.is_paused;
        let journal_before = self.kept.journal_before;
        if let Err(e) = self.store.clear() {
            tracing::error!("not everything of the account can be deleted: {e}");
        }
        match self.store.load() {
            Ok(new) => {
                self.keys = new.keys;
                self.people = new.people;
                self.prekeys = new.prekeys;
            }
            Err(e) => {
                tracing::error!("there are no new keys: {e}");
                self.keys = DeviceKeys::generate();
            }
        }
        self.log = None;
        self.back.made = None;
        self.groups = super::groups::Work::new(None, Vec::new());
        self.recovery = None;
        self.kept = Kept {
            is_paused,
            is_signed_out: by_others,
            journal_before,
            ..Kept::default()
        };
        self.back = Work::default();
        self.backups = super::backups::Work::default();
        self.lines.clear();
        self.recent.clear();
        self.uses.clear();
        self.end_questions(|_| true);
        self.server_changed();
        self.dirty.kept = true;
        if by_others {
            let text = tr!("Another one of your devices has done that. It can be added again.");
            let place = super::questions::settings("account");
            self.notify_about(&place, tr!("This device was signed out"), text);
        }
    }

    pub(super) fn keep_recovery(&mut self, key: RecoveryKey) {
        if let Err(e) = self.store.set_recovery(Some(&key)) {
            tracing::error!("the recovery key can't be saved: {e}");
        }
        self.recovery = Some(key);
        self.dirty.shown = true;
    }

    /// `?server-info`: whether there is one at an address, before anything is made for it.
    pub(super) fn server_info(&mut self, seq: u64, props: &[Prop]) {
        let Some(host) = get(props, "address").and_then(host) else {
            return self.fail("server-info", seq, "wrong");
        };
        let web = self.outside.web.clone();
        self.work(move || {
            let found = ask_about(&*web, &host);
            move |service: &mut Self| match found {
                Ok((server, is_invited)) => {
                    let mut answer = vec![val("host", server.host)];
                    answer.extend(is_invited.then(|| flag("invitation")));
                    service.respond("server-info", seq, &answer);
                }
                Err("unknown") => service.fail("server-info", seq, "no-server"),
                Err(why) => service.fail("server-info", seq, why),
            }
        });
    }

    /// `?server`: move the account to another one, or to none.
    pub(super) fn set_server(&mut self, seq: u64, props: &[Prop]) {
        if !self.is_ready() {
            return self.fail("server", seq, "not-ready");
        }
        let address = get(props, "address").unwrap_or_default().trim().to_owned();
        self.kept.ticket = get(props, "invitation")
            .unwrap_or_default()
            .chars()
            .take(200)
            .collect();
        let name = get(props, "name").map(str::to_ascii_lowercase);
        let has_invitation = get(props, "invitation").is_some();
        if address.is_empty() {
            let result = self
                .log
                .as_mut()
                .map(|log| log.set_servers(&self.keys, &[]));
            if let Some(Err(e)) = result {
                return self.fail("server", seq, pair::word(&e));
            }
            self.server_changed();
            self.log_changed();
            return self.respond("server", seq, &[]);
        }
        let Some(host) = host(&address) else {
            return self.fail("server", seq, "wrong");
        };
        let web = self.outside.web.clone();
        self.work(move || {
            let server = ask_about(&*web, &host);
            move |service: &mut Self| {
                let server = match server {
                    // Someone who has an account there already doesn't need one, and can say so with an empty one.
                    Ok((_, true)) if !has_invitation => {
                        return service.fail("server", seq, "invitation");
                    }
                    Ok((server, _)) => server,
                    Err("unknown") => return service.fail("server", seq, "no-server"),
                    Err(why) => return service.fail("server", seq, why),
                };
                let result = service
                    .log
                    .as_mut()
                    .map(|log| log.set_servers(&service.keys, &[server]));
                if let Some(Err(e)) = result {
                    return service.fail("server", seq, pair::word(&e));
                }
                if let Some(name) = name {
                    service.kept.ways.name = name;
                    service.kept.ways.time = clock::wall();
                }
                service.server_changed();
                service.log_changed();
                service.respond("server", seq, &[]);
            }
        });
    }

    /// Have the name for addresses, or a similar one.
    pub(super) fn claim_name(
        &mut self,
        then: impl FnOnce(&mut Service, Result<String, &'static str>) + Send + 'static,
        tries: u32,
    ) {
        let own = self
            .log
            .as_ref()
            .map(|l| l.state().name.clone())
            .unwrap_or_default();
        let base = match &*self.kept.ways.name {
            "" => suggested(&own),
            name => name.to_owned(),
        };
        let name = match tries {
            0 => base,
            _ => format!("{base}{}", now() % 10_000),
        };
        self.ask_own(
            Request::Name { name: name.clone() },
            move |service, answer| match answer {
                Ok(Reply::Done) => {
                    if service.kept.ways.name != name {
                        service.kept.ways.name.clone_from(&name);
                        service.ways_changed();
                    }
                    then(service, Ok(name));
                }
                Ok(Reply::Refused { why }) if why == api::refusals::TAKEN && tries < 3 => {
                    service.claim_name(then, tries + 1);
                }
                other => then(service, Err(trouble(&other))),
            },
        );
    }

    // -- Pieces ------------------------------------------------------------------------------------------------------------

    fn ways_changed(&mut self) {
        self.kept.ways.time = clock::wall();
        self.dirty.kept = true;
        self.dirty.shown = true;
        self.send_ways();
    }

    fn piece(&mut self, number: usize) -> Option<Piece> {
        if self.kept.ways.pieces.is_empty() {
            let (key, account) = (self.recovery.as_ref()?, self.account()?);
            let all = pieces::split(key, &account, PIECES).ok()?;
            self.kept.ways.pieces = all.iter().map(|p| p.to_bytes().to_vec()).collect();
            self.ways_changed();
        }
        Piece::from_bytes(self.kept.ways.pieces.get(number)?).ok()
    }

    /// A new recovery key, so that whoever had a part of the old one can't do anything with it.
    pub(super) fn renew_recovery(&mut self) {
        let Some(log) = self
            .log
            .clone()
            .filter(|_| self.is_ready() && !self.is_shared())
        else {
            return;
        };
        let keys = self.keys.clone();
        self.work(move || {
            let mut log = log;
            let key = RecoveryKey::generate();
            let result = log.set_recovery(&keys, &key).map(|()| log);
            move |service: &mut Self| match result {
                Ok(new) => {
                    if let Some(own) = &mut service.log {
                        super::letters::take_all(own, &new);
                    }
                    service.keep_recovery(key);
                    let had_password = !std::mem::take(&mut service.kept.ways.email).is_empty();
                    service.kept.ways.pieces.clear();
                    service.kept.ways.has_kit = false;
                    service.log_changed();
                    if had_password {
                        service.ask_own(Request::ForgetPassword, |_, _| {});
                        let text =
                            tr!("It belonged to the old recovery key. Choose a new password.");
                        let place = super::questions::settings("recovery");
                        let title = tr!("Recovery with a password is off");
                        service.notify_about(&place, title, text);
                    }
                    service.ways_changed();
                    service.give_all_pieces();
                }
                Err(e) => tracing::error!("there is no new recovery key: {e}"),
            }
        });
    }

    fn give_all_pieces(&mut self) {
        self.give_server_piece();
        let trusted: Vec<AccountId> = self.kept.ways.people.keys().copied().collect();
        for person in trusted {
            let Some(sealed) = self.sealed_pieces(&person) else {
                continue;
            };
            for (device, sealed) in sealed {
                self.post(&device, &Letter::Piece(sealed));
            }
        }
    }

    /// For each device of someone that we trust
    fn sealed_pieces(&mut self, person: &AccountId) -> Option<Vec<(TransportId, Vec<u8>)>> {
        let number = *self.kept.ways.people.get(person)?;
        let piece = self.piece(number)?;
        let devices = self.people.log(person)?.state().devices.values();
        let seal = |d: &byo_link::account::Device| {
            Some((d.transport, piece.seal(&self.keys, &d.box_key).ok()?))
        };
        Some(devices.filter(|d| !d.shared).filter_map(seal).collect())
    }

    /// They are connected, so they get it directly.
    pub(super) fn give_pieces(&mut self, peer: &TransportId) {
        let person = self.who_is(peer).filter(|w| !w.own).map(|w| w.person);
        let sealed = person
            .and_then(|p| self.sealed_pieces(&p))
            .unwrap_or_default();
        if let Some((_, sealed)) = sealed.into_iter().find(|(d, _)| d == peer) {
            self.say(peer, &Say::Piece(sealed));
        }
    }

    pub(super) fn give_server_piece(&mut self) {
        if self.recovery.is_none() || self.own_server().is_none() {
            return;
        }
        let is_needed = !self.kept.ways.people.is_empty() || !self.kept.ways.email.is_empty();
        if !is_needed {
            return self.ask_own(Request::Piece { sealed: Vec::new() }, |_, _| {});
        }
        self.ask_own(Request::Box, |service, answer| {
            let Ok(Reply::Box { key }) = answer else {
                return;
            };
            let sealed = service.piece(OF_SERVER).and_then(|piece| {
                let key = BoxPublic::from_bytes(&key).ok()?;
                piece.seal(&service.keys, &key).ok()
            });
            if let Some(sealed) = sealed {
                service.ask_own(Request::Piece { sealed }, |_, answer| {
                    if !matches!(answer, Ok(Reply::Done)) {
                        tracing::warn!("the server doesn't take its piece of the recovery key");
                    }
                });
            }
        });
    }

    /// Whether one of both could help the other one to get back in
    pub(super) fn is_helper(&self, person: &AccountId) -> bool {
        self.kept.holding.contains_key(person) || self.kept.ways.people.contains_key(person)
    }

    /// To get back in with a person, one says both addresses, so each of them needs one.
    pub(super) fn have_address(&mut self) {
        if self.kept.ways.name.is_empty() && self.own_server().is_some() {
            self.claim_name(|service, _| service.greet_all(), 0);
        }
    }

    /// Someone trusts us with a piece of theirs.
    pub(super) fn take_piece(&mut self, person: &AccountId, sealed: &[u8]) {
        let Some(log) = self.people.log(person) else {
            return;
        };
        match Piece::open(&self.keys.box_key, sealed, log) {
            Ok(piece) if piece.account() == person => {
                let piece = piece.to_bytes().to_vec();
                let old = self.kept.holding.get(person);
                if old.is_none_or(|h| h.piece != piece) {
                    self.kept
                        .holding
                        .insert(*person, Holding { piece, told: None });
                    self.dirty.kept = true;
                    self.dirty.shown = true;
                    self.have_address();
                    self.greet_all();
                }
            }
            Ok(_) => {}
            Err(e) => tracing::info!("a piece of a recovery key can't be opened: {e}"),
        }
    }

    pub(super) fn trust(&mut self, props: &[Prop]) -> Result<(), &'static str> {
        let person = self.person(props).ok_or("unknown")?;
        self.people.log(&person).ok_or("unknown")?;
        self.recovery.as_ref().ok_or("not-ready")?;
        if self.kept.ways.people.contains_key(&person) {
            return Ok(());
        }
        let used: BTreeSet<usize> = self.kept.ways.people.values().copied().collect();
        let number = (OF_PASSWORD + 1..PIECES)
            .find(|n| !used.contains(n))
            .ok_or("busy")?;
        self.kept.ways.people.insert(person, number);
        self.ways_changed();
        self.have_address();
        self.greet_all();
        self.give_all_pieces();
        let devices: Vec<TransportId> = self.lines.keys().copied().collect();
        for device in devices {
            self.give_pieces(&device);
        }
        Ok(())
    }

    pub(super) fn distrust(&mut self, props: &[Prop]) {
        let person = self.person(props);
        if person.is_some_and(|p| self.kept.ways.people.remove(&p).is_some()) {
            self.ways_changed();
            self.renew_recovery();
        }
    }

    /// The account that a request names with `person`
    pub(super) fn person(&self, props: &[Prop]) -> Option<AccountId> {
        get(props, "person")?.rsplit(':').next()?.parse().ok()
    }

    pub(super) fn give_kit(&mut self, seq: u64) {
        let Some(key) = &self.recovery else {
            return self.fail("recovery-kit", seq, "not-ready");
        };
        let server = self
            .log
            .as_ref()
            .and_then(|l| l.state().servers.first().map(|s| s.host.clone()));
        // The code on the page has all that one needs.
        let mut text = key.text();
        if let Some(server) = &server {
            text.push('/');
            text.push_str(&server.to_ascii_uppercase());
        }
        let props = [
            val("text", text.as_str()),
            val("words", key.words().as_str()),
            val("server", server.unwrap_or_default()),
        ];
        self.respond("recovery-kit", seq, &props);
        self.kept.ways.has_kit = true;
        self.ways_changed();
    }

    // -- A password ----------------------------------------------------------------------------------------------------------

    pub(super) fn set_password(&mut self, seq: u64, props: &[Prop]) {
        let fail = |service: &Self, why| service.fail("set-password", seq, why);
        let email = get(props, "email").unwrap_or_default().trim().to_owned();
        let typed = Zeroizing::new(get(props, "password").unwrap_or_default().to_owned());
        let Some(account) = self.account().filter(|_| self.is_ready()) else {
            return fail(self, "not-ready");
        };
        if self.own_server().is_none() || self.kept.is_paused {
            return fail(self, "no-server");
        }
        let name = self
            .log
            .as_ref()
            .map(|l| l.state().name.clone())
            .unwrap_or_default();
        if password::problem(&typed, &[&email, &name, &self.kept.ways.name]).is_some() {
            return fail(self, "weak");
        }
        let Some(piece) = self.piece(OF_PASSWORD) else {
            return fail(self, "not-ready");
        };
        self.back.password = Some((typed.clone(), Instant::now()));
        self.work(move || {
            let how = Stretching::new();
            let made = password::stretch(&typed, &account, &how).and_then(|s| {
                let sealed = s.seal(&piece)?;
                Ok((s.sign_in.to_vec(), sealed))
            });
            move |service: &mut Self| {
                let (Ok((sign_in, sealed)), Ok(how)) = (made, serde_json::to_value(&how)) else {
                    return service.fail("set-password", seq, "failed");
                };
                let request = Request::SetPassword {
                    email: email.clone(),
                    how,
                    sign_in,
                    sealed,
                };
                // The address is what someone signs in with, so there has to be one.
                let then = move |service: &mut Service, name: Result<String, &'static str>| {
                    if let Err(why) = name {
                        return service.fail("set-password", seq, why);
                    }
                    service.ask_own(request, move |service, answer| match answer {
                        Ok(Reply::Done) => {
                            service.kept.ways.email = email;
                            service.ways_changed();
                            service.give_server_piece();
                            let address = service.own_address().unwrap_or_default();
                            service.respond("set-password", seq, &[val("address", address)]);
                        }
                        other => service.fail("set-password", seq, trouble(&other)),
                    });
                };
                service.claim_name(then, 0);
            }
        });
    }

    pub(super) fn forget_password(&mut self) {
        self.kept.ways.email.clear();
        self.ways_changed();
        self.ask_own(Request::ForgetPassword, |_, _| {});
        self.give_server_piece();
    }

    /// Such as `ana@example.org`
    pub(super) fn own_address(&self) -> Option<String> {
        let server = self.log.as_ref()?.state().servers.first()?;
        let name = Some(&self.kept.ways.name).filter(|n| !n.is_empty())?;
        Some(format!("{name}@{}", server.host))
    }

    // -- On a new device ---------------------------------------------------------------------------------------------------------

    /// The right password leads to a question on the other devices.
    pub(super) fn sign_in(&mut self, seq: u64, props: &[Prop]) {
        let fail = |service: &Self, why| service.fail("sign-in", seq, why);
        if self.is_ready() || self.back.is_busy {
            return fail(self, "both");
        }
        let address = get(props, "address").unwrap_or_default().trim().to_owned();
        let typed = Zeroizing::new(get(props, "password").unwrap_or_default().to_owned());
        let Some((name, _)) = super::letters::split_address(&address) else {
            return fail(self, "wrong");
        };
        let web = self.outside.web.clone();
        self.back.is_busy = true;
        self.work(move || {
            let found = find_address(&*web, &address);
            move |service: &mut Self| {
                service.back.is_busy = false;
                let server = match found.as_ref().map(|f| address_of(&f.server)) {
                    Ok(Some(server)) => server,
                    // Whether there is such an account is nothing that anyone should learn here.
                    Err(&"unknown") => return service.fail("sign-in", seq, "wrong-password"),
                    Err(&why) => return service.fail("sign-in", seq, why),
                    Ok(None) => return service.fail("sign-in", seq, "no-server"),
                };
                let there = server.clone();
                service.ask_server(
                    server,
                    Request::How { name: name.clone() },
                    move |service, answer| {
                        let Ok(Reply::How { account, how }) = answer else {
                            return service.fail("sign-in", seq, trouble(&answer));
                        };
                        let Ok(how) = serde_json::from_value::<Stretching>(how) else {
                            return service.fail("sign-in", seq, "version");
                        };
                        service.work(move || {
                            let stretched = password::stretch(&typed, &account, &how);
                            move |service: &mut Self| match stretched {
                                Ok(stretched) => {
                                    service.back.password = Some((typed, Instant::now()));
                                    let sign_in = Zeroizing::new(stretched.sign_in.to_vec());
                                    service.back.signed_in = Some(SignedIn {
                                        address,
                                        name: name.clone(),
                                        account,
                                        server: there.clone(),
                                        stretched,
                                    });
                                    // Someone who comes back after the wait has only to open what is there.
                                    if service.open_sealed() {
                                        return service.respond("sign-in", seq, &[flag("waiting")]);
                                    }
                                    service.dirty.network = true;
                                    service.wait_for_approval(seq, there, name, sign_in);
                                }
                                Err(e) => service.fail("sign-in", seq, pair::word(&e)),
                            }
                        });
                    },
                );
            }
        });
    }

    pub(super) fn recover(&mut self, seq: u64, props: &[Prop]) {
        if self.is_ready() || self.back.is_busy {
            return self.fail("recover", seq, "both");
        }
        if let Some(words) = get(props, "words") {
            let words = Zeroizing::new(words.to_owned());
            let (words, there) = match words.split_once('/') {
                Some((words, there)) => {
                    (Zeroizing::new(words.to_owned()), Some(there.to_lowercase()))
                }
                None => (words, None),
            };
            let server = get(props, "server")
                .or_else(|| get(props, "address"))
                .or(there.as_deref());
            let server = server.and_then(|s| host(s.rsplit('@').next().unwrap_or_default()));
            return self.recover_with_words(seq, words, server);
        }
        if get(props, "way") == Some("password") {
            return self.recover_with_password(seq);
        }
        let (Some(own), Some(person)) = (get(props, "address"), get(props, "person")) else {
            return self.fail("recover", seq, "no-address");
        };
        let (own, person) = (own.trim().to_owned(), person.trim().to_owned());
        let web = self.outside.web.clone();
        self.back.is_busy = true;
        self.work(move || {
            let found =
                find_address(&*web, &own).and_then(|o| Ok((o, find_address(&*web, &person)?)));
            move |service: &mut Self| {
                service.back.is_busy = false;
                let (account, helper) = match found {
                    Ok(found) => found,
                    Err(why) => return service.fail("recover", seq, why),
                };
                let servers = (address_of(&account.server), address_of(&helper.server));
                let (Some(there), Some(theirs)) = servers else {
                    return service.fail("recover", seq, "no-server");
                };
                let request = Request::Log {
                    account: helper.account,
                };
                service.ask_server(theirs.clone(), request, move |service, answer| {
                    let log = match answer {
                        Ok(Reply::Log { log }) => Log::read(&helper.account, &log).ok(),
                        ref other => return service.fail("recover", seq, trouble(other)),
                    };
                    let Some(log) = log else {
                        return service.fail("recover", seq, "unknown");
                    };
                    let devices: Vec<TransportId> =
                        log.state().devices.values().map(|d| d.transport).collect();
                    service.ask_for_help(seq, own, account.account, &there, &theirs, &devices);
                });
            }
        });
    }

    fn asker(&self, account: &AccountId, to: Option<TransportId>) -> Option<Asker> {
        let asked = Asking::new(&self.keys, &self.outside.info, account);
        let (asking, first) = asked.ok()?;
        Some(Asker { to, asking, first })
    }

    fn ask_for_help(
        &mut self,
        seq: u64,
        address: String,
        account: AccountId,
        there: &api::Address,
        theirs: &api::Address,
        devices: &[TransportId],
    ) {
        let helpers: Vec<Asker> = devices
            .iter()
            .take(20)
            .filter_map(|d| self.asker(&account, Some(*d)))
            .collect();
        let Some(server) = self.asker(&account, None).filter(|_| !helpers.is_empty()) else {
            return self.fail("recover", seq, "failed");
        };
        for helper in &helpers {
            if let Some(to) = helper.to {
                self.post_at(theirs.clone(), to, &Letter::Recover(helper.first.clone()));
            }
        }
        self.kept.back = Some(Back {
            account,
            address,
            way: Way::People,
            place: place(there),
            helpers,
            helpers_at: Some(place(theirs)),
            server,
            pieces: Vec::new(),
            sealed: Vec::new(),
            wait: None,
        });
        self.back.digits.clear();
        self.back.waiting = Some((seq, Instant::now()));
        self.back.asked = None;
        self.dirty.kept = true;
        self.dirty.network = true;
        self.dirty.shown = true;
    }

    fn recover_with_words(&mut self, seq: u64, words: Zeroizing<String>, server: Option<String>) {
        let Some(server) = server else {
            return self.fail("recover", seq, "no-address");
        };
        let web = self.outside.web.clone();
        self.back.is_busy = true;
        self.work(move || {
            // The public part of the key takes a second.
            let key = RecoveryKey::parse(&words).map(|key| {
                let id = key.public().box_key.id();
                (key, id)
            });
            let server = find_server(&*web, &server).map(|s| address_of(&s));
            move |service: &mut Self| {
                service.back.is_busy = false;
                let (Ok((key, id)), Ok(server)) = (key, &server) else {
                    let why = server.err().unwrap_or("wrong");
                    return service.fail("recover", seq, why);
                };
                let Some(server) = server.clone() else {
                    return service.fail("recover", seq, "no-server");
                };
                service.ask_server(
                    server,
                    Request::Recover { key: id },
                    move |service, answer| {
                        let Ok(Reply::Log { log }) = answer else {
                            return service.fail("recover", seq, trouble(&answer));
                        };
                        match Log::from_bytes(&log) {
                            Ok(log) => service.get_back_in(log, key, Some(seq)),
                            Err(e) => service.fail("recover", seq, pair::word(&e)),
                        }
                    },
                );
            }
        });
    }

    /// The email with a code. Someone has signed in right before.
    fn recover_with_password(&mut self, seq: u64) {
        let Some(signed_in) = &self.back.signed_in else {
            return self.fail("recover", seq, "wrong-password");
        };
        let account = signed_in.account;
        let Some(asker) = self.asker(&account, None) else {
            return self.fail("recover", seq, "failed");
        };
        let request = Request::SignIn {
            name: signed_in.name.clone(),
            sign_in: signed_in.stretched.sign_in.to_vec(),
            message: asker.first.clone(),
        };
        let (server, address) = (signed_in.server.clone(), signed_in.address.clone());
        let back = Back {
            account,
            address,
            way: Way::Password,
            place: place(&server),
            helpers: Vec::new(),
            helpers_at: None,
            server: asker,
            pieces: Vec::new(),
            sealed: Vec::new(),
            wait: None,
        };
        self.ask_server(server, request, move |service, answer| match answer {
            Ok(Reply::Sent) => {
                service.kept.back = Some(back);
                // The code comes first, so there is nothing to ask before.
                service.back.asked = Some(Instant::now());
                service.dirty.kept = true;
                service.respond("recover", seq, &[flag("sent")]);
            }
            other => service.fail("recover", seq, trouble(&other)),
        });
    }

    pub(super) fn enter_code(&mut self, seq: u64, code: &str) {
        let Some(back) = self.kept.back.as_ref().filter(|b| b.way == Way::Password) else {
            return self.fail("sign-in-code", seq, "wrong");
        };
        let name = back
            .address
            .split('@')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let code: String = code.chars().filter(char::is_ascii_digit).take(12).collect();
        let server = api::Address::from(&back.place);
        self.ask_server(
            server,
            Request::Code { name, code },
            move |service, answer| {
                let why = match &answer {
                    Ok(Reply::Wait { .. } | Reply::Piece { .. }) => None,
                    Ok(Reply::Refused { why }) if why == api::refusals::WRONG => Some("wrong"),
                    other => Some(trouble(other)),
                };
                if let Some(why) = why {
                    return service.fail("sign-in-code", seq, why);
                }
                service.server_piece(answer);
                let wait = service.kept.back.as_ref().and_then(|b| b.wait);
                let wait: Vec<Prop> = wait
                    .map(|w| val("wait", w.to_string()))
                    .into_iter()
                    .collect();
                service.respond("sign-in-code", seq, &wait);
            },
        );
    }

    /// What the server says to whoever wants its piece
    pub(super) fn server_piece(&mut self, answer: Result<Reply, Trouble>) {
        let Some(back) = &mut self.kept.back else {
            return;
        };
        match answer {
            Ok(Reply::Wait { until }) => back.wait = Some(until),
            Ok(Reply::Piece { message, sealed }) => {
                match back.server.asking.piece(&self.keys, &message) {
                    Ok(piece) => back.pieces.push(piece.to_bytes().to_vec()),
                    Err(e) => return tracing::warn!("the server has sent something wrong: {e}"),
                }
                back.wait = None;
                back.sealed = sealed;
                self.open_sealed();
                self.combine();
            }
            Ok(Reply::Refused { why }) if why == api::refusals::DENIED => {
                self.kept.back = None;
                let text = tr!("Someone with one of the devices of the account has refused it.");
                self.notify(tr!("You can’t get back in to the account"), text);
            }
            _ => {}
        }
        self.dirty.kept = true;
        self.dirty.shown = true;
    }

    /// The other piece, with the password. False if there is none, or this isn't the right one.
    fn open_sealed(&mut self) -> bool {
        let (Some(back), Some(signed_in)) = (&mut self.kept.back, &self.back.signed_in) else {
            return false;
        };
        if back.sealed.is_empty() || back.account != signed_in.account {
            return false;
        }
        let Ok(piece) = signed_in.stretched.open(&back.sealed) else {
            return false;
        };
        back.sealed.clear();
        back.pieces.push(piece.to_bytes().to_vec());
        self.dirty.kept = true;
        self.combine();
        true
    }

    /// With two pieces, there is the whole key again.
    fn combine(&mut self) {
        let Some(back) = self
            .kept
            .back
            .as_ref()
            .filter(|b| b.pieces.len() > 1 && !self.back.is_busy)
        else {
            return;
        };
        let pieces: Vec<Piece> = back
            .pieces
            .iter()
            .filter_map(|p| Piece::from_bytes(p).ok())
            .collect();
        let mut pairs = pieces
            .iter()
            .enumerate()
            .flat_map(|(at, one)| pieces[at + 1..].iter().map(move |two| (one, two)));
        let Some(key) = pairs.find_map(|(one, two)| pieces::combine(one, two).ok()) else {
            return tracing::info!("the pieces so far don't belong together");
        };
        let (account, server) = (back.account, api::Address::from(&back.place));
        self.back.is_busy = true;
        self.ask_server(server, Request::Log { account }, move |service, answer| {
            service.back.is_busy = false;
            // Without the log, it is tried again later.
            if let Ok(Reply::Log { log }) = answer
                && let Ok(log) = Log::read(&account, &log)
            {
                service.get_back_in(log, key, None);
            }
        });
    }

    fn get_back_in(&mut self, log: Log, key: RecoveryKey, seq: Option<u64>) {
        let (keys, info, time) = (self.keys.clone(), self.outside.info.clone(), now());
        self.back.is_busy = true;
        self.work(move || {
            let (mut log, new) = (log, RecoveryKey::generate());
            let result = log.recover(&key, &new, &keys, &info, time).map(|()| (log, new));
            move |service: &mut Self| {
                service.back.is_busy = false;
                match result {
                    Ok((log, new)) => {
                        if let Some(back) = service.kept.back.take() {
                            // The server still knows it by that name.
                            let name = back.address.split('@').next().unwrap_or_default();
                            service.kept.ways.name = name.to_ascii_lowercase();
                            service.kept.ways.time = clock::wall();
                        }
                        // Signing in with the help of another device isn't needed anymore.
                        for number in service.invites.keys().copied().collect::<Vec<_>>() {
                            service.cancel_invite(number);
                        }
                        service.kept.is_signed_out = false;
                        service.back.signed_in = None;
                        service.back.digits.clear();
                        service.keep_recovery(new);
                        service.kept.confirmed.first(&log, &service.keys.id());
                        service.set_new_log(log);
                        let text = tr!("Your other devices have to rejoin one by one. Someone has to agree to that on each of them.");
                        service.notify(tr!("You’re back in your account"), text);
                        if let Some(seq) = seq {
                            service.respond("recover", seq, &[]);
                        }
                    }
                    Err(e) => {
                        tracing::warn!("the account can't be recovered: {e}");
                        if let Some(seq) = seq {
                            service.fail("recover", seq, pair::word(&e));
                        }
                    }
                }
            }
        });
    }

    pub(super) fn tick_back(&mut self) {
        if self
            .back
            .password
            .as_ref()
            .is_some_and(|(_, since)| since.elapsed() > FORGET)
        {
            self.back.password = None;
        }
        if let Some((seq, _)) = self
            .back
            .waiting
            .take_if(|(_, since)| since.elapsed() > DIGITS)
        {
            // The people who help aren't online. The digits are in `link-account` later.
            self.respond("recover", seq, &[flag("waiting")]);
        }
        if self
            .back
            .asking
            .as_ref()
            .is_some_and(|(_, since)| since.elapsed() > FORGET)
        {
            self.back.asking = None;
            self.dirty.network = true;
        }
        self.tick_helping();
        self.tick_rejoin();
        let Some(back) = &self.kept.back else {
            return;
        };
        let is_time = self.back.asked.is_none_or(|a| a.elapsed() > AGAIN);
        let has_server_piece =
            !back.sealed.is_empty() || (back.way == Way::Password && !back.pieces.is_empty());
        if is_time && !has_server_piece && back.wait.is_none_or(|w| w <= now()) {
            self.back.asked = Some(Instant::now());
            let request = Request::Ask {
                account: back.account,
                message: back.server.first.clone(),
            };
            let server = api::Address::from(&back.place);
            self.ask_server(server, request, |service, answer| {
                service.server_piece(answer)
            });
        }
        self.fetch_help();
    }

    /// A device without an account gets its messages from the server of those that help.
    fn fetch_help(&mut self) {
        let Some(at) = self.kept.back.as_ref().and_then(|b| b.helpers_at.as_ref()) else {
            return;
        };
        let (key, server) = (at.key, api::Address::from(at));
        let is_paused = self.back.pause.is_some_and(|p| p > Instant::now());
        if is_paused || !self.back.fetching.insert(key) {
            return;
        }
        let there = server.clone();
        let request = Request::Fetch {
            wait: FETCH,
            knows: None,
        };
        self.ask_server(server, request, move |service, answer| {
            service.back.fetching.remove(&key);
            let Ok(Reply::Messages { messages, .. }) = answer else {
                service.back.pause = Some(Instant::now() + Duration::from_secs(30));
                return;
            };
            let numbers: Vec<u64> = messages.iter().map(|m| m.number).collect();
            for message in messages {
                if let Ok(Letter::Recovered(data)) = serde_json::from_slice(&message.data) {
                    service.help_came(&message.from, &data);
                }
            }
            if numbers.is_empty() {
                // Some servers may answer at once.
                service.back.pause = Some(Instant::now() + Duration::from_secs(3));
            } else {
                service.save();
                service.ask_server(there, Request::Drop { messages: numbers }, |_, _| {});
            }
        });
    }

    /// Someone who helps has answered: with their part of the digits first, and with the piece at the end.
    pub(super) fn help_came(&mut self, from: &TransportId, data: &[u8]) {
        let Some(back) = &mut self.kept.back else {
            return;
        };
        let at = back.helpers_at.as_ref().map(api::Address::from);
        let Some(helper) = back.helpers.iter_mut().find(|h| h.to == Some(*from)) else {
            return;
        };
        if helper.asking.digits().is_some() {
            match helper.asking.piece(&self.keys, data) {
                Ok(piece) => {
                    back.pieces.push(piece.to_bytes().to_vec());
                    self.dirty.kept = true;
                    self.dirty.shown = true;
                    self.combine();
                }
                Err(e) => tracing::info!("someone who helps has sent something wrong: {e}"),
            }
            return;
        }
        let Ok(answer) = helper.asking.message(data) else {
            return;
        };
        let digits = helper.asking.digits().unwrap_or_default().to_owned();
        self.dirty.kept = true;
        self.dirty.shown = true;
        if let Some(at) = at {
            self.post_at(at, *from, &Letter::Recover(answer));
        }
        let number = self.back.digits.len() + 1;
        self.back.digits.push((format!("{number}"), digits.clone()));
        if let Some((seq, _)) = self.back.waiting.take() {
            self.respond("recover", seq, &[val("digits", digits)]);
        }
    }

    // -- For someone who trusts us -------------------------------------------------------------------------------------------------------

    pub(super) fn recovery_wanted(&mut self, from: &TransportId, message: &[u8]) {
        // The second message belongs to what is going on already.
        let ongoing = self
            .kept
            .helping
            .values_mut()
            .find(|h| h.device().transport == *from);
        if let Some(helping) = ongoing
            && helping.message(message).is_ok()
        {
            self.dirty.kept = true;
            return;
        }
        // The mailbox can bring the first one again. With another number of ours, the digits there would be wrong from then on.
        let again = self
            .kept
            .help_asked
            .iter()
            .find(|(a, h)| h.message == message && self.kept.helping.contains_key(*a));
        if let Some(answer) = again.map(|(_, h)| h.answer.clone()) {
            if let Some(server) = self.own_server() {
                self.post_at(server, *from, &Letter::Recovered(answer));
            }
            return;
        }
        let Ok((helping, answer)) = Helping::new(message) else {
            return;
        };
        let account = *helping.account();
        if !self.kept.holding.contains_key(&account) || helping.device().transport != *from {
            return;
        }
        let Some(server) = self.own_server() else {
            return;
        };
        let is_new = !self.kept.helping.contains_key(&account);
        self.post_at(server, *from, &Letter::Recovered(answer.clone()));
        let asked = HelpAsked {
            message: message.to_vec(),
            answer,
        };
        self.kept.help_asked.insert(account, asked);
        self.kept.helping.insert(account, helping);
        self.dirty.kept = true;
        self.dirty.shown = true;
        if is_new {
            let name = self
                .people
                .notes
                .person(&account)
                .map(|p| p.name)
                .unwrap_or_default();
            let title = tr!("“{name}” needs help to get back in", name);
            self.notify_about(
                &super::questions::settings_of("person", &account),
                &title,
                tr!("Call them. If it is really them, enter the digits that they tell you."),
            );
        }
    }

    /// Someone here has entered the digits.
    pub(super) fn help_recover(&mut self, props: &[Prop]) -> Result<Vec<Prop>, &'static str> {
        let person = self.person(props).ok_or("unknown")?;
        let digits = get(props, "digits").unwrap_or_default();
        let digits: String = digits
            .chars()
            .filter(char::is_ascii_digit)
            .take(12)
            .collect();
        let helping = self.kept.helping.get_mut(&person).ok_or("unknown")?;
        let result = helping.enter(&digits);
        let device = helping.device().name.clone();
        self.dirty.kept = true;
        if let Err(e) = result {
            let why = pair::word(&e);
            if why == "void" {
                self.kept.helping.remove(&person);
                self.dirty.shown = true;
            }
            return Err(why);
        }
        // Their devices hear about it before we give anything, and any of them can refuse.
        let until = now() + REFUSE;
        let holding = self.kept.holding.get_mut(&person).ok_or("not-trusted")?;
        holding.told = Some(until);
        let log = self.people.log(&person).ok_or("unknown")?;
        let devices: Vec<TransportId> = log.state().devices.values().map(|d| d.transport).collect();
        for key in devices {
            self.post(
                &key,
                &Letter::Helped {
                    device: device.clone(),
                },
            );
        }
        self.dirty.shown = true;
        Ok(vec![val("wait", until.to_string())])
    }

    fn tick_helping(&mut self) {
        let time = now();
        let over = |h: &Holding| h.told.is_some_and(|t| t <= time);
        let ready: Vec<AccountId> = self
            .kept
            .holding
            .iter()
            .filter(|(_, h)| over(h))
            .map(|(a, _)| *a)
            .collect();
        for person in ready {
            let Some(server) = self.own_server() else {
                return;
            };
            let Some(holding) = self.kept.holding.get_mut(&person) else {
                continue;
            };
            holding.told = None;
            let piece = Piece::from_bytes(&holding.piece);
            self.dirty.kept = true;
            self.dirty.shown = true;
            let (Some(helping), Ok(piece)) = (self.kept.helping.remove(&person), piece) else {
                continue;
            };
            let to = helping.device().transport;
            match helping.answer(&self.keys, &piece) {
                Ok(answer) => self.post_at(server, to, &Letter::Recovered(answer)),
                Err(e) => tracing::error!("a piece of a recovery key can't be given: {e}"),
            }
        }
    }

    /// One of the devices of the person says that this isn't them.
    pub(super) fn recovery_refused(&mut self, from: &TransportId) {
        let Some(person) = self.who_is(from).filter(|w| !w.own).map(|w| w.person) else {
            return;
        };
        if self.kept.helping.remove(&person).is_none() {
            return;
        }
        if let Some(holding) = self.kept.holding.get_mut(&person) {
            holding.told = None;
        }
        self.dirty.kept = true;
        self.dirty.shown = true;
        let name = self
            .people
            .notes
            .person(&person)
            .map(|p| p.name)
            .unwrap_or_default();
        let title = tr!("“{name}” doesn’t need help", name);
        self.notify(
            &title,
            tr!("Someone at one of their devices has refused it, so nothing was given to the new one."),
        );
    }

    // -- When someone gets back in to our account -------------------------------------------------------------------------------------------

    pub(super) fn recovering_there(&mut self, recovering: Option<api::Recovering>) {
        let is_new = recovering.as_ref().map(|r| r.until)
            != self.server.recovering.as_ref().map(|r| r.until);
        self.server.recovering = recovering;
        if !is_new {
            return;
        }
        self.dirty.shown = true;
        if let Some(recovering) = &self.server.recovering {
            let name = plain_name(&recovering.name);
            self.warn(&name);
        }
    }

    pub(super) fn recovery_given(&mut self, from: &TransportId, device: &str) {
        self.back.helped.insert(*from);
        self.dirty.shown = true;
        self.warn(device);
    }

    fn warn(&mut self, device: &str) {
        let title = tr!(
            "“{device}” is trying to get back in to your account",
            device
        );
        let place = super::questions::settings("recovery");
        self.notify_about(&place, &title, tr!("If that isn’t you, refuse it."));
    }

    pub(super) fn is_recovering(&self) -> bool {
        self.server.recovering.is_some() || !self.back.helped.is_empty()
    }

    pub(super) fn refuse_recover(&mut self) {
        for helper in std::mem::take(&mut self.back.helped) {
            self.post(&helper, &Letter::Refuse);
        }
        self.ask_own(Request::Refuse, |_, _| {});
        self.server.recovering = None;
        self.dirty.shown = true;
    }

    // -- Joining again --------------------------------------------------------------------------------------------------------------------------

    /// What the account was before, on the device with which someone has got back in
    pub(super) fn eras_before(&self) -> Vec<OpHash> {
        let Some(log) = &self.log else {
            return Vec::new();
        };
        let begun = |what: &byo_link::account::What| {
            use byo_link::account::What;
            matches!(what, What::Created | What::Recovered(_))
        };
        let mut all: Vec<OpHash> = log
            .history()
            .into_iter()
            .filter(|e| begun(&e.what))
            .map(|e| e.hash)
            .collect();
        all.retain(|e| *e != log.state().era);
        all
    }

    /// Devices of ours that see the account from another era. They can't do anything, but they can ask to be with us again.
    pub(super) fn returning(&self) -> Vec<(TransportId, Places)> {
        let Some(log) = self.log.as_ref().filter(|_| self.is_ready()) else {
            return Vec::new();
        };
        let refused = self.kept.elsewhere.as_ref().is_none_or(|e| e.is_refused);
        let elsewhere = self.kept.elsewhere.as_ref().filter(|_| !refused);
        let ahead = elsewhere.and_then(|e| log.state_in(&e.era)?.devices.get(&e.device));
        let before = self.eras_before();
        let behind = before
            .iter()
            .rev()
            .filter_map(|e| log.state_in(e))
            .flat_map(|s| s.devices.values());
        let relay = log.state().servers.iter().find_map(|s| s.relay.clone());
        let now = &log.state().devices;
        let all = ahead
            .into_iter()
            .chain(behind)
            .filter(|d| !now.contains_key(&d.id) && d.id != self.keys.id());
        all.map(|d| (d.transport, self.places(&d.transport, relay.clone())))
            .collect()
    }

    pub(super) fn is_returning(&self, peer: &Peer) -> bool {
        let is_known = self
            .log
            .as_ref()
            .is_some_and(|l| l.elsewhere(peer).is_some());
        is_known
            && self
                .returning()
                .iter()
                .any(|(key, _)| *key == peer.transport)
    }

    /// Someone here has agreed. Returns whether the other device is one of those.
    pub(super) fn greet_returning(&mut self, peer: &TransportId) -> bool {
        // It could also be someone who only manages this device, or whose device we manage.
        let is_returning = || self.returning().iter().any(|(key, _)| key == peer);
        if self.who_is(peer).is_some() || !is_returning() {
            return false;
        }
        if let Some(log) = &self.log {
            self.say(peer, &Say::Sync(Sync::heads(log)));
        }
        self.say_status();
        self.ask_to_rejoin(true);
        true
    }

    pub(super) fn returning_said(&mut self, peer: &TransportId, what: Say) {
        match what {
            Say::Rejoin(sealed) => self.wants_return(peer, &sealed),
            Say::WantBackups => self.reading_wanted(peer),
            Say::Backups(status) => self.source_said(peer, status),
            Say::Sync(Sync::Heads { account, heads }) if self.is_own(&account) => {
                let answers = self
                    .log
                    .as_ref()
                    .map(|l| Sync::answers(l, &heads))
                    .unwrap_or_default();
                for answer in answers {
                    self.say(peer, &Say::Sync(answer));
                }
            }
            Say::Sync(sync @ Sync::Operations { .. }) => {
                self.merge_own(|log| sync.take(log).is_ok_and(|r| r.new > 0));
            }
            _ => {}
        }
    }

    pub(super) fn recovered_with(&self) -> Option<String> {
        let elsewhere = self.kept.elsewhere.as_ref()?;
        let state = self.log.as_ref()?.state_in(&elsewhere.era)?;
        state.devices.get(&elsewhere.device).map(|d| d.name.clone())
    }

    /// Someone has shown the password of this computer, and wants it to be with the new device.
    /// `allows` is what that one can use here without asking, once it has let us in.
    pub(super) fn rejoin(&mut self, allows: Vec<Feature>) {
        let (Some(log), Some(elsewhere)) = (&self.log, &mut self.kept.elsewhere) else {
            return;
        };
        let certificate = log.rejoin(&self.keys, &self.outside.info, &elsewhere.era);
        let agreed = certificate.map_err(|e| e.to_string());
        let agreed = agreed.and_then(|c| serde_json::to_vec(&c).map_err(|e| e.to_string()));
        match agreed {
            Ok(agreed) => {
                elsewhere.agreed = Some(agreed);
                elsewhere.allows = allows;
                elsewhere.is_refused = false;
                self.dirty.kept = true;
                self.dirty.network = true;
                self.dirty.shown = true;
                // It may have been agreed to in the app, while we were asking as well.
                self.end_questions(|a| matches!(a, About::Rejoin));
                self.ask_to_rejoin(false);
            }
            Err(e) => {
                tracing::warn!("this device can't rejoin: {e}");
                let text = tr!("Sign out on it, and add it again like a new one.");
                let place = super::questions::settings("account");
                self.notify_about(&place, tr!("This device can’t rejoin your account"), text);
            }
        }
    }

    fn ask_to_rejoin(&mut self, is_connected: bool) {
        let elsewhere = self.kept.elsewhere.as_ref();
        let Some((era, id, agreed)) =
            elsewhere.and_then(|e| Some((e.era, e.device, e.agreed.clone()?)))
        else {
            return;
        };
        let state = self.log.as_ref().and_then(|l| l.state_in(&era));
        let Some(state) = state else {
            return;
        };
        let server = state.servers.iter().find_map(address_of);
        let Some((to, sealed)) = state.devices.get(&id).and_then(|d| {
            Some((
                d.transport,
                keys::seal(&self.keys, &d.box_key, REJOIN, &agreed).ok()?,
            ))
        }) else {
            return;
        };
        self.back.rejoined = Some(Instant::now());
        self.say(&to, &Say::Rejoin(sealed.clone()));
        if !is_connected && let Some(server) = server {
            self.post_at(server, to, &Letter::Rejoin(sealed));
        }
    }

    /// The answer can be in the log at our server, if both are never on at the same time.
    fn tick_rejoin(&mut self) {
        let is_waiting = self
            .kept
            .elsewhere
            .as_ref()
            .is_some_and(|e| e.agreed.is_some());
        if is_waiting && self.back.rejoined.is_none_or(|r| r.elapsed() > AGAIN) {
            self.back.rejoined = Some(Instant::now());
            self.fetch_log();
        }
    }

    /// Whether the new device has let us in
    pub(super) fn has_rejoined(&mut self) {
        let Some(elsewhere) = self.kept.elsewhere.as_ref().filter(|e| e.agreed.is_some()) else {
            return;
        };
        let (era, device, allows) = (elsewhere.era, elsewhere.device, elsewhere.allows.clone());
        let Some(log) = &mut self.log else {
            return;
        };
        if log.enter(&self.keys, &era).is_err() {
            return;
        }
        self.kept.elsewhere = None;
        self.kept.confirmed.first(log, &self.keys.id());
        // The key and the pieces are those from before.
        self.recovery = None;
        if let Err(e) = self.store.set_recovery(None) {
            tracing::warn!("the old recovery key can't be deleted: {e}");
        }
        // The address stays the same, unless the new device knows better.
        self.kept.ways = Ways {
            time: 1,
            name: std::mem::take(&mut self.kept.ways.name),
            ..Ways::default()
        };
        self.server.has = None;
        self.log_changed();
        self.allow_with_setup(&device, &allows);
        self.notify(tr!("This device has rejoined your account"), "");
    }

    /// On the device with which someone has got back in: another one wants to be in the account again.
    pub(super) fn wants_return(&mut self, from: &TransportId, sealed: &[u8]) {
        let Ok(opened) = keys::open(&self.keys.box_key, REJOIN, sealed) else {
            return;
        };
        let claims = opened.claims();
        let eras = self.eras_before();
        let Some(log) = &self.log else {
            return;
        };
        let device = eras
            .iter()
            .find_map(|e| log.state_in(e)?.devices.get(&claims));
        let Some(device) = device.filter(|d| d.transport == *from) else {
            return;
        };
        let Ok(data) = opened.verify(&device.sign) else {
            return;
        };
        let certificate = serde_json::from_slice::<Certificate>(&data).ok();
        let certificate =
            certificate.filter(|c| c.device().id == claims && *c.account() == log.account());
        let Some(certificate) = certificate.filter(|c| c.check().is_ok()) else {
            return;
        };
        if log.state().devices.contains_key(&claims) || self.back.returning.contains_key(&claims) {
            return;
        }
        self.back.returning.insert(claims, certificate);
        self.ask(About::Return(claims));
    }

    pub(super) fn returning_name(&self, device: &DeviceId) -> Option<String> {
        self.back
            .returning
            .get(device)
            .map(|c| c.device().name.clone())
    }

    pub(super) fn let_return(&mut self, device: &DeviceId, is_allowed: bool) {
        let Some(certificate) = self.back.returning.remove(device).filter(|_| is_allowed) else {
            return;
        };
        let Some(log) = &mut self.log else {
            return;
        };
        if let Err(e) = log.add(&self.keys, &certificate, false) {
            return tracing::warn!("a device can't be added again: {e}");
        }
        self.kept.confirmed.confirm(certificate.device());
        let answers = Sync::answers(log, &[]);
        // Until it has all of this, it doesn't know that it is one of us again.
        for answer in answers {
            self.say(&certificate.device().transport, &Say::Sync(answer));
        }
        self.log_changed();
    }

    /// “This Wasn’t Me”. It decides nothing for the others, but they hear about it.
    pub(super) fn refuse_elsewhere(&mut self) {
        let (Some(log), Some(elsewhere)) = (&mut self.log, &mut self.kept.elsewhere) else {
            return;
        };
        elsewhere.is_refused = true;
        elsewhere.agreed = None;
        if let Err(e) = log.refuse(&self.keys, &elsewhere.era) {
            tracing::warn!("others can't be told: {e}");
        }
        self.dirty.kept = true;
        self.log_changed();
        self.renew_recovery();
        let text = tr!(
            "It gets nothing from this device. Choose a new password for your account, if it had one, and look at your devices."
        );
        self.notify(tr!("The other device was refused"), text);
    }

    pub(super) fn ask_about_rejoining(&mut self, allows: Vec<Feature>) {
        self.ask_in_person(InPerson::Rejoin { allows });
    }

    // -- Secrets for all devices of the account ------------------------------------------------------------------------------------------------------

    pub(super) fn seal(&self, props: &[Prop]) -> Result<Prop, &'static str> {
        let purpose = secret_purpose(props)?;
        let text = get(props, "text").ok_or("wrong")?;
        if text.len() > SEALED / 2 {
            return Err("too-large");
        }
        let log = self.log.as_ref().ok_or("not-ready")?;
        let key = log.key(&self.keys).map_err(|_| "not-ready")?;
        let sealed = key.seal(&purpose, text.as_bytes()).map_err(|_| "failed")?;
        Ok(val("sealed", byo_kit::out::base64(&sealed)))
    }

    /// Also with older keys of the account, which it had when that was sealed
    pub(super) fn unseal(&self, props: &[Prop]) -> Result<Prop, &'static str> {
        use base64::Engine;
        let purpose = secret_purpose(props)?;
        let sealed = get(props, "sealed")
            .filter(|s| s.len() <= SEALED * 4 / 3 + 4)
            .ok_or("wrong")?;
        let sealed = base64::engine::general_purpose::STANDARD
            .decode(sealed)
            .map_err(|_| "wrong")?;
        let log = self.log.as_ref().ok_or("not-ready")?;
        let mut keys = log.keys(&self.keys).into_iter().filter(|k| k.fits(&sealed));
        let text = keys
            .find_map(|k| k.open(&purpose, &sealed).ok())
            .ok_or("denied")?;
        let text = String::from_utf8(text).map_err(|_| "wrong")?;
        Ok(val("text", text))
    }
}

/// So that what one program has sealed is nothing that another one of ours takes for its own
fn secret_purpose(props: &[Prop]) -> Result<String, &'static str> {
    let purpose = get(props, "purpose")
        .filter(|p| super::streams::is_service(p))
        .ok_or("wrong")?;
    Ok(format!("byo-secret:{purpose}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_for_addresses() {
        assert_eq!(suggested("Ana Lopes"), "ana.lopes");
        assert_eq!(suggested("Łukasz!"), "ukasz");
        assert_eq!(suggested("…"), "user");
    }
}

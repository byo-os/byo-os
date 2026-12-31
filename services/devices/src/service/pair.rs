//! Adding devices and people: with a text or code that one side shows, or with numbers that both compare.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::val;
use byo_kit::page::flag_if;
use byo_kit::props::{get, has};
use byo_link::account::{Info, Log};
use byo_link::channel::Peer;
use byo_link::frame::{Header, PAIR, Refusal};
use byo_link::grants::Feature;
use byo_link::keys::DeviceKeys;
use byo_link::pairing::{
    Invitation, Me, Meeting, Met, Origin, Outcome, Output, Pairing, Purpose, Ticket,
};
use byo_link::{AccountId, Error, GroupId, TransportId, plain_name};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use zeroize::Zeroizing;

use super::letters::{address_of, find_server, host, trouble};
use super::questions::{About, allowed_with_setup};
use super::streams::Stream;
use super::{Service, now, passes};
use crate::clock;
use crate::net::Places;
use crate::net::api::{self, Reply, Request};
use crate::store::Raising;

/// How many there can be at once, and how many that others have begun
const MOST: usize = 12;
const MOST_FROM_OTHERS: usize = 2;
const MOST_NEARBY: usize = 100;
/// How long one is shown after it is over
const AFTER: Duration = Duration::from_secs(60);
/// How long a program waits for the digits before it hears that they will come later
const DIGITS: Duration = Duration::from_secs(20);
/// How long to wait until our own relay is there, before others are told where we are
const RELAY: Duration = Duration::from_secs(8);
/// How long both sides can take in total, in milliseconds
const LONGEST: u64 = 600_000;
/// How long someone has to enter a name for a new account. The pairing itself waits as long.
const NAMING: u64 = 300_000;
const CHILD: &str = "child";
const HELP: &str = "help";
/// In what the other side hears first: which of the codes it is
const NUMBER: &str = "code";
/// Of our own that others in the network hear of
const MOST_CODES: usize = 4;
/// How many there are for the number that a short code begins with
const NUMBERS: u32 = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum State {
    Waiting,
    /// Neither side has an account yet, and someone enters a name for it on one of them.
    Name,
    Compare,
    Asks,
    Done,
    Failed,
}

/// Setting up the first device of a child. That is getting to know a person, who then joins a family right away.
#[derive(Clone)]
pub(super) struct Child {
    /// Which family, on the device of the adult. The new device doesn't know that yet.
    group: Option<GroupId>,
    name: String,
}

/// Someone who helps with a device. They only know each other for as long as that takes, unless they did before.
struct Helping {
    /// The program that waits, on the device of whoever helps
    seq: Option<u64>,
}

pub(super) struct Invite {
    purpose: Purpose,
    child: Option<Child>,
    help: Option<Helping>,
    /// The device of the child should be managed by whoever sets it up.
    is_managing: bool,
    way: &'static str,
    /// Ours, which is shown
    invitation: Option<Invitation>,
    /// Of someone else
    ticket: Option<Ticket>,
    pub text: String,
    pub code: String,
    /// Which one it is in the local network
    number: Option<u32>,
    pub digits: String,
    pub name: String,
    pub state: State,
    pub error: String,
    /// Of `clock::steady`
    until: u64,
    pairing: Option<Pairing>,
    stream: Option<u64>,
    /// Where we have found the other one, for when both know each other, as nothing else may say that
    met_at: Option<(TransportId, Places)>,
    /// For how to get in touch before there is an account
    pub relay: Option<String>,
    groups: Vec<String>,
    is_shared: bool,
    /// Whose numbers are compared
    person: Option<AccountId>,
    /// Someone here has begun it, in the app.
    is_ours: bool,
    /// Which apps were open then. Once they have all ended, nobody there knows of it any more, even if they come back.
    apps: BTreeSet<String>,
    is_left: bool,
    /// The account is made here, if there is none yet. Otherwise, the other side does that.
    is_founding: bool,
    /// Only people here can allow this, either in the app or in an alert of ours.
    needs_answer: bool,
    is_confirmed: bool,
    /// What the other device of ours can use here without asking, once it is added
    allows: Vec<Feature>,
    signing: Option<Signing>,
    over: Option<Instant>,
}

/// Signing in on a new device, which another one has to approve
struct Signing {
    seq: Option<u64>,
    since: Instant,
    /// What to tell the server, once we can say where we are
    request: Option<(api::Address, String, Zeroizing<Vec<u8>>)>,
}

/// A device in the same network
pub(super) struct Nearby {
    pub addresses: Vec<SocketAddr>,
    pub name: String,
    pub kind: String,
    codes: Vec<u32>,
    /// Anyone can send something to it.
    pub is_receiving: bool,
}

/// What we say in the local network, in few bytes
#[derive(Serialize, Deserialize)]
struct Near {
    n: String,
    k: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    c: Option<u32>,
    /// More codes that are shown, for other devices
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    o: Vec<u32>,
    /// Whether it takes files from anyone
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    r: bool,
}

/// For programs
pub(super) fn word(error: &Error) -> &'static str {
    match error {
        Error::Expired | Error::TimedOut => "expired",
        Error::Used => "used",
        Error::WrongCode | Error::NotAnInvitation | Error::Malformed(_) => "wrong",
        Error::TooManyTries => "void",
        Error::WrongPurpose | Error::Link => "wrong-purpose",
        Error::WrongPeer | Error::NotTheirs | Error::Signature => "mismatch",
        Error::Cancelled | Error::CancelledThere => "cancelled",
        Error::Lost => "interrupted",
        Error::Newer | Error::Suite(_) => "version",
        Error::BothInAccount => "both",
        Error::NeitherInAccount => "neither",
        Error::Self_ => "self",
        Error::AddressChanged => "address-changed",
        Error::NotMember | Error::NoKey => "not-ready",
        Error::Full => "busy",
        Error::Name => "name",
        _ => "failed",
    }
}

/// So that they can be read aloud
pub(super) fn spaced(digits: &str) -> String {
    match digits.split_at_checked(3) {
        Some((first, rest)) if !rest.is_empty() => format!("{first} {rest}"),
        _ => digits.to_owned(),
    }
}

fn me<'a>(log: &'a Option<Log>, keys: &'a DeviceKeys, info: &'a Info) -> Me<'a> {
    match log {
        Some(log) if log.is_member(keys) => Me::Member { log, keys },
        _ => Me::New { keys, info },
    }
}

fn header(purpose: &str, way: &str) -> Header {
    let mut header = Header::new(None, PAIR);
    header.args.insert("purpose".into(), purpose.into());
    header.args.insert("way".into(), way.into());
    header
}

fn purpose_word(purpose: Purpose) -> &'static str {
    match purpose {
        Purpose::Device => "device",
        Purpose::Person => "person",
    }
}

fn purpose(word: &str) -> Option<Purpose> {
    match word {
        "device" => Some(Purpose::Device),
        "person" | CHILD | HELP => Some(Purpose::Person),
        _ => None,
    }
}

impl Invite {
    fn new(purpose: Purpose, way: &'static str) -> Self {
        Self {
            purpose,
            child: None,
            help: None,
            is_managing: false,
            way,
            invitation: None,
            ticket: None,
            text: String::new(),
            code: String::new(),
            number: None,
            digits: String::new(),
            name: String::new(),
            state: State::Waiting,
            error: String::new(),
            until: clock::steady() + LONGEST,
            pairing: None,
            stream: None,
            met_at: None,
            relay: None,
            groups: Vec::new(),
            is_shared: false,
            person: None,
            is_ours: true,
            apps: BTreeSet::new(),
            is_left: false,
            is_founding: false,
            needs_answer: false,
            is_confirmed: false,
            allows: Vec::new(),
            signing: None,
            over: None,
        }
    }

    /// Both sides have to mean the same, so it is also what they say to each other.
    fn word(&self) -> &'static str {
        match (&self.child, &self.help) {
            (Some(_), _) => CHILD,
            (None, Some(_)) => HELP,
            (None, None) => purpose_word(self.purpose),
        }
    }

    pub fn is_for_help(&self) -> bool {
        self.help.is_some()
    }

    /// Whoever helps has entered the code.
    fn is_giving_help(&self) -> bool {
        self.help.is_some() && self.ticket.is_some()
    }

    /// The name of the child that is set up here
    pub fn child_name(&self) -> Option<&str> {
        self.child.as_ref().map(|c| &*c.name)
    }

    /// Who is on the other side now
    pub fn peer(&self, streams: &BTreeMap<u64, Stream>) -> Option<TransportId> {
        Some(streams.get(&self.stream?)?.peer)
    }

    pub fn is_for_person(&self) -> bool {
        self.purpose == Purpose::Person
    }

    fn is_open(&self) -> bool {
        !matches!(self.state, State::Done | State::Failed)
    }

    /// This device is about to get into the account of the other side, or one that is made there.
    fn is_joining(&self) -> bool {
        let is_met = matches!(self.state, State::Name | State::Compare | State::Asks);
        is_met && !self.is_for_person() && !self.is_founding
    }

    /// Others nearby have to see us for it.
    pub fn is_shown(&self) -> bool {
        self.is_open()
            && (self.invitation.is_some() || self.signing.is_some() || self.way == "near")
    }

    /// `is_asked`: there is an alert of ours about it, so the app doesn't have to ask as well.
    pub fn props(&self, is_asked: bool) -> Vec<Prop> {
        let state = match self.state {
            State::Waiting => "waiting",
            State::Name => "name",
            State::Compare => "compare",
            State::Asks => "asks",
            State::Done => "done",
            State::Failed => "failed",
        };
        let left = self.until.saturating_sub(clock::steady()) / 1000;
        let mut props = vec![
            val("purpose", self.word()),
            val("way", self.way),
            val("state", state),
        ];
        let rest = [
            ("text", self.text.clone()),
            ("code", self.code.clone()),
            ("digits", self.digits.clone()),
            ("name", self.name.clone()),
            ("error", self.error.clone()),
        ];
        props.extend(
            rest.into_iter()
                .filter(|(_, v)| !v.is_empty())
                .map(|(k, v)| val(k, v)),
        );
        flag_if(
            &mut props,
            "found",
            self.state == State::Name && self.is_founding,
        );
        flag_if(&mut props, "asked", is_asked);
        let is_searching = self.ticket.is_some() && self.number.is_some() && self.stream.is_none();
        flag_if(
            &mut props,
            "searching",
            is_searching && self.state == State::Waiting,
        );
        let is_confirmed = self.is_confirmed && matches!(self.state, State::Compare | State::Asks);
        flag_if(&mut props, "confirmed", is_confirmed);
        if self.is_open() {
            props.push(val("until", (now() + left).to_string()));
        }
        props
    }
}

impl Service {
    // -- Beginning ---------------------------------------------------------------------------------------------

    fn add_invite(&mut self, mut invite: Invite) -> u64 {
        let number = self.number();
        if invite.is_ours {
            invite.apps.clone_from(&self.apps);
        }
        self.invites.insert(number, invite);
        self.dirty.shown = true;
        self.dirty.network = true;
        number
    }

    fn can_invite(&self) -> bool {
        self.invites.values().filter(|i| i.is_open()).count() < MOST
    }

    pub(super) fn respond_invite(&self, kind: &str, seq: u64, number: u64) {
        self.respond(kind, seq, &[val("invite", format!("i{number}"))]);
    }

    pub(super) fn meeting(&self) -> Meeting {
        Meeting {
            key: self.keys.transport.id(),
            device: self.me(),
            relay: self.here.relay.clone(),
            addresses: self.here.addresses.iter().take(8).copied().collect(),
        }
    }

    pub(super) fn invite(&mut self, seq: u64, props: &[Prop]) {
        // Guests aren't paired with.
        if get(props, "purpose") == Some("guest") {
            return self.invite_guest(seq, props);
        }
        let fail = |service: &Self, why| service.fail("invite", seq, why);
        // That has a request of its own.
        if get(props, "purpose") == Some(HELP) {
            return fail(self, "unhandled");
        }
        let Some(purpose) = get(props, "purpose").and_then(purpose) else {
            return fail(self, "unhandled");
        };
        if !self.is_ready() && purpose == Purpose::Person {
            return fail(self, "not-ready");
        }
        if get(props, "purpose") == Some(CHILD) && !self.can_set_up_child(props) {
            return fail(self, "not-allowed");
        }
        if !self.can_invite() {
            return fail(self, "busy");
        }
        let time = clock::steady();
        let mut invite = match get(props, "way").unwrap_or("text") {
            "near" => Invite::new(purpose, "near"),
            "compare" => return self.compare(seq, get(props, "person")),
            "code" => {
                let mut bytes = [0; 4];
                if getrandom::fill(&mut bytes).is_err() {
                    return fail(self, "failed");
                }
                let number = u32::from_le_bytes(bytes) % NUMBERS;
                return self.invite_with_code(seq, purpose, props, number);
            }
            "text" => {
                let mut invite = Invite::new(purpose, "text");
                match Invitation::text(purpose, self.meeting(), time) {
                    Ok(invitation) => {
                        invite.text = invitation.shown();
                        invite.until = invitation.until();
                        invite.invitation = Some(invitation);
                    }
                    Err(e) => return fail(self, word(&e)),
                }
                invite
            }
            _ => return fail(self, "wrong"),
        };
        self.fill_invite(&mut invite, props);
        let number = self.add_invite(invite);
        self.respond_invite("invite", seq, number);
    }

    fn fill_invite(&self, invite: &mut Invite, props: &[Prop]) {
        let known = self.people.notes.groups();
        let groups = get(props, "groups")
            .or_else(|| get(props, "group"))
            .unwrap_or_default();
        let groups = groups
            .split_whitespace()
            .filter(|g| known.iter().any(|k| k.id == **g));
        invite.groups = groups.map(str::to_owned).collect();
        invite.is_shared = has(props, "shared");
        if get(props, "purpose") == Some(CHILD) {
            invite.child = Some(Child {
                group: self.group_id(props),
                name: plain_name(get(props, "name").unwrap_or_default()),
            });
        }
        if get(props, "purpose") == Some(HELP) {
            invite.help = Some(Helping { seq: None });
        }
    }

    // -- Help ----------------------------------------------------------------------------------------------------

    /// A code for someone who can help here
    pub(super) fn help_with_code(&mut self, seq: u64) {
        // A new one takes the place of the old one.
        let old = self.invites.iter().filter(|(_, i)| i.is_for_help());
        let old: Vec<u64> = old
            .filter(|(_, i)| i.is_open() && !i.is_giving_help())
            .map(|(n, _)| *n)
            .collect();
        for number in old {
            self.cancel_invite(number);
        }
        let mut bytes = [0; 4];
        if !self.can_invite() || getrandom::fill(&mut bytes).is_err() {
            return self.fail("get-help", seq, "busy");
        }
        let props = [val("purpose", HELP)];
        let number = u32::from_le_bytes(bytes) % NUMBERS;
        self.invite_with_code(seq, Purpose::Person, &props, number);
    }

    pub(super) fn give_help(&mut self, seq: u64, props: &[Prop]) {
        if !self.is_ready() || self.kept.is_paused {
            return self.fail("give-help", seq, "not-ready");
        }
        let code = get(props, "code").unwrap_or_default();
        self.join_with(seq, &[val("purpose", HELP), val("code", code)]);
    }

    pub(super) fn has_open_help(&self) -> bool {
        let mut all = self.invites.values();
        all.any(|i| i.is_open() && i.is_for_help())
    }

    /// The program that has entered a code hears what came of it. All others get the `link-invite`.
    fn joined(&mut self, seq: u64, number: u64) {
        let help = self.invites.get_mut(&number).and_then(|i| i.help.as_mut());
        match help {
            Some(help) => help.seq = Some(seq),
            None => self.respond_invite("join", seq, number),
        }
    }

    fn take_helper(&mut self, number: u64, met: Met) -> Result<(), &'static str> {
        let (person, device) = (met.account, met.device);
        if self.is_blocked(&person) {
            return Err("denied");
        }
        let help = self.invites.get(&number).ok_or("failed")?;
        let is_giver = help.is_giving_help();
        if !self.is_contact(&person) {
            self.may_know(&person, &met.log.state().name)?;
            self.people
                .met(met, &[], clock::wall())
                .map_err(|e| word(&e))?;
            self.keep_helper(&person);
            self.look_at_recovered(&person);
            self.dirty.people.insert(person);
        }
        let key = self.peer_by_id(&device).ok_or("failed")?.transport;
        self.help_paired(person, (key, device), is_giver);
        self.people_changed();
        let seq = self
            .invites
            .get_mut(&number)
            .and_then(|i| i.help.as_mut()?.seq.take());
        if let Some(seq) = seq {
            self.respond("give-help", seq, &[]);
        }
        Ok(())
    }

    /// The server gives the number, so that nobody else has the same. Without one, others find it in the local network.
    fn invite_with_code(&mut self, seq: u64, purpose: Purpose, props: &[Prop], random: u32) {
        let mut invite = Invite::new(purpose, "code");
        self.fill_invite(&mut invite, props);
        let add = move |service: &mut Self, mut invite: Invite, number: u32| match Invitation::code(
            purpose,
            number,
            clock::steady(),
        ) {
            Ok(invitation) => {
                invite.code = invitation.shown();
                invite.until = invitation.until();
                invite.number = Some(number);
                invite.invitation = Some(invitation);
                if invite.is_for_help() {
                    let until = now() + invite.until.saturating_sub(clock::steady()) / 1000;
                    let props = [
                        val("code", invite.code.clone()),
                        val("until", until.to_string()),
                    ];
                    service.add_invite(invite);
                    return service.respond("get-help", seq, &props);
                }
                let number = service.add_invite(invite);
                service.respond_invite("invite", seq, number);
            }
            Err(e) => {
                let kind = if invite.is_for_help() {
                    "get-help"
                } else {
                    "invite"
                };
                service.fail(kind, seq, word(&e));
            }
        };
        if self.own_server().is_none() || !self.server.is_there {
            return add(self, invite, random);
        }
        let meeting = self.meeting().to_text();
        self.ask_own(Request::Meet { meeting }, move |service, answer| {
            let number = match answer {
                Ok(Reply::Number { number }) => number,
                _ => random,
            };
            add(service, invite, number);
        });
    }

    /// Compare the numbers with someone that we know already.
    fn compare(&mut self, seq: u64, person: Option<&str>) {
        let account = person.and_then(|p| p.rsplit(':').next()?.parse::<AccountId>().ok());
        let Some(account) = account.filter(|a| self.people.log(a).is_some()) else {
            return self.fail("invite", seq, "unknown");
        };
        let is_theirs = |key: &TransportId| self.who_is(key).is_some_and(|w| w.person == account);
        let line = self.lines.iter().find(|(key, _)| is_theirs(key));
        let Some((to, binding)) = line.map(|(key, line)| (*key, line.binding)) else {
            return self.fail("invite", seq, "offline");
        };
        let mut invite = Invite::new(Purpose::Person, "compare");
        invite.person = Some(account);
        let number = self.add_invite(invite);
        let (stream, held) = self.outside.net.talk(to, binding, header("person", "near"));
        self.pair_stream(number, stream, to, held);
        self.respond_invite("invite", seq, number);
    }

    fn pair_stream(&mut self, invite: u64, stream: u64, peer: TransportId, held: crate::net::Held) {
        let what = super::streams::What::Pair(invite);
        self.streams
            .insert(stream, super::streams::Stream { peer, held, what });
        if let Some(invite) = self.invites.get_mut(&invite) {
            invite.stream = Some(stream);
        }
    }

    // -- Joining -------------------------------------------------------------------------------------------------

    pub(super) fn join(&mut self, seq: u64, props: &[Prop]) {
        let wanted = get(props, "purpose");
        let typed = get(props, "text")
            .or_else(|| get(props, "code"))
            .unwrap_or_default()
            .trim();
        match (wanted, passes::is_pass(typed)) {
            (None | Some("guest"), true) => return self.use_pass(seq, typed),
            (Some("guest"), false) => return self.fail("join", seq, "wrong"),
            // Someone wants something else than what they have scanned.
            (Some(_), true) => return self.fail("join", seq, "wrong-purpose"),
            _ => {}
        }
        if wanted != Some(CHILD) {
            return self.join_with(seq, props);
        }
        if self.is_ready() {
            return self.fail("join", seq, "both");
        }
        // A child is a person with an account of their own, so it has to be there first. It goes away again if nothing comes of this.
        let (name, props) = (self.own_name(), props.to_vec());
        self.make_account(&name, move |service, result| match result {
            Ok(()) => {
                service.kept.raising = Some(Raising::default());
                service.dirty.kept = true;
                service.join_with(seq, &props);
            }
            Err(why) => service.fail("join", seq, why),
        });
    }

    fn join_with(&mut self, seq: u64, props: &[Prop]) {
        let is_help = get(props, "purpose") == Some(HELP);
        let kind = if is_help { "give-help" } else { "join" };
        let fail = |service: &Self, why| service.fail(kind, seq, why);
        if !self.can_invite() {
            return fail(self, "busy");
        }
        let wanted = get(props, "purpose").and_then(purpose);
        if let Some(address) = get(props, "address").filter(|_| get(props, "code").is_none()) {
            return self.request_person(seq, address.to_owned());
        }
        if let Some(near) = get(props, "device") {
            let near = near.rsplit(':').next().unwrap_or_default();
            let found = self.nearby.iter().find(|(key, _)| near_id(key) == near);
            let Some((key, about)) = found.map(|(k, n)| (*k, n.name.clone())) else {
                return fail(self, "unknown");
            };
            let Some(purpose) = wanted else {
                return fail(self, "wrong-purpose");
            };
            let mut invite = Invite::new(purpose, "near");
            invite.name = about;
            self.fill_invite(&mut invite, props);
            let number = self.add_invite(invite);
            self.dial(number, key, None, "near");
            return self.joined(seq, number);
        }
        let typed = get(props, "text")
            .or_else(|| get(props, "code"))
            .unwrap_or_default()
            .trim()
            .to_owned();
        let origin = match get(props, "origin") {
            Some("scanned") => Origin::Scanned,
            Some("typed") => Origin::Typed,
            // Whoever doesn't say has to do without adding a device.
            Some(_) => Origin::Link,
            None if has(props, "link") => Origin::Link,
            None => Origin::Typed,
        };
        let found = byo_link::pairing::purpose_of(&typed);
        let Some(purpose) = wanted.or(found) else {
            return fail(self, "wrong");
        };
        let ticket = match Ticket::parse(&typed, purpose, origin) {
            Ok(ticket) => ticket,
            Err(e) => return fail(self, word(&e)),
        };
        let mut invite = Invite::new(purpose, "text");
        self.fill_invite(&mut invite, props);
        if let Some(meeting) = ticket.meeting().cloned() {
            invite.relay = meeting.relay.clone();
            invite.ticket = Some(ticket);
            let number = self.add_invite(invite);
            self.joined(seq, number);
            return self.meet(number, &meeting, "text");
        }
        let Some(code) = ticket.number() else {
            return fail(self, "wrong");
        };
        invite.way = "code";
        invite.ticket = Some(ticket);
        let number = self.add_invite(invite);
        self.joined(seq, number);
        let near = self
            .nearby
            .iter()
            .find(|(_, n)| n.codes.contains(&code))
            .map(|(k, _)| *k);
        if let Some(key) = near {
            return self.dial(number, key, None, "code");
        }
        let given = get(props, "server")
            .or_else(|| get(props, "address"))
            .and_then(|a| host(a.rsplit('@').next().unwrap_or_default()));
        match (given, self.own_server()) {
            (Some(host), _) => {
                let web = self.outside.web.clone();
                self.work(move || {
                    let server = find_server(&*web, &host).map(|s| address_of(&s));
                    move |service: &mut Self| match server {
                        Ok(Some(server)) => service.look_up(number, server, code),
                        // It may still appear in the local network, see `near`.
                        Ok(None) | Err(_) => {
                            if let Some(invite) = service.invites.get_mut(&number) {
                                invite.number = Some(code);
                            }
                        }
                    }
                });
            }
            (None, Some(server)) => self.look_up(number, server, code),
            // It may still appear in the local network, see `near`.
            (None, None) => {
                if let Some(invite) = self.invites.get_mut(&number) {
                    invite.number = Some(code);
                }
            }
        }
    }

    fn look_up(&mut self, invite: u64, server: api::Address, number: u32) {
        let relay = server.relay.clone();
        self.ask_server(
            server,
            Request::Meeting { number },
            move |service, answer| {
                let Ok(Reply::Meeting { meeting }) = &answer else {
                    let why = match trouble(&answer) {
                        "unknown" => "wrong",
                        why => why,
                    };
                    return service.fail_invite(invite, why);
                };
                let Ok(mut meeting) = Meeting::parse(meeting) else {
                    return service.fail_invite(invite, "wrong");
                };
                meeting.relay = meeting.relay.or(relay);
                if let Some(invite) = service.invites.get_mut(&invite) {
                    invite.relay.clone_from(&meeting.relay);
                }
                service.dirty.network = true;
                service.meet(invite, &meeting, "code");
            },
        );
    }

    fn meet(&mut self, invite: u64, meeting: &Meeting, way: &str) {
        let places = Places {
            relay: meeting.relay.clone(),
            addresses: meeting.addresses.clone(),
        };
        self.dial(invite, meeting.key, Some(places), way);
    }

    fn dial(&mut self, number: u64, to: TransportId, places: Option<Places>, way: &str) {
        let Some(invite) = self.invites.get(&number) else {
            return;
        };
        if to == self.keys.transport.id() {
            return self.fail_invite(number, "self");
        }
        let mut header = header(invite.word(), way);
        // It says which one, but doesn't prove that we know the rest.
        if let Some(number) = invite.ticket.as_ref().and_then(Ticket::number) {
            header.args.insert(NUMBER.into(), number.into());
        }
        let mut places = places.unwrap_or_default();
        if let Some(near) = self.nearby.get(&to) {
            places
                .addresses
                .splice(0..0, near.addresses.iter().copied());
        }
        if let Some(invite) = self.invites.get_mut(&number) {
            invite.met_at = Some((to, places.clone()));
        }
        // The endpoint has to be there before it can connect.
        self.set_up();
        let (stream, held) = self.outside.net.pair(to, places, header);
        self.pair_stream(number, stream, to, held);
    }

    // -- What is nearby --------------------------------------------------------------------------------------------

    pub(super) fn near_text(&self) -> String {
        // The newest is the one that someone looks at. An older one can be from an app that has ended since.
        let shown = self.invites.values().rev();
        let shown = shown.filter(|i| i.invitation.is_some() && i.is_open());
        let mut codes = shown.filter_map(|i| i.number).take(MOST_CODES);
        let mut near = Near {
            n: self.own_name(),
            k: self.outside.info.kind.clone(),
            c: codes.next(),
            o: codes.collect(),
            r: self.receiving.is_some(),
        };
        // It has to fit into one string of DNS.
        while serde_json::to_string(&near).is_ok_and(|t| t.len() > 240) {
            near.n.pop();
        }
        serde_json::to_string(&near).unwrap_or_default()
    }

    pub(super) fn near(
        &mut self,
        peer: TransportId,
        addresses: Vec<SocketAddr>,
        about: Option<&str>,
    ) {
        if self.nearby.len() >= MOST_NEARBY && !self.nearby.contains_key(&peer) {
            return;
        }
        let about = about.and_then(|a| serde_json::from_str::<Near>(a).ok());
        let nearby = match about {
            Some(about) => Nearby {
                addresses,
                name: plain_name(&about.n),
                kind: about
                    .k
                    .chars()
                    .filter(char::is_ascii_lowercase)
                    .take(20)
                    .collect(),
                codes: about
                    .c
                    .into_iter()
                    .chain(about.o)
                    .take(MOST_CODES)
                    .collect(),
                is_receiving: about.r,
            },
            None => Nearby {
                addresses,
                name: String::new(),
                kind: String::new(),
                codes: Vec::new(),
                is_receiving: false,
            },
        };
        let codes = nearby.codes.clone();
        self.nearby.insert(peer, nearby);
        self.dirty.shown = true;
        if self.device(&peer).is_some() {
            self.dirty.network = true;
        }
        // Someone has typed its code.
        let waits = |i: &Invite| {
            i.is_open()
                && i.ticket.is_some()
                && i.stream.is_none()
                && i.number.is_some_and(|n| codes.contains(&n))
        };
        let waiting = self.invites.iter().find(|(_, i)| waits(i)).map(|(n, _)| *n);
        if let Some(number) = waiting {
            self.dial(number, peer, None, "code");
        }
    }

    // -- What others begin -------------------------------------------------------------------------------------------

    /// Someone wants to pair with us. Whether that fits something that is open here
    pub(super) fn pair_with(
        &mut self,
        stream: u64,
        key: &TransportId,
        header: &Header,
    ) -> Result<u64, Error> {
        let peer = self.strangers.get(key).cloned().or_else(|| self.peer(key));
        let peer: Peer = peer.ok_or(Error::Unexpected)?;
        let word = |name: &str| {
            header
                .args
                .get(name)
                .and_then(|v| v.as_str())
                .unwrap_or_default()
        };
        let is_child = word("purpose") == CHILD;
        let is_help = word("purpose") == HELP;
        let purpose = purpose(word("purpose")).ok_or(Error::WrongPurpose)?;
        let is_that = |i: &Invite| {
            i.purpose == purpose && i.child.is_some() == is_child && i.is_for_help() == is_help
        };
        let way = word("way");
        let time = clock::steady();
        let me = me(&self.log, &self.keys, &self.outside.info);
        if way == "near" {
            let is_free =
                |i: &Invite| i.is_open() && i.pairing.is_none() && i.stream.is_none() && is_that(i);
            let open = self
                .invites
                .iter_mut()
                .find(|(_, i)| is_free(i) && (i.way == "near" || i.signing.is_some()));
            if let Some((number, invite)) = open {
                invite.pairing = Some(Pairing::near_answer(purpose, me, &peer, time)?);
                invite.stream = Some(stream);
                return Ok(*number);
            }
            // Someone has to have opened the window for a device. A person can also come while others can see us, or if we
            // know each other already.
            let others = self
                .invites
                .values()
                .filter(|i| !i.is_ours && i.is_open())
                .count();
            let is_known = self.device(key).is_some();
            let is_fine = purpose == Purpose::Person
                && !is_child
                && !is_help
                && (self.visible.is_some() || is_known)
                && others < MOST_FROM_OTHERS;
            if !is_fine {
                return Err(Error::Cancelled);
            }
            let mut invite = Invite::new(purpose, "near");
            invite.is_ours = false;
            invite.stream = Some(stream);
            invite.pairing = Some(Pairing::near_answer(purpose, me, &peer, time)?);
            return Ok(self.add_invite(invite));
        }
        // Older versions don't say it. Then, it is the newest, as that is the one that someone looks at.
        let number = header.args.get(NUMBER).and_then(Value::as_u64);
        let fits = |i: &Invite| {
            i.is_open()
                && number.is_none_or(|n| i.number.map(u64::from) == Some(n))
                && is_that(i)
                && i.way == way
                && i.pairing.as_ref().is_none_or(Pairing::is_over)
                && i.invitation.is_some()
        };
        let (number, invite) = self
            .invites
            .iter_mut()
            .rev()
            .find(|(_, i)| fits(i))
            .ok_or(Error::Expired)?;
        let invitation = invite.invitation.as_ref().ok_or(Error::Expired)?;
        invite.pairing = Some(Pairing::shown(invitation, me, &peer, time)?);
        invite.stream = Some(stream);
        Ok(*number)
    }

    /// The server says that a new device has signed in with our password. We ask the people here whether that is them.
    pub(super) fn approve_there(&mut self, meeting: &str) {
        let is_busy = self.invites.values().any(|i| !i.is_ours && i.is_open());
        let Some(meeting) = Meeting::parse(meeting)
            .ok()
            .filter(|_| !is_busy && self.is_ready())
        else {
            return;
        };
        let mut invite = Invite::new(Purpose::Device, "near");
        invite.is_ours = false;
        invite.relay.clone_from(&meeting.relay);
        let number = self.add_invite(invite);
        self.meet(number, &meeting, "near");
    }

    // -- Going on ---------------------------------------------------------------------------------------------------------

    /// The other side has taken the stream that we have opened.
    pub(super) fn pair_started(&mut self, number: u64, key: &TransportId) {
        let peer = self.strangers.get(key).cloned().or_else(|| self.peer(key));
        let (Some(peer), Some(invite)) = (peer, self.invites.get_mut(&number)) else {
            return self.fail_invite(number, "failed");
        };
        let me = me(&self.log, &self.keys, &self.outside.info);
        let time = clock::steady();
        let begun = match &invite.ticket {
            Some(ticket) => Pairing::join(ticket, me, &peer, time),
            None => Pairing::near(invite.purpose, me, &peer, time),
        };
        match begun {
            Ok((pairing, outputs)) => {
                invite.pairing = Some(pairing);
                self.outputs(number, outputs);
            }
            Err(e) => self.fail_invite(number, word(&e)),
        }
    }

    fn with_pairing(&mut self, number: u64, f: impl FnOnce(&mut Pairing, u64) -> Vec<Output>) {
        let pairing = self
            .invites
            .get_mut(&number)
            .and_then(|i| i.pairing.as_mut());
        if let Some(pairing) = pairing {
            let outputs = f(pairing, clock::steady());
            self.outputs(number, outputs);
        }
    }

    pub(super) fn pair_said(&mut self, number: u64, data: &[u8]) {
        self.with_pairing(number, |pairing, time| pairing.message(data, time));
    }

    pub(super) fn pair_ended(&mut self, number: u64, why: Option<&Refusal>) {
        let Some(invite) = self.invites.get_mut(&number).filter(|i| i.is_open()) else {
            return;
        };
        invite.stream = None;
        if invite.pairing.is_some() {
            return self.with_pairing(number, |pairing, _| pairing.lost());
        }
        let why = match why {
            Some(Refusal::Other(word)) => match &**word {
                "expired" => "expired",
                "cancelled" => "cancelled",
                "wrong-purpose" => "wrong-purpose",
                "used" => "used",
                "void" => "void",
                _ => "failed",
            },
            Some(Refusal::Offline | Refusal::Asleep) | None => "offline",
            Some(Refusal::Busy) => "busy",
            Some(_) => "denied",
        };
        self.fail_invite(number, why);
    }

    fn outputs(&mut self, number: u64, outputs: Vec<Output>) {
        for output in outputs {
            match output {
                Output::Send(data) => {
                    if let Some(stream) = self.invites.get(&number).and_then(|i| i.stream) {
                        self.send(stream, data);
                    }
                }
                Output::Ask(question) => {
                    let Some(invite) = self.invites.get_mut(&number) else {
                        return;
                    };
                    invite.name = plain_name(&question.name);
                    invite.digits = question.digits.unwrap_or_default();
                    invite.state = match invite.digits.is_empty() {
                        true => State::Asks,
                        false => State::Compare,
                    };
                    // A new device of our own is only for people here to allow. So is what others have begun.
                    let is_giving = invite.is_giving_help() && invite.digits.is_empty();
                    let is_sensitive = question.joins || !invite.is_ours;
                    invite.needs_answer = is_sensitive || invite.is_for_person();
                    let answer = invite.signing.as_mut().and_then(|s| s.seq.take());
                    let digits = invite.digits.clone();
                    if let Some(seq) = answer {
                        let props = [val("digits", digits), val("invite", format!("i{number}"))];
                        self.respond("sign-in", seq, &props);
                    }
                    if is_sensitive {
                        self.end_remote_hands();
                    }
                    if is_giving {
                        // Entering the code was the answer.
                        self.confirm_invite(number);
                        continue;
                    }
                    self.ask_about_invite(number);
                }
                Output::Neither(question) => {
                    // The account may have come while both were introducing themselves.
                    if self.is_ready() {
                        match question.joins {
                            true => self.found(number),
                            false => self.cancel_invite(number),
                        }
                        continue;
                    }
                    let Some(invite) = self.invites.get_mut(&number) else {
                        return;
                    };
                    invite.name = plain_name(&question.name);
                    invite.is_founding = question.joins;
                    invite.state = State::Name;
                    invite.until = invite.until.max(clock::steady() + NAMING);
                }
                Output::Add(certificate) => {
                    let is_shared = self.invites.get(&number).is_some_and(|i| i.is_shared);
                    let Some(log) = &mut self.log else {
                        return self.fail_invite(number, "not-ready");
                    };
                    if let Err(e) = log.add(&self.keys, &certificate, is_shared) {
                        return self.fail_invite(number, word(&e));
                    }
                    self.kept.confirmed.confirm(certificate.device());
                    self.dirty.kept = true;
                    self.log_changed();
                    let log = self.log.clone();
                    if let Some(log) = log {
                        self.with_pairing(number, |pairing, time| pairing.added(&log, time));
                    }
                }
                Output::Done(outcome) => {
                    if let Err(why) = self.paired(number, outcome) {
                        return self.fail_invite(number, why);
                    }
                    if let Some(invite) = self.invites.get_mut(&number) {
                        invite.state = State::Done;
                        invite.over = Some(Instant::now());
                    }
                    self.end_questions(|a| matches!(a, About::Pair(n) if *n == number));
                }
                Output::Failed(e) => self.fail_invite(number, word(&e)),
            }
        }
        self.dirty.shown = true;
        self.dirty.network = true;
    }

    /// There is an account now, so the pairing that has waited for it goes on.
    fn found(&mut self, number: u64) {
        if let Some(log) = self.log.clone() {
            self.with_pairing(number, |pairing, time| pairing.founded(&log, time));
        }
    }

    /// Someone here makes an account of their own instead of waiting for that of the other side.
    pub(super) fn stop_joining(&mut self) {
        let joining: Vec<u64> = self
            .invites
            .iter()
            .filter(|(_, i)| i.is_joining())
            .map(|(n, _)| *n)
            .collect();
        for number in joining {
            self.cancel_invite(number);
        }
    }

    /// An app has ended, maybe in a crash. A code that nobody sees any more isn't good for anything. What is under way goes on.
    pub(super) fn leave_invites(&mut self) {
        let apps = &self.apps;
        let mut unseen = Vec::new();
        for (number, invite) in &mut self.invites {
            if invite.apps.is_empty() || !invite.is_open() || invite.is_for_help() {
                continue;
            }
            invite.apps.retain(|a| apps.contains(a));
            if invite.apps.is_empty() {
                invite.is_left = true;
                if invite.stream.is_none() && invite.signing.is_none() {
                    unseen.push(*number);
                }
            }
        }
        for number in unseen {
            self.cancel_invite(number);
        }
    }

    /// The app asks about what someone has begun there. Everything else, and what is left if the app ends, is up to us.
    fn ask_about_invite(&mut self, number: u64) {
        let Some(invite) = self.invites.get(&number) else {
            return;
        };
        let is_waiting = matches!(invite.state, State::Compare | State::Asks)
            && invite.needs_answer
            && !invite.is_confirmed;
        let is_in_app =
            invite.is_ours && !invite.is_left && !invite.is_for_help() && self.is_app_open();
        if is_waiting && !is_in_app && !self.is_asked_about(number) {
            // Whoever has more rights here from afar can't let someone else in.
            if invite.is_for_help() && self.manage.elevations.iter().next().is_some() {
                self.end_remote_hands();
            }
            self.ask(About::Pair(number));
            self.dirty.shown = true;
        }
    }

    pub(super) fn is_asked_about(&self, number: u64) -> bool {
        self.questions
            .values()
            .any(|q| matches!(q.about, About::Pair(n) if n == number))
    }

    fn paired(&mut self, number: u64, outcome: Outcome) -> Result<(), &'static str> {
        if let Some((key, places)) = self.invites.get(&number).and_then(|i| i.met_at.clone()) {
            let Places { relay, addresses } = places;
            // We were connected with it there just now, so what we knew from before is older.
            let found = self.kept.places.entry(key).or_default();
            found.relay = relay.or(found.relay.take());
            if !addresses.is_empty() {
                found.addresses = addresses;
            }
            self.dirty.kept = true;
        }
        let invite = self.invites.get(&number);
        let allows = invite.map(|i| i.allows.clone()).unwrap_or_default();
        match outcome {
            Outcome::Added(device) => self.allow_with_setup(&device, &allows),
            Outcome::SignedIn(log) => {
                let key = invite.and_then(|i| i.peer(&self.streams));
                // Both have agreed that this is one's own device, so all that are there now are fine, too.
                self.kept.confirmed.first(&log, &self.keys.id());
                self.kept.back = None;
                self.dirty.kept = true;
                self.set_new_log(log);
                let device = key.and_then(|k| self.device(&k)).map(|d| d.id);
                if let Some(device) = device {
                    self.allow_with_setup(&device, &allows);
                }
            }
            Outcome::Person(met) if self.invites.get(&number).is_some_and(Invite::is_for_help) => {
                self.take_helper(number, met)?;
            }
            Outcome::Person(met) => {
                let account = met.account;
                let invite = self.invites.get(&number);
                if invite.and_then(|i| i.person).is_some_and(|p| p != account) {
                    return Err("mismatch");
                }
                // Adults may have to agree first. Then, both have to do this again.
                self.may_know(&account, &met.log.state().name)?;
                let invite = self.invites.get(&number);
                let groups = invite.map(|i| i.groups.clone()).unwrap_or_default();
                let groups: Vec<&str> = groups.iter().map(String::as_str).collect();
                let is_verified = met.verified;
                // Someone who only helped before is more than that now.
                self.dirty.kept |= self.kept.helpers.remove(&account);
                self.people
                    .met(met, &groups, clock::wall())
                    .map_err(|e| word(&e))?;
                if is_verified {
                    self.kept.recovered.remove(&account);
                    self.people.confirmed(&account, clock::wall());
                }
                self.look_at_recovered(&account);
                self.dirty.people.insert(account);
                let child = self.invites.get(&number).and_then(|i| i.child.clone());
                if let Some(child) = &child {
                    self.name_child(&account, &child.name);
                }
                self.people_changed();
                match child {
                    Some(Child {
                        group: Some(group), ..
                    }) => {
                        self.invite_child(&group, &account)?;
                        if self.invites.get(&number).is_some_and(|i| i.is_managing) {
                            self.want_to_manage(&account);
                        }
                    }
                    Some(_) => self.wait_for_family(&account),
                    None => {}
                }
            }
        }
        Ok(())
    }

    /// This device is in another account than before, or in one for the first time.
    pub(super) fn set_new_log(&mut self, log: Log) {
        self.log = Some(log);
        self.back.end_asking();
        self.server_changed();
        self.log_changed();
        let waiting = self.invites.iter().filter(|(_, i)| i.state == State::Name);
        for (number, is_founding) in waiting
            .map(|(n, i)| (*n, i.is_founding))
            .collect::<Vec<_>>()
        {
            match is_founding {
                true => self.found(number),
                // It would come into another account than the one that it is in now.
                false => self.cancel_invite(number),
            }
        }
    }

    pub(super) fn fail_invite(&mut self, number: u64, why: &str) {
        let Some(invite) = self.invites.get_mut(&number).filter(|i| i.is_open()) else {
            return;
        };
        // A guess that was wrong isn't the end of the code, until there were too many of them.
        let time = clock::steady();
        let can_go_on = invite.invitation.as_ref().is_some_and(|i| i.is_open(time));
        invite.pairing = None;
        invite.is_founding = false;
        invite.needs_answer = false;
        invite.is_confirmed = false;
        invite.allows.clear();
        invite.digits.clear();
        if let Some(stream) = invite.stream.take() {
            self.streams.remove(&stream);
        }
        let mut answer = None;
        let helping = invite.help.as_mut().and_then(|h| h.seq.take());
        if can_go_on && why != "cancelled" {
            invite.state = State::Waiting;
        } else {
            invite.state = State::Failed;
            why.clone_into(&mut invite.error);
            invite.over = Some(Instant::now());
            answer = invite.signing.as_mut().and_then(|s| s.seq.take());
        }
        if let Some(seq) = answer {
            self.fail("sign-in", seq, why);
        }
        if let Some(seq) = helping {
            self.fail("give-help", seq, why);
        }
        self.end_questions(|a| matches!(a, About::Pair(n) if *n == number));
        self.dirty.shown = true;
        self.dirty.network = true;
    }

    /// Someone has said here that it is right.
    pub(super) fn confirm_invite(&mut self, number: u64) {
        if let Some(invite) = self
            .invites
            .get_mut(&number)
            .filter(|i| matches!(i.state, State::Compare | State::Asks))
        {
            invite.is_confirmed = true;
            self.dirty.shown = true;
        }
        self.with_pairing(number, |pairing, time| pairing.confirm(time));
    }

    pub(super) fn cancel_invite(&mut self, number: u64) {
        if let Some(invitation) = self
            .invites
            .get(&number)
            .and_then(|i| i.invitation.as_ref())
        {
            invitation.cancel();
        }
        self.with_pairing(number, |pairing, _| pairing.cancel());
        self.fail_invite(number, "cancelled");
    }

    fn invite_named(&self, props: &[Prop]) -> Option<u64> {
        let id = get(props, "invite")?.rsplit(':').next()?;
        let number = id.strip_prefix('i')?.parse().ok()?;
        self.invites.contains_key(&number).then_some(number)
    }

    pub(super) fn confirm_named(&mut self, props: &[Prop]) -> Result<(), &'static str> {
        let number = self.invite_named(props).ok_or("unknown")?;
        let allows = allowed_with_setup(props)?;
        let is_asked = self.is_asked_about(number);
        if let Some(invite) = self.invites.get_mut(&number) {
            if !allows.is_empty() {
                if invite.is_for_person() || invite.is_shared {
                    return Err("wrong");
                }
                // Only together with a yes that counts
                if is_asked || !matches!(invite.state, State::Compare | State::Asks) {
                    return Err("not-allowed");
                }
            }
            invite.allows = allows;
            invite.is_managing = has(props, "manage") && get(props, "manage") != Some("false");
        }
        // If we ask by ourselves, only the answer to that counts.
        if !is_asked {
            self.confirm_invite(number);
        }
        Ok(())
    }

    pub(super) fn cancel_named(&mut self, props: &[Prop]) -> Result<(), &'static str> {
        if self.cancel_pass(props) {
            return Ok(());
        }
        let number = self.invite_named(props).ok_or("unknown")?;
        self.cancel_invite(number);
        Ok(())
    }

    /// Whether a child is still being set up here
    pub(super) fn has_open_child(&self) -> bool {
        self.invites
            .values()
            .any(|i| i.is_open() && i.child.is_some())
    }

    pub(super) fn tick_invites(&mut self) {
        let time = clock::steady();
        for number in self.invites.keys().copied().collect::<Vec<_>>() {
            self.with_pairing_tick(number, time);
            self.tick_signing(number);
            self.ask_about_invite(number);
            let Some(invite) = self.invites.get(&number) else {
                continue;
            };
            if invite.over.is_some_and(|o| o.elapsed() > AFTER) {
                self.invites.remove(&number);
                self.dirty.shown = true;
                self.dirty.network = true;
            } else if invite.is_open() && invite.until <= time {
                if let Some(invitation) = &invite.invitation {
                    invitation.cancel();
                }
                self.fail_invite(number, "expired");
            }
        }
    }

    fn with_pairing_tick(&mut self, number: u64, time: u64) {
        let pairing = self.invites.get_mut(&number).filter(|i| i.is_open());
        if let Some(pairing) = pairing.and_then(|i| i.pairing.as_mut()) {
            let outputs = pairing.tick(time);
            if !outputs.is_empty() {
                self.outputs(number, outputs);
            }
        }
    }

    // -- Signing in with a password -------------------------------------------------------------------------------------------

    /// The password is stretched. Tell the devices of the account where we are.
    pub(super) fn wait_for_approval(
        &mut self,
        seq: u64,
        server: api::Address,
        name: String,
        sign_in: Zeroizing<Vec<u8>>,
    ) {
        // Only the newest one counts.
        let old: Vec<u64> = self
            .invites
            .iter()
            .filter(|(_, i)| i.signing.is_some())
            .map(|(n, _)| *n)
            .collect();
        for number in old {
            self.cancel_invite(number);
        }
        let mut invite = Invite::new(Purpose::Device, "near");
        invite.relay.clone_from(&server.relay);
        invite.signing = Some(Signing {
            seq: Some(seq),
            since: Instant::now(),
            request: Some((server, name, sign_in)),
        });
        self.add_invite(invite);
    }

    fn tick_signing(&mut self, number: u64) {
        let meeting = self.meeting();
        let Some(signing) = self
            .invites
            .get_mut(&number)
            .and_then(|i| i.signing.as_mut())
        else {
            return;
        };
        let passed = signing.since.elapsed();
        if passed > DIGITS
            && let Some(seq) = signing.seq.take()
        {
            // They are in the `link-invite` as soon as another device is there.
            let props = [
                byo_kit::out::flag("waiting"),
                val("invite", format!("i{number}")),
            ];
            return self.respond("sign-in", seq, &props);
        }
        if meeting.relay.is_none() && passed < RELAY {
            return;
        }
        let Some((server, name, sign_in)) = signing.request.take() else {
            return;
        };
        let request = Request::Approve {
            name,
            sign_in: sign_in.to_vec(),
            meeting: meeting.to_text(),
        };
        self.ask_server(server, request, move |service, answer| {
            if !matches!(answer, Ok(Reply::Sent)) {
                service.fail_invite(number, trouble(&answer));
            }
        });
    }
}

pub(super) fn near_id(key: &TransportId) -> String {
    format!("near-{key}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_in_two_parts() {
        assert_eq!(spaced("123456"), "123 456");
        assert_eq!(spaced(""), "");
        assert_eq!(spaced("12"), "12");
    }

    #[test]
    fn purposes() {
        for one in [Purpose::Device, Purpose::Person] {
            assert!(purpose(purpose_word(one)) == Some(one));
        }
        assert!(purpose(CHILD) == Some(Purpose::Person));
        assert!(purpose(HELP) == Some(Purpose::Person));
        assert!(purpose("guest").is_none());
    }
}

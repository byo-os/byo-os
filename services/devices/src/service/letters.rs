//! Our server, and what comes in the mailbox there. The server says who has sent something, but it could lie, so whatever
//! matters is also signed.

use std::time::{Duration, Instant};

use byo_kit::tr;
use byo_kit::uri;
use byo_kit::web::{Fetch, Request as Page};
use byo_link::account::{Log, Server, Sync, is_relay, url_of};
use byo_link::group;
use byo_link::pairing::{self, read_answer, read_request};
use byo_link::people::PersonState;
use byo_link::prekeys::PreKeys;
use byo_link::{AccountId, DeviceId, TransportId, keys};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{PAUSES, Service, now, pair};
use crate::clock;
use crate::net::api::text;
use crate::net::api::{self, Reply, Request, Trouble, refusals};

/// How long the server holds our question for new messages
const WAIT: u32 = 200;
/// With fewer one-time keys, there are new ones.
const FEW_KEYS: u32 = 20;
const MOST_GUESTS: usize = 500;
const AGENT: &str = "BYO/OS Devices";
const MOST_ASKED: usize = 100;
const MOST_BEFORE: usize = 50;
/// How many people that we don't know can wait for an answer
const MOST_REQUESTS: usize = 50;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Letter {
    /// Someone wants to connect, or has answered that. Both are those of `byo_link::pairing`.
    Request(#[serde(with = "text")] Vec<u8>),
    Answer(#[serde(with = "text")] Vec<u8>),
    /// For someone who is trusted, from a device that wants to get back in, and what goes back
    Recover(#[serde(with = "text")] Vec<u8>),
    Recovered(#[serde(with = "text")] Vec<u8>),
    /// For someone who is trusted, from a device of the account
    Piece(#[serde(with = "text")] Vec<u8>),
    /// Someone who is trusted is about to help a device with this name.
    Helped {
        device: String,
    },
    /// That wasn't us.
    Refuse,
    /// The server has something new about our account.
    News,
    Rejoin(#[serde(with = "text")] Vec<u8>),
    /// For a device of ours that is lost, or was found
    Lost(#[serde(with = "text")] Vec<u8>),
    /// The same as in [`super::talk::Say`]
    Reading(#[serde(with = "text")] Vec<u8>),
    NoReading(#[serde(with = "text")] Vec<u8>),
    /// For one that was removed: what of our log says so
    Removed(Sync),
    /// An invitation to a group, or the end of being in it, for one that wasn't there
    Group(group::Sync),
    /// For a program there, sealed for a key that is used once
    Post {
        service: String,
        #[serde(with = "text")]
        data: Vec<u8>,
    },
}

/// What a post is sealed for, so that nobody can give it to another program
fn purpose(service: &str) -> String {
    format!("byo-post:{service}")
}

/// Where an address leads
pub(super) struct Found {
    pub account: AccountId,
    pub server: Server,
}

/// The name of a server as people write it, without anything else in it
pub(super) fn host(text: &str) -> Option<String> {
    let text = text
        .trim()
        .trim_start_matches("https://")
        .trim_end_matches('/');
    let text = text.to_ascii_lowercase();
    let is_fine = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':');
    let is_host = (1..=253).contains(&text.len()) && text.bytes().all(is_fine);
    (is_host && !text.starts_with(['.', '-'])).then_some(text)
}

pub(super) fn split_address(address: &str) -> Option<(String, String)> {
    let (name, at) = address.trim().split_once('@')?;
    let name = name.to_ascii_lowercase();
    let is_fine = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_');
    let is_name = (1..=64).contains(&name.len()) && name.bytes().all(is_fine);
    Some((name, host(at)?)).filter(|_| is_name)
}

fn get(web: &dyn Fetch, url: &str) -> Result<Vec<u8>, &'static str> {
    let mut page = Page::new(url, AGENT);
    page.largest = 64 << 10;
    page.time = Duration::from_secs(20);
    match web.get(&page) {
        Ok(reply) if reply.status == 200 => Ok(reply.body),
        Ok(reply) if reply.status == 404 => Err("unknown"),
        Ok(_) => Err("offline"),
        Err(_) => Err("offline"),
    }
}

/// Ask a website whether there is a server. This waits.
pub(super) fn find_server(web: &dyn Fetch, host: &str) -> Result<Server, &'static str> {
    ask_about(web, host).map(|(server, _)| server)
}

/// The same, and whether new accounts need an invitation there
pub(super) fn ask_about(web: &dyn Fetch, host: &str) -> Result<(Server, bool), &'static str> {
    let body = get(web, &format!("{}{}", url_of(host), api::ABOUT))?;
    let about: api::About = serde_json::from_slice(&body).map_err(|_| "no-server")?;
    let is_fine = is_relay(&about.relay) && about.relay.len() <= 300;
    let server = Server {
        host: host.to_owned(),
        relay: Some(about.relay).filter(|_| is_fine),
        key: Some(about.key),
    };
    Ok((server, about.is_invited))
}

/// Ask with WebFinger who has an address. This waits.
pub(super) fn find_address(web: &dyn Fetch, address: &str) -> Result<Found, &'static str> {
    let (name, at) = split_address(address).ok_or("wrong")?;
    let resource = uri::encode_part(&format!("acct:{name}@{at}"));
    let url = format!("{}/.well-known/webfinger?resource={resource}", url_of(&at));
    let body = get(web, &url)?;
    let answer: Value = serde_json::from_slice(&body).map_err(|_| "unknown")?;
    let links = answer
        .get("links")
        .and_then(Value::as_array)
        .ok_or("unknown")?;
    let is_ours = |l: &&Value| l.get("rel").and_then(Value::as_str) == Some(api::REL);
    let link = links.iter().find(is_ours).ok_or("unknown")?;
    let account = link
        .get("properties")
        .and_then(|p| p.get(api::REL))
        .and_then(Value::as_str);
    let account = account.and_then(|a| a.parse().ok()).ok_or("unknown")?;
    // The server can have another name than what is in addresses.
    let there = link.get("href").and_then(Value::as_str);
    let there = there
        .and_then(|h| h.strip_prefix("https://"))
        .and_then(|h| h.split('/').next());
    let there = there.and_then(host).unwrap_or(at);
    Ok(Found {
        account,
        server: find_server(web, &there)?,
    })
}

pub(super) fn address_of(server: &Server) -> Option<api::Address> {
    Some(api::Address {
        key: server.key?,
        relay: Some(server.relay.clone()?),
        addresses: Vec::new(),
    })
}

/// The word for programs, for what a server has refused
pub(super) fn word(why: &str) -> &'static str {
    match why {
        refusals::DENIED => "refused",
        refusals::TAKEN => "taken",
        refusals::LIMIT => "busy",
        refusals::FULL => "full",
        refusals::INVITATION => "invitation",
        refusals::WRONG => "wrong-password",
        refusals::NO_EMAIL => "no-password",
        refusals::UNKNOWN => "unknown",
        _ => "failed",
    }
}

pub(super) fn trouble(answer: &Result<Reply, Trouble>) -> &'static str {
    match answer {
        Ok(Reply::Refused { why }) => word(why),
        Ok(_) | Err(Trouble::Broken) => "version",
        Err(Trouble::Unreachable) => "offline",
    }
}

impl Service {
    pub(super) fn own_server(&self) -> Option<api::Address> {
        let log = self.log.as_ref().filter(|_| self.is_ready())?;
        log.state().servers.iter().find_map(address_of)
    }

    pub(super) fn ask_own(
        &mut self,
        request: Request,
        then: impl FnOnce(&mut Service, Result<Reply, Trouble>) + Send + 'static,
    ) {
        if let Some(server) = self.own_server().filter(|_| !self.kept.is_paused) {
            self.ask_server(server, request, then);
        }
    }

    // -- Keeping it up to date -------------------------------------------------------------------------------------

    /// It has to have our log before it does anything for us.
    pub(super) fn push_log(&mut self) {
        let Some(log) = self.log.as_ref().filter(|_| self.is_ready()) else {
            return;
        };
        let heads = log.heads();
        if self.server.has.as_ref() == Some(&heads) {
            return;
        }
        let request = Request::Put {
            log: log.to_bytes(),
            ticket: self.kept.ticket.clone(),
        };
        self.ask_own(request, move |service, answer| {
            service.server.is_denied = matches!(answer, Ok(Reply::Refused { .. }));
            service.server.is_uninvited =
                matches!(&answer, Ok(Reply::Refused { why }) if why == refusals::INVITATION);
            service.dirty.shown = true;
            match answer {
                Ok(Reply::Done) => {
                    let is_first = service.server.has.replace(heads).is_none();
                    if !std::mem::take(&mut service.kept.ticket).is_empty() {
                        service.dirty.kept = true;
                    }
                    if is_first {
                        service.server_ready();
                    }
                    for device in service.own_devices() {
                        service.post(&device, &Letter::News);
                    }
                    // Those from before someone got back in only look there if they are told.
                    let before = service.returning();
                    if let Some(server) = service.own_server() {
                        for (device, _) in before.into_iter().take(MOST_BEFORE) {
                            service.post_at(server.clone(), device, &Letter::News);
                        }
                    }
                }
                Ok(Reply::Refused { why }) => {
                    tracing::warn!("the server refuses our account: {why}")
                }
                _ => {}
            }
        });
    }

    /// Once after each start
    fn server_ready(&mut self) {
        self.fetch_log();
        self.set_guests();
        self.refill_prekeys(false);
        self.give_server_piece();
        // Nobody finds the address otherwise.
        let has_helpers = !self.kept.holding.is_empty() || !self.kept.ways.people.is_empty();
        if !self.kept.ways.name.is_empty() {
            self.claim_name(|_, _| {}, 0);
        } else if has_helpers {
            self.have_address();
        }
    }

    pub(super) fn fetch_log(&mut self) {
        let Some(account) = self.account() else {
            return;
        };
        self.ask_own(Request::Log { account }, move |service, answer| {
            let Ok(Reply::Log { log }) = answer else {
                return;
            };
            match Log::read(&account, &log) {
                Ok(theirs) => service.merge_own(|own| take_all(own, &theirs)),
                Err(e) => tracing::warn!("the server has something else than our account: {e}"),
            }
        });
    }

    /// Those that may use its relay to reach us, and get our one-time keys
    pub(super) fn set_guests(&mut self) {
        let devices = self.logs().flat_map(|l| l.state().devices.values());
        let devices = devices
            .map(|d| d.transport)
            .chain(self.devices_of_members());
        let guests: std::collections::BTreeSet<TransportId> = devices.collect();
        let guests: Vec<TransportId> = guests.into_iter().take(MOST_GUESTS).collect();
        if self.server.has.is_none() || self.server.guests == guests {
            return;
        }
        self.server.guests.clone_from(&guests);
        self.ask_own(Request::Guests { keys: guests }, |service, answer| {
            if !matches!(answer, Ok(Reply::Done)) {
                service.server.guests.clear();
            }
        });
    }

    pub(super) fn refill_prekeys(&mut self, is_needed: bool) {
        if self.own_server().is_none() {
            return;
        }
        let time = now();
        let set = match is_needed {
            true => self.prekeys.renew(&self.keys, time).map(Some),
            false => self.prekeys.refill(&self.keys, time),
        };
        match set {
            Ok(Some(set)) => {
                // Nobody should get one whose secret isn't on the disk.
                self.dirty.prekeys = true;
                self.save();
                let set = set.to_bytes();
                self.ask_own(Request::Keys { set }, |_, _| {});
            }
            Ok(None) => {}
            Err(e) => tracing::error!("there are no new keys for messages: {e}"),
        }
    }

    pub(super) fn tick_server(&mut self) {
        let is_time = self.server.again.is_none_or(|a| a <= Instant::now());
        if self.server.is_asking || !is_time || self.kept.is_paused {
            return;
        }
        if self.own_server().is_none() {
            return;
        }
        if self.server.has.is_none() {
            self.push_log();
        }
        self.server.is_asking = true;
        let knows = self.server.recovering.as_ref().map(|r| r.until);
        let had_account = self.server.has.is_some();
        self.ask_own(
            Request::Fetch { wait: WAIT, knows },
            move |service, answer| {
                service.server.is_asking = false;
                let was_there = service.server.failures == 0 && service.server.is_there;
                match answer {
                    Ok(Reply::Messages {
                        messages,
                        recovering,
                        keys,
                        patience,
                    }) => {
                        service.server.failures = 0;
                        service.server.again = None;
                        service.server.is_there = true;
                        service.take_letters(messages);
                        service.recovering_there(recovering);
                        // Before it has our account, it knows nothing about it, and that doesn't mean that it is an old one.
                        if patience.is_some() || had_account {
                            service.take_patience(patience);
                        }
                        if service.server.has.is_some() && keys.is_none_or(|k| k < FEW_KEYS) {
                            service.refill_prekeys(true);
                        }
                    }
                    other => {
                        let pause = PAUSES[service.server.failures.min(PAUSES.len() - 1)];
                        service.server.failures += 1;
                        service.server.again = Some(Instant::now() + Duration::from_secs(pause));
                        service.server.is_there = false;
                        // It may have been set up anew.
                        if matches!(other, Ok(Reply::Refused { .. })) {
                            service.server.has = None;
                        }
                    }
                }
                if was_there != service.server.is_there {
                    service.dirty.shown = true;
                }
            },
        );
    }

    pub(super) fn server_changed(&mut self) {
        self.server = super::ServerState::default();
        self.kept.patience = None;
        self.dirty.network = true;
        self.dirty.shown = true;
    }

    // -- Sending -------------------------------------------------------------------------------------------------------

    /// All other devices in our account
    pub(super) fn own_devices(&self) -> Vec<TransportId> {
        let me = self.me();
        let log = self.log.as_ref();
        let all = log.map(|l| l.state().devices.values().filter(|d| d.id != me));
        all.map(|a| a.map(|d| d.transport).collect())
            .unwrap_or_default()
    }

    /// The server where someone can be reached
    fn server_for(&self, device: &TransportId) -> Option<api::Address> {
        let mut logs = self.log.iter().chain(self.logs());
        if let Some(log) = logs.find(|l| l.state().by_transport(device).is_some()) {
            return log.state().servers.iter().find_map(address_of);
        }
        // A member of a group has told us.
        let place = self.kept.places.get(device)?.server.clone()?;
        Some(api::Address {
            key: place.key,
            relay: place.relay,
            addresses: Vec::new(),
        })
    }

    /// Put something into the mailbox of a device that we know.
    pub(super) fn post(&mut self, to: &TransportId, letter: &Letter) {
        if let Some(server) = self.server_for(to) {
            self.post_at(server, *to, letter);
        }
    }

    pub(super) fn post_at(&mut self, server: api::Address, to: TransportId, letter: &Letter) {
        let Ok(data) = serde_json::to_vec(letter) else {
            return;
        };
        self.leave_at(server, to, data, 5);
    }

    /// Without some of these, whoever waits for them would wait forever, so it is tried again if the server couldn't be reached.
    fn leave_at(&mut self, server: api::Address, to: TransportId, data: Vec<u8>, tries: u32) {
        let request = Request::Send {
            to,
            data: data.clone(),
        };
        self.ask_server(
            server.clone(),
            request,
            move |service, answer| match answer {
                Ok(Reply::Done) => {}
                Err(_) if tries > 0 => service.work(move || {
                    std::thread::sleep(Duration::from_secs(2));
                    move |service: &mut Self| service.leave_at(server, to, data, tries - 1)
                }),
                _ => tracing::info!(
                    "a message couldn't be left at a server: {}",
                    trouble(&answer)
                ),
            },
        );
    }

    /// For a program here: something for a program there, directly or through the mailbox.
    pub(super) fn post_for(&mut self, seq: u64, device: &str, service: String, data: Vec<u8>) {
        const LONGEST: usize = 700 << 10;
        let Some(to) = self.key_of(device) else {
            return self.fail("post", seq, "unknown");
        };
        if !super::streams::is_service(&service) || data.len() > LONGEST {
            return self.fail("post", seq, "too-large");
        }
        if self.who_is(&to).is_some_and(|w| self.is_lost(&w.device)) {
            return self.fail("post", seq, super::lost::LOST);
        }
        if self.lines.get(&to).is_some_and(|l| l.talk.is_some()) {
            self.say(&to, &super::talk::Say::Post { service, data });
            return self.respond("post", seq, &[]);
        }
        let Some(server) = self.server_for(&to) else {
            return self.fail("post", seq, "offline");
        };
        let Some(sign) = self.peer(&to).map(|p| p.sign) else {
            return self.fail("post", seq, "unknown");
        };
        let there = server.clone();
        self.ask_server(server, Request::Key { of: to }, move |own, answer| {
            let Ok(Reply::Key { set }) = answer else {
                return own.fail("post", seq, trouble(&answer));
            };
            // The server can't give us a key of its own, as they are signed.
            let set = PreKeys::read(&set).and_then(|s| s.verify(&sign, now()));
            let sealed = set.and_then(|mut s| s.seal(&own.keys, &purpose(&service), &data));
            let Ok(data) = sealed else {
                return own.fail("post", seq, "failed");
            };
            let Ok(data) = serde_json::to_vec(&Letter::Post { service, data }) else {
                return own.fail("post", seq, "failed");
            };
            own.ask_server(
                there,
                Request::Send { to, data },
                move |own, answer| match answer {
                    Ok(Reply::Done) => own.respond("post", seq, &[]),
                    other => own.fail("post", seq, trouble(&other)),
                },
            );
        });
    }

    // -- What has come ---------------------------------------------------------------------------------------------------

    fn take_letters(&mut self, messages: Vec<api::Message>) {
        if messages.is_empty() {
            return;
        }
        let server = self.own_server().map(|s| s.key);
        let numbers = messages.iter().map(|m| m.number).collect();
        for message in messages {
            if Some(message.from) == server {
                if let Ok(waiting) = serde_json::from_slice::<api::Waiting>(&message.data) {
                    self.approve_there(&waiting.meeting);
                }
                if let Ok(changed) = serde_json::from_slice(&message.data) {
                    self.patience_changed(&changed);
                }
                continue;
            }
            match serde_json::from_slice(&message.data) {
                Ok(letter) => self.take_letter(&message.from, letter),
                Err(e) => tracing::info!("a message makes no sense: {e}"),
            }
        }
        // They are only gone there once they are safe here.
        self.save();
        self.ask_own(Request::Drop { messages: numbers }, |_, _| {});
    }

    fn take_letter(&mut self, from: &TransportId, letter: Letter) {
        match letter {
            Letter::Request(sealed) => self.take_request(&sealed),
            Letter::Answer(sealed) => self.take_answer(&sealed),
            Letter::Recover(message) => self.recovery_wanted(from, &message),
            Letter::Recovered(message) => self.help_came(from, &message),
            Letter::Piece(sealed) => {
                let person = self
                    .who_is(from)
                    .filter(|w| !w.own && self.is_contact(&w.person))
                    .map(|w| w.person);
                if let Some(person) = person {
                    self.take_piece(&person, &sealed);
                }
            }
            Letter::Helped { device } => {
                let person = self.who_is(from).filter(|w| !w.own).map(|w| w.person);
                if person.is_some_and(|p| self.kept.ways.people.contains_key(&p)) {
                    self.recovery_given(from, &byo_link::plain_name(&device));
                }
            }
            Letter::Refuse => self.recovery_refused(from),
            Letter::News => self.fetch_log(),
            Letter::Rejoin(sealed) => self.wants_return(from, &sealed),
            Letter::Lost(sealed) => self.take_lost(&sealed),
            Letter::Reading(sealed) => self.reading_begun(&sealed),
            Letter::NoReading(sealed) => self.reading_refused(&sealed),
            // All of it is signed, so it doesn't matter who has sent it.
            Letter::Group(sync) => {
                let may_begin = self
                    .who_is(from)
                    .is_some_and(|w| !w.own && self.is_contact(&w.person));
                self.take_group(from, &sync, false, may_begin);
            }
            Letter::Removed(sync) => self.merge_own(|log| sync.take(log).is_ok_and(|r| r.new > 0)),
            Letter::Post { service, data } => self.open_post(&service, &data),
        }
    }

    fn open_post(&mut self, service: &str, sealed: &[u8]) {
        if !super::streams::is_service(service) {
            return;
        }
        let me = self.me();
        let opened = self.prekeys.open(&me, &purpose(service), sealed);
        self.dirty.prekeys = true;
        let opened = match opened {
            Ok(opened) => opened,
            Err(e) => return tracing::info!("a message can't be opened: {e}"),
        };
        let from: DeviceId = opened.claims();
        let Some((sign, key)) = self.peer_by_id(&from).map(|p| (p.sign, p.transport)) else {
            return;
        };
        let (Ok(data), Some(who)) = (opened.verify(&sign), self.who_is(&key)) else {
            return;
        };
        self.take_post(&who, service, &data);
    }

    // -- Connecting by address ----------------------------------------------------------------------------------------------

    /// Someone here has typed the address of a person.
    pub(super) fn request_person(&mut self, seq: u64, address: String) {
        if self.log.is_none() || !self.is_ready() {
            return self.fail("join", seq, "not-ready");
        }
        if self.kept.asked.len() >= MOST_ASKED {
            return self.fail("join", seq, "busy");
        }
        let web = self.outside.web.clone();
        self.work(move || {
            let found = find_address(&*web, &address);
            move |service: &mut Self| match found {
                Ok(found) => service.request_found(seq, address, found),
                Err(error) => service.fail("join", seq, error),
            }
        });
    }

    fn request_found(&mut self, seq: u64, address: String, found: Found) {
        if self.is_own(&found.account) {
            return self.fail("join", seq, "wrong");
        }
        if self.people.check_address(&address, &found.account).is_err() {
            return self.fail("join", seq, "address-changed");
        }
        let Some(server) = address_of(&found.server) else {
            return self.fail("join", seq, "no-server");
        };
        let account = found.account;
        let shown = address.split('@').next().unwrap_or_default().to_owned();
        if let Err(why) = self.may_know(&account, &shown) {
            return self.fail("join", seq, why);
        }
        let there = server.clone();
        self.ask_server(server, Request::Log { account }, move |service, answer| {
            let log = match answer {
                Ok(Reply::Log { log }) => Log::read(&account, &log).ok(),
                ref other => return service.fail("join", seq, trouble(other)),
            };
            let (Some(theirs), Some(own)) = (log, &service.log) else {
                return service.fail("join", seq, "unknown");
            };
            let Ok((asked, letters)) = pairing::request(&service.keys, own, &theirs) else {
                return service.fail("join", seq, "failed");
            };
            let devices = theirs.state().devices.clone();
            if let Err(e) = service.people.ask(theirs, &address, clock::wall()) {
                return service.fail("join", seq, pair::word(&e));
            }
            service.kept.asked.push(asked);
            service.dirty.kept = true;
            service.dirty.people.insert(account);
            for (device, sealed) in letters {
                if let Some(device) = devices.get(&device) {
                    let letter = Letter::Request(sealed);
                    service.post_at(there.clone(), device.transport, &letter);
                }
            }
            service.people_changed();
            service.respond(
                "join",
                seq,
                &[byo_kit::out::val("person", account.to_string())],
            );
        });
    }

    fn take_request(&mut self, sealed: &[u8]) {
        let Some(own) = &self.log else {
            return;
        };
        let request = match read_request(&self.keys, own, sealed) {
            Ok(request) => request,
            Err(e) => return tracing::info!("a request can't be read: {e}"),
        };
        let persons = self.people.notes.persons();
        let known = persons.iter().find(|p| p.account == request.account);
        let waiting = persons
            .iter()
            .filter(|p| p.state == PersonState::Asks)
            .count();
        let is_blocked = known.is_some_and(|p| p.state == PersonState::Blocked);
        // Those that are blocked hear nothing, not even that.
        if is_blocked || (known.is_none() && waiting >= MOST_REQUESTS) {
            return;
        }
        let account = request.account;
        let state = match self.people.asks(&request, clock::wall()) {
            Ok(state) => state,
            Err(e) => return tracing::info!("a request can't be kept: {e}"),
        };
        self.look_at_recovered(&account);
        self.dirty.people.insert(account);
        self.people_changed();
        if state == PersonState::Accepted {
            return self.accept_person(&account, true).unwrap_or_default();
        }
        let name = byo_link::plain_name(&request.name);
        self.notify_about(
            &super::questions::settings_of("person", &account),
            &tr!("“{name}” wants to connect with you", name),
            tr!("Accept or decline the request."),
        );
    }

    /// Tell them whether we want that. The request itself isn't needed for it: who it was from is in the notes.
    pub(super) fn accept_person(
        &mut self,
        account: &AccountId,
        is_accepted: bool,
    ) -> Result<(), &'static str> {
        let theirs = self.people.log(account).cloned().ok_or("unknown")?;
        if is_accepted && !self.is_contact(account) {
            let name = self.name_of_person(account).unwrap_or_default();
            self.may_know(account, &name)?;
        }
        if is_accepted {
            self.people
                .accept(account, clock::wall())
                .map_err(|e| pair::word(&e))?;
        }
        let own = self.log.as_ref().ok_or("not-ready")?;
        let text = if is_accepted { b"yes" } else { b"no " };
        let mut letters = Vec::new();
        for device in theirs.state().devices.values() {
            // The IDs of accounts are in it, so nobody can use it for someone else.
            let purpose = format!("byo-answer:{}:{account}", own.account());
            if let Ok(sealed) = keys::seal(&self.keys, &device.box_key, &purpose, text) {
                letters.push((device.transport, sealed));
            }
        }
        for (device, sealed) in letters {
            if let Some(server) = theirs.state().servers.iter().find_map(address_of) {
                self.post_at(server, device, &Letter::Answer(sealed));
            }
        }
        if !is_accepted {
            self.people.remove(account, clock::wall());
        }
        self.people_changed();
        Ok(())
    }

    fn take_answer(&mut self, sealed: &[u8]) {
        let Some(own) = self.account() else {
            return;
        };
        for asked in self.kept.asked.clone() {
            let Some(theirs) = self.people.log(&asked.account).cloned() else {
                continue;
            };
            // That of `byo_link`, if somebody else has written it
            let is_yes = read_answer(&self.keys, &asked, &theirs, sealed)
                .ok()
                .or_else(|| {
                    let purpose = format!("byo-answer:{}:{own}", asked.account);
                    let opened = keys::open(&self.keys.box_key, &purpose, sealed).ok()?;
                    let device = theirs.state().devices.get(&opened.claims())?.sign.clone();
                    Some(opened.verify(&device).ok()? == b"yes")
                });
            let Some(is_yes) = is_yes else {
                continue;
            };
            self.kept.asked.retain(|a| a.account != asked.account);
            self.dirty.kept = true;
            let time = clock::wall();
            let name = self
                .people
                .notes
                .person(&asked.account)
                .map(|p| p.name)
                .unwrap_or_default();
            match is_yes {
                true => {
                    if let Err(e) = self.people.accept(&asked.account, time) {
                        tracing::warn!("{name} can't be added: {e}");
                    }
                    self.look_at_recovered(&asked.account);
                    self.notify_about(
                        &super::questions::settings_of("person", &asked.account),
                        &tr!("You’re now connected with “{name}”", name),
                        "",
                    );
                }
                false => self.people.remove(&asked.account, time),
            }
            return self.people_changed();
        }
    }

    /// Those devices are nothing new.
    pub(super) fn look_at_recovered(&mut self, account: &AccountId) {
        let Some(log) = self.people.log(account) else {
            return;
        };
        let all: Vec<_> = log.eras().into_iter().map(|e| e.device.id).collect();
        self.kept.looked_at.extend(all);
        self.dirty.kept = true;
    }
}

/// Everything that the other one has. Whether there was anything new
pub(super) fn take_all(own: &mut Log, theirs: &Log) -> bool {
    let new = theirs.since(&own.heads());
    own.insert_all(new.iter().map(Vec::as_slice)).new > 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_kit::web::{Reply as Answer, Trouble};

    #[test]
    fn addresses() {
        assert_eq!(
            host(" https://Example.org/ ").as_deref(),
            Some("example.org")
        );
        for wrong in ["", "a b", "a/b", "-a", "a@b", "a?b"] {
            assert_eq!(host(wrong), None, "{wrong}");
        }
        let both = split_address("Ana@example.org").unwrap();
        assert_eq!(both, ("ana".into(), "example.org".into()));
        assert_eq!(split_address("ana"), None);
        assert_eq!(split_address("a&b@example.org"), None);
    }

    struct Web(Vec<(&'static str, String)>);

    impl Fetch for Web {
        fn get(&self, page: &Page) -> Result<Answer, Trouble> {
            let found = self.0.iter().find(|(url, _)| page.url.starts_with(url));
            let (_, body) = found.ok_or(Trouble::Offline)?;
            Ok(Answer::of(200, &[], body.as_bytes()))
        }
    }

    #[test]
    fn whom_an_address_leads_to() {
        let (account, key) = (AccountId([1; 32]), TransportId([2; 32]));
        let finger = serde_json::json!({
            "subject": "acct:ana@example.org",
            "links": [{ "rel": api::REL, "href": "https://devices.example.org/", "properties": { api::REL: account.to_string() } }],
        });
        let about = api::About {
            key,
            relay: "https://devices.example.org/".into(),
            is_invited: false,
        };
        let web = Web(vec![
            (
                "https://example.org/.well-known/webfinger?",
                finger.to_string(),
            ),
            (
                "https://devices.example.org/.well-known/",
                serde_json::to_string(&about).unwrap(),
            ),
        ]);
        let found = find_address(&web, "ana@example.org").unwrap();
        assert_eq!(found.account, account);
        assert_eq!(found.server.host, "devices.example.org");
        assert_eq!(address_of(&found.server).unwrap().key, key);
        assert_eq!(
            find_address(&web, "ana@elsewhere.org").err(),
            Some("offline")
        );
    }
}

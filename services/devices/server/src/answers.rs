//! What the server answers to whom. Whoever asks is only known by the key of the connection.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::{IpAddr, Ipv6Addr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use byo_drops::store::{Limits, Refusal, Store as Drops, Wish};
use byo_link::account::{Log, What};
use byo_link::keys::DeviceKeys;
use byo_link::password::Stretching;
use byo_link::pieces::Piece;
use byo_link::prekeys::PreKeys;
use byo_link::{AccountId, OpHash, TransportId, recover};
use tokio::sync::Notify;

use crate::api::{self, PatienceChanged, Recovering, Reply, Request, Waiting, refusals};
use crate::email;
use crate::settings::{Accounts, Settings};
use crate::store::{Asked, Code, Password, Store};

/// How long a number is good for, and how often it can be used
const MEETING: Duration = Duration::from_secs(300);
const LOOKS: u32 = 3;
const MEETINGS: usize = 5_000;
const LONGEST_MEETING: usize = 4 << 10;
/// How many bytes of messages there are in one answer
const FETCHED: usize = 8 << 20;
/// What one device can do in a minute, where questions about others count more
const PACE: u32 = 300;
const NUMBERS: u32 = 30;
/// How many one-time keys of one device another one gets in an hour
const KEYS: u32 = 30;
/// How many accounts can come in an hour, all together, and from one address
const NEW_ACCOUNTS: u32 = 500;
const ACCOUNTS_THERE: u32 = 10;
/// How many passwords and codes can be tried from one address in an hour
const SIGN_INS: u32 = 30;
/// How many wrong passwords there can be until one of the devices chooses a new one
const PASSWORDS: i64 = 10;
/// How long a code is good for, how many can be tried, and how many emails there are in an hour
const CODE: i64 = 15 * 60;
const CODES: i64 = 5;
const EMAILS: u32 = 5;
/// If one of the devices was there in this time, they can say no also to someone with the password.
const THERE: i64 = 30 * 86_400;
const DAY: i64 = 86_400;
/// Counters are forgotten if there are more.
const COUNTED: usize = 100_000;

struct Meeting {
    text: String,
    until: Instant,
    looks: u32,
}

/// How often something has happened since a moment
#[derive(Default)]
struct Counters(HashMap<(TransportId, [u8; 32]), (Instant, u32)>);

impl Counters {
    /// Whether it can happen once more
    fn count(
        &mut self,
        what: (TransportId, [u8; 32]),
        more: u32,
        most: u32,
        time: Duration,
        now: Instant,
    ) -> bool {
        if self.0.len() >= COUNTED {
            self.0
                .retain(|_, (since, _)| now.saturating_duration_since(*since) < time);
            // Someone has very many keys. Then nobody new gets in for a while.
            if self.0.len() >= COUNTED && !self.0.contains_key(&what) {
                return false;
            }
        }
        let (since, count) = self.0.entry(what).or_insert((now, 0));
        if now.saturating_duration_since(*since) >= time {
            (*since, *count) = (now, 0);
        }
        *count = count.saturating_add(more);
        *count <= most
    }
}

#[derive(Default)]
struct Memory {
    meetings: BTreeMap<u32, Meeting>,
    pace: Counters,
    keys: Counters,
    accounts: Counters,
    sign_ins: Counters,
    emails: Counters,
    /// Who waits for messages
    waiting: HashMap<TransportId, Arc<Notify>>,
}

pub struct Answers {
    store: Mutex<Store>,
    memory: Mutex<Memory>,
    keys: DeviceKeys,
    settings: Settings,
    send: Send,
    /// What people with a link can get
    drops: Option<Drops>,
}

/// No link is good for longer, in seconds.
const LONGEST_LINK: u64 = 30 * 86_400;

/// Sends a code to an address.
pub type Send = Box<dyn Fn(&str, &str) -> Result<(), String> + std::marker::Send + Sync>;

/// The address that someone comes from, as far as we know: not over the relay. Those with IPv6 have a whole network.
fn origin(ip: Option<IpAddr>) -> (TransportId, [u8; 32]) {
    let ip = match ip.map(|ip| ip.to_canonical()) {
        None => Ipv6Addr::UNSPECIFIED,
        Some(IpAddr::V4(ip)) => ip.to_ipv6_mapped(),
        Some(IpAddr::V6(ip)) => {
            let [a, b, c, d, ..] = ip.segments();
            Ipv6Addr::new(a, b, c, d, 0, 0, 0, 0)
        }
    };
    let mut key = [0; 32];
    key[..16].copy_from_slice(&ip.octets());
    (TransportId([0; 32]), key)
}

fn hash(sign_in: &[u8]) -> [u8; 32] {
    // It is made from the password with a lot of work already, so this only has to be one way.
    blake3::derive_key("byo-devices-server sign-in 1", sign_in)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn now() -> i64 {
    let time = SystemTime::now().duration_since(UNIX_EPOCH);
    time.map_or(0, |t| i64::try_from(t.as_secs()).unwrap_or(i64::MAX))
}

fn no(why: &str) -> Reply {
    Reply::Refused { why: why.into() }
}

type Done = Result<Reply, String>;

fn say(e: impl ToString) -> String {
    e.to_string()
}

/// Names for addresses: small letters, digits, and `.`, `-` and `_` between them
pub fn is_name(name: &str) -> bool {
    let is_fine = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    let inside = |b: u8| is_fine(b) || matches!(b, b'.' | b'-' | b'_');
    let ends = (name.bytes().next(), name.bytes().last());
    let is_reserved = matches!(
        name,
        "admin"
            | "administrator"
            | "root"
            | "postmaster"
            | "abuse"
            | "security"
            | "support"
            | "webmaster"
    );
    let is_whole = matches!(ends, (Some(a), Some(b)) if is_fine(a) && is_fine(b));
    (2..=40).contains(&name.len()) && is_whole && name.bytes().all(inside) && !is_reserved
}

impl Answers {
    pub fn new(store: Store, settings: Settings) -> Result<Self, String> {
        let mail = settings.mail.clone();
        let (folder, host): (PathBuf, _) = (settings.folder.clone(), settings.domain().to_owned());
        let is_trial = settings.is_plain;
        let send = move |to: &str, code: &str| match &mail {
            // Whoever tries it out reads that in the terminal.
            None if is_trial => {
                println!("Code for {to}: {code}");
                Ok(())
            }
            Some(mail) => email::send(mail, &folder, &host, to, code),
            None => Err("there are no settings for emails".into()),
        };
        Self::with(store, settings, Box::new(send))
    }

    /// With another way to send emails, for tests
    pub fn with(store: Store, settings: Settings, send: Send) -> Result<Self, String> {
        let keys = store.keys()?;
        Ok(Self {
            store: Mutex::new(store),
            memory: Mutex::default(),
            keys,
            settings,
            send,
            drops: None,
        })
    }

    /// Also keep files for people with a link, if the settings allow that.
    pub fn with_links(mut self) -> Result<Self, String> {
        if self.settings.links == 0 {
            return Ok(self);
        }
        let folder = self.settings.folder.join("links");
        let limits = Limits {
            bytes: self.settings.links,
            total: self.settings.all_links,
            longest: LONGEST_LINK,
        };
        let made = byo_kit::folders::keep_private(&folder)
            .and_then(|()| Drops::open(folder.clone(), limits));
        self.drops = Some(made.map_err(|e| format!("{} can’t be used: {e}.", folder.display()))?);
        Ok(self)
    }

    pub fn drops(&self) -> Option<&Drops> {
        self.drops.as_ref()
    }

    fn web_drop(&self, account: &AccountId, mut wish: Wish, now: i64) -> Reply {
        let Some(drops) = &self.drops else {
            return no(refusals::UNKNOWN);
        };
        if wish.ask {
            // Nobody knows how much will come, and one link shouldn't take all of the space.
            wish.bytes = wish.bytes.min(self.settings.links / 4);
        }
        match drops.create(&account.to_string(), &wish, now.try_into().unwrap_or(0)) {
            Ok((id, key)) => Reply::WebDrop {
                url: format!("{}/drop", self.settings.url()),
                id,
                key,
            },
            Err(Refusal::Full) => no(refusals::FULL),
            Err(_) => no(refusals::INVALID),
        }
    }

    pub fn keys(&self) -> &DeviceKeys {
        &self.keys
    }

    pub fn by_name(&self, name: &str) -> Option<AccountId> {
        let is_there = is_name(name);
        is_there.then(|| lock(&self.store).by_name(name).ok().flatten())?
    }

    /// Whether an account here has this device or knows it
    pub fn is_known(&self, key: &TransportId) -> bool {
        *key == self.keys.transport.id() || lock(&self.store).is_known(key).unwrap_or(false)
    }

    pub fn tidy(&self) {
        if let Err(e) = lock(&self.store).tidy(now()) {
            tracing::error!("old messages can't be removed: {e}");
        }
        if let Some(drops) = &self.drops {
            drops.tidy(now().try_into().unwrap_or(0));
        }
        let mut memory = lock(&self.memory);
        let time = Instant::now();
        memory.meetings.retain(|_, m| m.until > time);
        memory.waiting.retain(|_, w| Arc::strong_count(w) > 1);
    }

    /// Something that ends when there may be something new for a device
    pub fn news(&self, of: &TransportId) -> Arc<Notify> {
        lock(&self.memory).waiting.entry(*of).or_default().clone()
    }

    fn wake(&self, device: &TransportId) {
        if let Some(waiting) = lock(&self.memory).waiting.get(device) {
            waiting.notify_waiters();
        }
    }

    /// Everything but waiting. This can take a moment.
    pub fn answer(
        &self,
        from: &TransportId,
        ip: Option<IpAddr>,
        request: Request,
        now: i64,
    ) -> Reply {
        let cost = match &request {
            // Trying them all would take years.
            Request::Meeting { .. } | Request::Recover { .. } => PACE / NUMBERS,
            _ => 1,
        };
        let is_fine = {
            let mut memory = lock(&self.memory);
            let minute = Duration::from_secs(60);
            memory
                .pace
                .count((*from, [0; 32]), cost, PACE, minute, Instant::now())
        };
        if !is_fine {
            return no(refusals::LIMIT);
        }
        self.decide(from, ip, request, now).unwrap_or_else(|e| {
            tracing::error!("a question has no answer: {e}");
            no(refusals::INVALID)
        })
    }

    fn decide(&self, from: &TransportId, ip: Option<IpAddr>, request: Request, now: i64) -> Done {
        let own = lock(&self.store).account_of(from).map_err(say)?;
        let need = || own.ok_or(());
        Ok(match request {
            Request::Put { log, ticket } => return self.put(from, ip, &log, &ticket, now),
            Request::Log { account } => {
                let store = lock(&self.store);
                // One that is stolen has no business with what came after it.
                match store.was_removed(from, &account).map_err(say)? {
                    true => no(refusals::DENIED),
                    false => log(store.log(&account).map_err(say)?),
                }
            }
            Request::Recover { key } => {
                log(lock(&self.store).log_by_recovery(&key).map_err(say)?)
            }
            Request::Name { name } => match need() {
                Err(()) => no(refusals::DENIED),
                Ok(_) if !is_name(&name) => no(refusals::INVALID),
                Ok(account) => match lock(&self.store).set_name(&account, &name).map_err(say)? {
                    true => Reply::Done,
                    false => no(refusals::TAKEN),
                },
            },
            Request::Guests { keys } => match need() {
                Err(()) => no(refusals::DENIED),
                Ok(account) => {
                    lock(&self.store).set_guests(&account, &keys).map_err(say)?;
                    Reply::Done
                }
            },
            Request::Send { to, data } => return self.send(from, &to, &data, now),
            Request::Fetch { knows, .. } => {
                return self.fetch(from, own, knows, now).map(|(r, _)| r);
            }
            Request::Drop { messages } => {
                let messages = &messages[..messages.len().min(1000)];
                lock(&self.store).drop_mail(from, messages).map_err(say)?;
                Reply::Done
            }
            Request::Meet { meeting } => self.meet(meeting),
            Request::Meeting { number } => self.meeting(number),
            Request::Piece { sealed } => match need() {
                Err(()) => no(refusals::DENIED),
                Ok(_) if sealed.len() > api::PIECE => no(refusals::LIMIT),
                Ok(account) => {
                    let sealed = Some(&sealed[..]).filter(|s| !s.is_empty());
                    lock(&self.store).set_piece(&account, sealed).map_err(say)?;
                    Reply::Done
                }
            },
            Request::Box => Reply::Box {
                key: self.keys.box_key.public().as_bytes().to_vec(),
            },
            Request::Ask { account, message } => return self.ask(from, &account, &message, now),
            Request::WebDrop {
                ask,
                bytes,
                until,
                uses,
            } => match need() {
                Err(()) => no(refusals::DENIED),
                Ok(account) => {
                    let wish = Wish {
                        ask,
                        bytes,
                        until,
                        uses,
                    };
                    self.web_drop(&account, wish, now)
                }
            },
            Request::Refuse => match need() {
                Err(()) => no(refusals::DENIED),
                Ok(account) => {
                    lock(&self.store).refuse(&account, now).map_err(say)?;
                    self.wake_all(&account);
                    Reply::Done
                }
            },
            Request::Patience { days } => match need() {
                Err(()) => no(refusals::DENIED),
                Ok(_) if !api::WAITS.contains(&days) => no(refusals::INVALID),
                Ok(account) => return self.set_patience(from, &account, days, now),
            },
            Request::Delete => match need() {
                Err(()) => no(refusals::DENIED),
                Ok(account) => {
                    let mut store = lock(&self.store);
                    // Nobody loses the account because of someone else's device, or one that was stolen.
                    if store.devices_of(&account).map_err(say)? != [*from] {
                        return Ok(no(refusals::DENIED));
                    }
                    store.delete(&account, now).map_err(say)?;
                    Reply::Done
                }
            },
            Request::Keys { set } => {
                if own.is_none() {
                    return Ok(no(refusals::DENIED));
                }
                let is_fine = set.len() <= api::KEYS && PreKeys::read(&set).is_ok();
                if !is_fine {
                    return Ok(no(refusals::INVALID));
                }
                lock(&self.store).set_prekeys(from, &set).map_err(say)?;
                Reply::Done
            }
            Request::SetPassword {
                email,
                how,
                sign_in,
                sealed,
            } => match need() {
                Err(()) => no(refusals::DENIED),
                Ok(_) if self.settings.mail.is_none() && !self.settings.is_plain => {
                    no(refusals::NO_EMAIL)
                }
                Ok(account) => {
                    let is_real = serde_json::from_value::<Stretching>(how.clone()).is_ok();
                    let is_short = sealed.len() <= api::PIECE && sign_in.len() == 32;
                    if !is_real || !is_short || !email::is_address(&email) {
                        return Ok(no(refusals::INVALID));
                    }
                    let new = Password {
                        email,
                        how: how.to_string(),
                        hash: hash(&sign_in),
                        sealed,
                        tries: 0,
                    };
                    lock(&self.store)
                        .set_password(&account, Some(&new))
                        .map_err(say)?;
                    Reply::Done
                }
            },
            Request::ForgetPassword => match need() {
                Err(()) => no(refusals::DENIED),
                Ok(account) => {
                    lock(&self.store)
                        .set_password(&account, None)
                        .map_err(say)?;
                    Reply::Done
                }
            },
            Request::How { name } => return self.how(&name, now),
            Request::SignIn {
                name,
                sign_in,
                message,
            } => return self.sign_in(from, ip, &name, &sign_in, message, now),
            Request::Approve {
                name,
                sign_in,
                meeting,
            } => return self.approve(from, ip, &name, &sign_in, meeting, now),
            Request::Code { name, code } => return self.code(from, ip, &name, &code, now),
            Request::Key { of } => return self.key(from, own, &of),
        })
    }

    fn put(
        &self,
        from: &TransportId,
        ip: Option<IpAddr>,
        bytes: &[u8],
        ticket: &str,
        now: i64,
    ) -> Done {
        if bytes.len() > api::LOG {
            return Ok(no(refusals::LIMIT));
        }
        let Ok(new) = Log::from_bytes(bytes) else {
            return Ok(no(refusals::INVALID));
        };
        let account = new.account();
        let old = {
            let store = lock(&self.store);
            if store.is_gone(&account).map_err(say)? {
                return Ok(no(refusals::DENIED));
            }
            store.log(&account).map_err(say)?
        };
        let mut before = Vec::new();
        let is_new = old.is_none();
        let all = match old {
            None => new,
            Some(old) => {
                let mut old = Log::read(&account, &old).map_err(say)?;
                before.extend(old.state().devices.values().map(|d| (d.id, d.transport)));
                let more = new.since(&old.heads());
                old.insert_all(more.iter().map(Vec::as_slice));
                follow(&mut old);
                old
            }
        };
        // Those that were removed still have to be able to say so, but nobody else has a reason to come with this.
        let is_member = all.state().by_transport(from).is_some();
        let was_member = lock(&self.store).account_of(from).map_err(say)? == Some(account);
        if !is_member && !was_member {
            return Ok(no(refusals::DENIED));
        }
        if all.to_bytes().len() > api::LOG {
            return Ok(no(refusals::LIMIT));
        }
        if is_new {
            match self.settings.accounts {
                Accounts::Open => {}
                Accounts::Closed => return Ok(no(refusals::DENIED)),
                Accounts::Invited => {
                    if !lock(&self.store).use_ticket(ticket).map_err(say)? {
                        return Ok(no(refusals::INVITATION));
                    }
                }
            }
            let hour = Duration::from_secs(3600);
            let everyone = (TransportId([1; 32]), [0; 32]);
            let time = Instant::now();
            let accounts = &mut lock(&self.memory).accounts;
            // Those over the relay all count as one place, which would be too few.
            let is_fine = ip.is_none() || accounts.count(origin(ip), 1, ACCOUNTS_THERE, hour, time);
            if !is_fine || !accounts.count(everyone, 1, NEW_ACCOUNTS, hour, time) {
                return Ok(no(refusals::LIMIT));
            }
        }
        // Those from before someone got back in aren't removed. They need the log to rejoin.
        let removed = before
            .into_iter()
            .filter(|(device, _)| all.state().removed.contains(device));
        let removed: Vec<TransportId> = removed.map(|(_, key)| key).collect();
        lock(&self.store).put(&all, &removed, now).map_err(say)?;
        Ok(Reply::Done)
    }

    fn send(&self, from: &TransportId, to: &TransportId, data: &[u8], now: i64) -> Done {
        if data.is_empty() || data.len() > api::MESSAGE {
            return Ok(no(refusals::LIMIT));
        }
        {
            let store = lock(&self.store);
            // A new device that wants to get back in isn't in any account, but one of both sides has to be.
            let is_fine = store.account_of(from).map_err(say)?.is_some()
                || store.account_of(to).map_err(say)?.is_some();
            if !is_fine {
                return Ok(no(refusals::UNKNOWN));
            }
            if !store.send(from, to, data, now).map_err(say)? {
                return Ok(no(refusals::LIMIT));
            }
        }
        self.wake(to);
        Ok(Reply::Done)
    }

    /// What there is, and whether that is a reason to answer at once
    pub fn fetch(
        &self,
        from: &TransportId,
        own: Option<AccountId>,
        knows: Option<u64>,
        now: i64,
    ) -> Result<(Reply, bool), String> {
        let store = lock(&self.store);
        if let Some(own) = &own {
            store.seen(own, now).map_err(say)?;
        }
        let messages = store.fetch(from, FETCHED).map_err(say)?;
        let asking = match &own {
            Some(own) => store.asking(own).map_err(say)?,
            None => None,
        };
        let asking = asking.filter(|a| a.refused.is_none() && now < a.until);
        let recovering = asking.map(|a| Recovering {
            name: a.name,
            until: u64::try_from(a.until).unwrap_or(0),
        });
        let is_new = !messages.is_empty() || recovering.as_ref().map(|r| r.until) != knows;
        let set = store.prekeys(from).map_err(say)?;
        let set = set.and_then(|s| PreKeys::read(&s).ok());
        let keys = set.map(|s| u32::try_from(s.ids().len()).unwrap_or(u32::MAX));
        let patience = own.map(|own| store.patience(&own, now)).transpose();
        let reply = Reply::Messages {
            messages,
            recovering,
            keys,
            patience: patience.map_err(say)?,
        };
        Ok((reply, is_new))
    }

    pub fn account_of(&self, device: &TransportId) -> Option<AccountId> {
        lock(&self.store).account_of(device).ok().flatten()
    }

    fn meet(&self, text: String) -> Reply {
        if text.len() > LONGEST_MEETING {
            return no(refusals::LIMIT);
        }
        let mut memory = lock(&self.memory);
        let now = Instant::now();
        memory.meetings.retain(|_, m| m.until > now);
        if memory.meetings.len() >= MEETINGS {
            return no(refusals::LIMIT);
        }
        let number = std::iter::repeat_with(random).find(|n| !memory.meetings.contains_key(n));
        let Some(number) = number else {
            return no(refusals::LIMIT);
        };
        let new = Meeting {
            text,
            until: now + MEETING,
            looks: 0,
        };
        memory.meetings.insert(number, new);
        Reply::Number { number }
    }

    fn meeting(&self, number: u32) -> Reply {
        let mut memory = lock(&self.memory);
        let found = memory.meetings.get_mut(&number);
        let Some(meeting) = found.filter(|m| m.until > Instant::now()) else {
            return no(refusals::UNKNOWN);
        };
        meeting.looks += 1;
        let text = meeting.text.clone();
        if meeting.looks >= LOOKS {
            memory.meetings.remove(&number);
        }
        Reply::Meeting { meeting: text }
    }

    fn wake_all(&self, account: &AccountId) {
        let devices = lock(&self.store).devices_of(account).unwrap_or_default();
        for device in devices {
            self.wake(&device);
        }
    }

    /// Someone wants the devices to have more or less time to say no.
    fn set_patience(&self, from: &TransportId, account: &AccountId, days: u8, now: i64) -> Done {
        let store = lock(&self.store);
        let log = store.log(account).map_err(say)?;
        let log = Log::read(account, &log.ok_or("the account is gone")?).map_err(say)?;
        let is_shared = log.state().by_transport(from).is_none_or(|d| d.shared);
        // Whoever has just got back in could be anyone, until one of the other devices agrees or nobody has minded for a long time.
        let longest = i64::from(api::WAITS.into_iter().max().unwrap_or_default()) * DAY;
        let is_old = now.saturating_sub(store.era_since(account).map_err(say)?) >= longest;
        if is_shared || !(is_vouched_for(&log) || is_old) {
            return Ok(no(refusals::DENIED));
        }
        let old = store.patience(account, now).map_err(say)?;
        let patience = old.change(days, u64::try_from(now).unwrap_or(0));
        if patience != old {
            store.set_patience(account, &patience).map_err(say)?;
            let news = PatienceChanged {
                patience,
                by: *from,
            };
            let message = serde_json::to_vec(&news).map_err(say)?;
            let own = self.keys.transport.id();
            for device in store.devices_of(account).map_err(say)? {
                if device != *from {
                    store.send(&own, &device, &message, now).map_err(say)?;
                }
            }
        }
        drop(store);
        self.wake_all(account);
        Ok(Reply::Patience { patience })
    }

    fn ask(&self, from: &TransportId, account: &AccountId, message: &[u8], now: i64) -> Done {
        let Ok(who) = recover::asked(message) else {
            return Ok(no(refusals::INVALID));
        };
        // Whoever has only seen the message of someone else can't use it.
        if message.len() > api::PIECE * 4
            || who.account() != account
            || who.device().transport != *from
        {
            return Ok(no(refusals::INVALID));
        }
        let sealed = lock(&self.store).piece(account).map_err(say)?;
        let Some(sealed) = sealed else {
            return Ok(no(refusals::UNKNOWN));
        };
        let name = byo_link::plain_name(&who.device().name);
        let asked = lock(&self.store)
            .ask(account, from, message, &name, now)
            .map_err(say)?;
        Ok(match asked {
            Asked::No => no(refusals::DENIED),
            Asked::Wait(until) => {
                self.wake_all(account);
                Reply::Wait {
                    until: u64::try_from(until).unwrap_or(0),
                }
            }
            Asked::Ready => {
                let log = lock(&self.store).log(account).map_err(say)?;
                let log = Log::read(account, &log.ok_or("the account is gone")?).map_err(say)?;
                let piece = Piece::open(&self.keys.box_key, &sealed, &log).map_err(say)?;
                let message =
                    recover::answer_without_digits(&self.keys, &who, &piece).map_err(say)?;
                let asking = lock(&self.store).asking(account).map_err(say)?;
                let is_signed_in = asking.is_some_and(|a| a.is_signed_in);
                let password = match is_signed_in {
                    true => lock(&self.store).password(account).map_err(say)?,
                    false => None,
                };
                Reply::Piece {
                    message,
                    sealed: password.map(|p| p.sealed).unwrap_or_default(),
                }
            }
        })
    }

    fn key(&self, from: &TransportId, own: Option<AccountId>, of: &TransportId) -> Done {
        let store = lock(&self.store);
        let Some(account) = store.account_of(of).map_err(say)? else {
            return Ok(no(refusals::UNKNOWN));
        };
        if own != Some(account) && !store.is_guest_of(from, &account).map_err(say)? {
            return Ok(no(refusals::DENIED));
        }
        let Some(set) = store.prekeys(of).map_err(say)? else {
            return Ok(no(refusals::UNKNOWN));
        };
        let hour = Duration::from_secs(3600);
        let is_fine = lock(&self.memory)
            .keys
            .count((*from, of.0), 1, KEYS, hour, Instant::now());
        // Nobody can use up all of them.
        if !is_fine {
            return Ok(no(refusals::LIMIT));
        }
        let mut set = PreKeys::read(&set).map_err(say)?;
        // Without any left, it only has the one of the week.
        let part = set.take();
        store.set_prekeys(of, &set.to_bytes()).map_err(say)?;
        Ok(Reply::Key {
            set: part.to_bytes(),
        })
    }

    // -- With a password ----------------------------------------------------------------------------------

    /// The account that has this name and a password
    fn with_password(&self, name: &str) -> Result<Option<(AccountId, Password)>, String> {
        let name = name.trim().to_lowercase();
        let store = lock(&self.store);
        let account = match is_name(&name) {
            true => store.by_name(&name).map_err(say)?,
            false => None,
        };
        let Some(account) = account else {
            return Ok(None);
        };
        let password = store.password(&account).map_err(say)?;
        Ok(password.map(|p| (account, p)))
    }

    /// For those that don't exist, it is made up, but always the same.
    fn how(&self, name: &str, now: i64) -> Done {
        if let Some((account, password)) = self.with_password(name)? {
            let how = serde_json::from_str(&password.how).map_err(say)?;
            return Ok(Reply::How { account, how });
        }
        let name = name.trim().to_lowercase();
        let secret = blake3::keyed_hash(&self.keys.transport.to_bytes(), name.as_bytes());
        let key = secret.to_hex();
        let new = serde_json::to_string(&Stretching::new()).map_err(say)?;
        let how = lock(&self.store).nobody(&key, &new, now).map_err(say)?;
        // Who has the name is public, so that account has to be the right one.
        let known = is_name(&name)
            .then(|| lock(&self.store).by_name(&name))
            .transpose();
        let account = known
            .map_err(say)?
            .flatten()
            .unwrap_or(AccountId(*secret.as_bytes()));
        Ok(Reply::How {
            account,
            how: serde_json::from_str(&how).map_err(say)?,
        })
    }

    fn may_sign_in(&self, ip: Option<IpAddr>, from: &TransportId) -> bool {
        let (hour, now) = (Duration::from_secs(3600), Instant::now());
        let tries = &mut lock(&self.memory).sign_ins;
        // Many can come over the relay, so there each only counts for itself, and all wrong ones for the account.
        let who = if ip.is_some() {
            origin(ip)
        } else {
            (*from, [0; 32])
        };
        tries.count(who, 1, SIGN_INS, hour, now)
    }

    /// The account, if that is its password
    fn check_password(
        &self,
        name: &str,
        sign_in: &[u8],
    ) -> Result<Option<(AccountId, Password)>, String> {
        let there = self.with_password(name)?;
        // The same work, whether there is one or not. These are compared in constant time.
        let right = there.as_ref().map_or([0; 32], |(_, p)| p.hash);
        let is_right = blake3::Hash::from(hash(sign_in)) == blake3::Hash::from(right);
        let Some((account, password)) = there.filter(|(_, p)| p.tries < PASSWORDS) else {
            return Ok(None);
        };
        let tries = if is_right { 0 } else { password.tries + 1 };
        lock(&self.store).set_tries(&account, tries).map_err(say)?;
        Ok(is_right.then_some((account, password)))
    }

    /// Being in the account needs another device, also with the right password. So all of them are told.
    fn approve(
        &self,
        from: &TransportId,
        ip: Option<IpAddr>,
        name: &str,
        sign_in: &[u8],
        meeting: String,
        now: i64,
    ) -> Done {
        if !self.may_sign_in(ip, from) {
            return Ok(no(refusals::LIMIT));
        }
        if meeting.len() > LONGEST_MEETING {
            return Ok(no(refusals::INVALID));
        }
        let Some((account, _)) = self.check_password(name, sign_in)? else {
            return Ok(no(refusals::WRONG));
        };
        let message = serde_json::to_vec(&Waiting { meeting }).map_err(say)?;
        let own = self.keys.transport.id();
        let devices = lock(&self.store).devices_of(&account).map_err(say)?;
        for device in &devices {
            lock(&self.store)
                .send(&own, device, &message, now)
                .map_err(say)?;
            self.wake(device);
        }
        Ok(Reply::Sent)
    }

    fn sign_in(
        &self,
        from: &TransportId,
        ip: Option<IpAddr>,
        name: &str,
        sign_in: &[u8],
        message: Vec<u8>,
        now: i64,
    ) -> Done {
        if !self.may_sign_in(ip, from) {
            return Ok(no(refusals::LIMIT));
        }
        if message.len() > api::PIECE * 4 {
            return Ok(no(refusals::INVALID));
        }
        let Some((account, password)) = self.check_password(name, sign_in)? else {
            return Ok(no(refusals::WRONG));
        };
        let who = recover::asked(&message).ok();
        let is_theirs =
            who.is_some_and(|w| *w.account() == account && w.device().transport == *from);
        if !is_theirs {
            return Ok(no(refusals::INVALID));
        }
        let hour = Duration::from_secs(3600);
        let what = (TransportId([2; 32]), account.0);
        if !lock(&self.memory)
            .emails
            .count(what, 1, EMAILS, hour, Instant::now())
        {
            return Ok(no(refusals::LIMIT));
        }
        let code = Code {
            code: digits()?,
            asker: *from,
            message,
            until: now + CODE,
            tries: 0,
        };
        lock(&self.store).set_code(&account, &code).map_err(say)?;
        if let Err(e) = (self.send)(&password.email, &code.code) {
            tracing::error!("an email can’t be sent: {e}");
            lock(&self.store).drop_code(&account).map_err(say)?;
            return Ok(no(refusals::NO_EMAIL));
        }
        Ok(Reply::Sent)
    }

    fn code(
        &self,
        from: &TransportId,
        ip: Option<IpAddr>,
        name: &str,
        typed: &str,
        now: i64,
    ) -> Done {
        if !self.may_sign_in(ip, from) {
            return Ok(no(refusals::LIMIT));
        }
        let Some((account, _)) = self.with_password(name)? else {
            return Ok(no(refusals::WRONG));
        };
        let store = lock(&self.store);
        let Some(mut code) = store.code(&account).map_err(say)? else {
            return Ok(no(refusals::WRONG));
        };
        if code.asker != *from || code.until < now {
            return Ok(no(refusals::WRONG));
        }
        code.tries += 1;
        let is_right = blake3::hash(typed.as_bytes()) == blake3::hash(code.code.as_bytes());
        if is_right || code.tries >= CODES {
            store.drop_code(&account).map_err(say)?;
        } else {
            store.set_code(&account, &code).map_err(say)?;
        }
        if !is_right {
            return Ok(no(refusals::WRONG));
        }
        let was_there = now - store.last_seen(&account).map_err(say)? < THERE;
        let days = store.patience(&account, now).map_err(say)?.days;
        // Otherwise, nobody could say no.
        let wait = if was_there { i64::from(days) * DAY } else { 0 };
        let until = now + wait;
        let who = recover::asked(&code.message).map_err(say)?;
        let name = byo_link::plain_name(&who.device().name);
        if !store
            .sign_in(&account, &code, &name, until, now)
            .map_err(say)?
        {
            return Ok(no(refusals::DENIED));
        }
        drop(store);
        self.wake_all(&account);
        self.ask(from, &account, &code.message, now)
    }
}

/// Whether nobody has got back in to the account, or a device from before that is in it again, where someone had to agree
fn is_vouched_for(log: &Log) -> bool {
    let state = log.state();
    let begun = log
        .history()
        .into_iter()
        .filter(|e| matches!(e.what, What::Created | What::Recovered(_)) && e.hash != state.era);
    let before: Vec<OpHash> = begun.map(|e| e.hash).collect();
    let is_there = |era: &OpHash| {
        let devices = log.state_in(era).map(|s| &s.devices);
        devices.is_some_and(|d| d.keys().any(|id| state.devices.contains_key(id)))
    };
    before.is_empty() || before.iter().any(is_there)
}

/// Whoever gets back in with the recovery key has the account from then on. An old key counts for nothing, and if it was used
/// twice, the first one stays.
fn follow(log: &mut Log) {
    let ids = |log: &Log| log.eras().iter().map(|e| e.id).collect::<BTreeSet<_>>();
    loop {
        let all = ids(log);
        // One that comes right after what we see: from there, only that one isn't another way.
        let is_next = |id: &OpHash| {
            let mut there = log.clone();
            let is_there = there.view(id).is_ok();
            let mut others = ids(&there);
            is_there && others.insert(*id) && others == all
        };
        let next = log
            .eras()
            .into_iter()
            .filter(|e| e.current)
            .map(|e| e.id)
            .find(is_next);
        let Some(next) = next else {
            return;
        };
        if log.view(&next).is_err() {
            return;
        }
    }
}

fn log(bytes: Option<Vec<u8>>) -> Reply {
    match bytes {
        Some(log) => Reply::Log { log },
        None => no(refusals::UNKNOWN),
    }
}

/// Four to six digits, so that a number is short and still can't be found by trying
fn random() -> u32 {
    let mut bytes = [0u8; 4];
    // Without random numbers, it finds one that is free soon enough.
    if getrandom::fill(&mut bytes).is_err() {
        let time = SystemTime::now().duration_since(UNIX_EPOCH);
        bytes = time.map_or(0, |t| t.subsec_nanos()).to_be_bytes();
    }
    1000 + u32::from_be_bytes(bytes) % 999_000
}

/// For an email. Without random numbers, there is none.
fn digits() -> Result<String, String> {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).map_err(say)?;
    Ok(format!("{:08}", u64::from_ne_bytes(bytes) % 100_000_000))
}

#[cfg(test)]
mod tests {
    use byo_link::account::{Certificate, Info};
    use byo_link::keys::RecoveryKey;

    use super::*;
    use crate::api::{Patience, Shorter};

    fn settings(accounts: &str) -> Settings {
        let text = format!(
            "host = \"a.example\"\nhttp = \"127.0.0.1:1\"\naccounts = \"{accounts}\"\n\
             [mail]\nserver = \"smtps://a.example\"\nfrom = \"a@a.example\""
        );
        Settings::parse(&text).unwrap()
    }

    fn answers(accounts: &str) -> Answers {
        Answers::new(Store::in_memory().unwrap(), settings(accounts)).unwrap()
    }

    impl Answers {
        fn ask_as(&self, from: &TransportId, request: Request) -> Reply {
            self.answer(from, None, request, 0)
        }
    }

    fn account() -> (DeviceKeys, Log) {
        let keys = DeviceKeys::generate();
        let info = Info {
            name: "Laptop".into(),
            kind: "laptop".into(),
            system: "Linux".into(),
        };
        let log = Log::create(&keys, &info, &RecoveryKey::generate(), "Ana", 1).unwrap();
        (keys, log)
    }

    fn put(log: &Log, ticket: &str) -> Request {
        Request::Put {
            log: log.to_bytes(),
            ticket: ticket.into(),
        }
    }

    #[test]
    fn accounts_and_mail() {
        let server = answers("invited");
        let (keys, log) = account();
        let me = keys.transport.id();
        let stranger = TransportId([5; 32]);
        assert_eq!(server.ask_as(&me, put(&log, "")), no(refusals::INVITATION));
        lock(&server.store).add_ticket("word", 0).unwrap();
        // Nobody can bring the account of someone else.
        assert_eq!(
            server.ask_as(&stranger, put(&log, "word")),
            no(refusals::DENIED)
        );
        assert_eq!(server.ask_as(&me, put(&log, "word")), Reply::Done);
        assert_eq!(server.ask_as(&me, put(&log, "")), Reply::Done);
        let name = |name: &str| Request::Name { name: name.into() };
        assert_eq!(server.ask_as(&stranger, name("ana")), no(refusals::DENIED));
        assert_eq!(server.ask_as(&me, name("Ana!")), no(refusals::INVALID));
        assert_eq!(server.ask_as(&me, name("ana")), Reply::Done);
        assert_eq!(server.by_name("ana"), Some(log.account()));
        let send = |to| Request::Send {
            to,
            data: vec![1, 2],
        };
        assert_eq!(server.ask_as(&stranger, send(me)), Reply::Done);
        assert_eq!(
            server.ask_as(&stranger, send(TransportId([6; 32]))),
            no(refusals::UNKNOWN)
        );
        let fetch = Request::Fetch {
            wait: 0,
            knows: None,
        };
        let Reply::Messages { messages, .. } = server.ask_as(&me, fetch) else {
            panic!("no messages");
        };
        assert_eq!(
            (messages[0].from, &messages[0].data[..]),
            (stranger, &[1, 2][..])
        );
        // Keys are only for those that the account knows.
        let mut secrets = byo_link::prekeys::Store::new();
        let set = secrets.renew(&keys, 1000).unwrap();
        let count = set.ids().len();
        let request = Request::Keys {
            set: set.to_bytes(),
        };
        assert_eq!(server.ask_as(&me, request), Reply::Done);
        let key = Request::Key { of: me };
        assert_eq!(server.ask_as(&stranger, key.clone()), no(refusals::DENIED));
        server.ask_as(
            &me,
            Request::Guests {
                keys: vec![stranger],
            },
        );
        assert!(server.is_known(&stranger));
        let next = || match server.ask_as(&stranger, key.clone()) {
            Reply::Key { set } => PreKeys::read(&set).unwrap().ids(),
            other => panic!("{other:?}"),
        };
        let (first, second) = (next(), next());
        assert_eq!((first.len(), second.len()), (1, 1));
        assert_ne!(first, second);
        let Reply::Messages { keys, .. } = server.ask_as(
            &me,
            Request::Fetch {
                wait: 0,
                knows: None,
            },
        ) else {
            panic!("no messages");
        };
        assert_eq!(keys, Some(u32::try_from(count - 2).unwrap()));
    }

    #[test]
    fn the_account_belongs_to_who_got_back_in() {
        let info = |name: &str| Info {
            name: name.into(),
            kind: "laptop".into(),
            system: "Linux".into(),
        };
        let (old, new, thief) = (
            DeviceKeys::generate(),
            DeviceKeys::generate(),
            DeviceKeys::generate(),
        );
        let (first, second) = (RecoveryKey::generate(), RecoveryKey::generate());
        let log = Log::create(&old, &info("Old"), &first, "Ana", 1).unwrap();
        let server = answers("open");
        assert_eq!(
            server.ask_as(&old.transport.id(), put(&log, "")),
            Reply::Done
        );

        let mut news = log.clone();
        news.recover(&first, &second, &new, &info("New"), 5)
            .unwrap();
        assert_eq!(
            server.ask_as(&new.transport.id(), put(&news, "")),
            Reply::Done
        );
        assert_eq!(server.account_of(&new.transport.id()), Some(log.account()));
        assert_eq!(server.account_of(&old.transport.id()), None);
        let find = |key: &RecoveryKey| {
            server.ask_as(
                &thief.transport.id(),
                Request::Recover {
                    key: key.public().box_key.id(),
                },
            )
        };
        assert!(matches!(find(&second), Reply::Log { .. }));
        assert_eq!(find(&first), no(refusals::UNKNOWN));

        // Nobody gets it with the old key anymore, however new the time is that they say.
        let mut theirs = log.clone();
        theirs
            .recover(&first, &RecoveryKey::generate(), &thief, &info("Other"), 9)
            .unwrap();
        assert_eq!(
            server.ask_as(&thief.transport.id(), put(&theirs, "")),
            no(refusals::DENIED)
        );
        assert_eq!(server.account_of(&new.transport.id()), Some(log.account()));
    }

    #[test]
    fn removed_devices_and_the_end() {
        let (keys, mut log) = account();
        let server = answers("open");
        let other = DeviceKeys::generate();
        let info = Info {
            name: "Phone".into(),
            kind: "phone".into(),
            system: "Linux".into(),
        };
        let certificate =
            Certificate::new(&other, &info, &log.account(), &log.state().era).unwrap();
        log.add(&keys, &certificate, false).unwrap();
        let (me, them) = (keys.transport.id(), other.transport.id());
        assert_eq!(server.ask_as(&me, put(&log, "")), Reply::Done);
        let ask = || Request::Log {
            account: log.account(),
        };
        assert!(matches!(server.ask_as(&them, ask()), Reply::Log { .. }));
        // While there are others, nobody can delete it for all.
        assert_eq!(server.ask_as(&me, Request::Delete), no(refusals::DENIED));

        let before = log.clone();
        let mut after = log.clone();
        after.remove(&keys, &other.id()).unwrap();
        assert_eq!(server.ask_as(&me, put(&after, "")), Reply::Done);
        assert_eq!(server.ask_as(&them, ask()), no(refusals::DENIED));
        assert_eq!(server.ask_as(&them, Request::Delete), no(refusals::DENIED));
        assert!(matches!(server.ask_as(&me, ask()), Reply::Log { .. }));

        let name = |name: &str| Request::Name { name: name.into() };
        assert_eq!(server.ask_as(&me, name("ana")), Reply::Done);
        assert_eq!(server.ask_as(&me, Request::Delete), Reply::Done);
        assert_eq!(server.by_name("ana"), None);
        assert_eq!(server.ask_as(&me, ask()), no(refusals::UNKNOWN));
        // It doesn't come back.
        for log in [&before, &after] {
            assert_eq!(server.ask_as(&me, put(log, "")), no(refusals::DENIED));
            assert_eq!(server.ask_as(&them, put(log, "")), no(refusals::DENIED));
        }
    }

    #[test]
    fn numbers_can_be_used_three_times() {
        let server = answers("open");
        let (a, b) = (TransportId([1; 32]), TransportId([2; 32]));
        let meeting = "here".to_owned();
        let Reply::Number { number } = server.ask_as(&a, Request::Meet { meeting }) else {
            panic!("no number");
        };
        let look = || server.ask_as(&b, Request::Meeting { number });
        for _ in 0..LOOKS {
            assert_eq!(
                look(),
                Reply::Meeting {
                    meeting: "here".into()
                }
            );
        }
        assert_eq!(look(), no(refusals::UNKNOWN));
        let tries = (0..100).map(|_| look());
        assert!(tries.last() == Some(no(refusals::LIMIT)));
    }

    #[test]
    fn names() {
        for name in ["ana", "a.b", "ana_1", "a-b"] {
            assert!(is_name(name), "{name}");
        }
        for name in [
            "",
            "a",
            ".ana",
            "ana.",
            "Ana",
            "a b",
            "ä1",
            "root",
            &"a".repeat(41),
        ] {
            assert!(!is_name(name), "{name}");
        }
    }

    #[test]
    fn a_password_and_a_code() {
        let codes = Arc::new(Mutex::new(Vec::new()));
        let sent = codes.clone();
        let send = move |to: &str, code: &str| {
            sent.lock().unwrap().push((to.to_owned(), code.to_owned()));
            Ok(())
        };
        let store = Store::in_memory().unwrap();
        let server = Answers::with(store, settings("open"), Box::new(send)).unwrap();
        let (keys, log) = account();
        let me = keys.transport.id();
        assert_eq!(server.ask_as(&me, put(&log, "")), Reply::Done);
        let is_done = server.ask_as(&me, Request::Name { name: "ana".into() });
        assert_eq!(is_done, Reply::Done);
        let key = RecoveryKey::generate();
        let pieces = byo_link::pieces::split(&key, &log.account(), 2).unwrap();
        let sealed = pieces[0].seal(&keys, server.keys.box_key.public()).unwrap();
        assert_eq!(server.ask_as(&me, Request::Piece { sealed }), Reply::Done);
        let how = serde_json::to_value(Stretching::new()).unwrap();
        let set = |how| Request::SetPassword {
            email: "ana@example.org".into(),
            how,
            sign_in: vec![7; 32],
            sealed: vec![1, 2, 3],
        };
        assert_eq!(
            server.ask_as(&me, set(serde_json::Value::Null)),
            no(refusals::INVALID)
        );
        assert_eq!(server.ask_as(&me, set(how.clone())), Reply::Done);
        // Nobody can see who has a password.
        let ask = |name: &str| server.ask_as(&me, Request::How { name: name.into() });
        assert_eq!(
            ask("ana"),
            Reply::How {
                account: log.account(),
                how: how.clone()
            }
        );
        assert_eq!(ask("ben"), ask("ben"));
        assert_ne!(ask("ben"), ask("mia"));

        let new = DeviceKeys::generate();
        let you = new.transport.id();
        let info = Info {
            name: "New".into(),
            kind: "phone".into(),
            system: "Linux".into(),
        };
        let (_, message) = recover::Asking::new(&new, &info, &log.account()).unwrap();
        let sign_in = |name: &str, half: u8| Request::SignIn {
            name: name.into(),
            sign_in: vec![half; 32],
            message: message.clone(),
        };
        assert_eq!(server.ask_as(&you, sign_in("ana", 1)), no(refusals::WRONG));
        let approve = |half: u8| Request::Approve {
            name: "ana".into(),
            sign_in: vec![half; 32],
            meeting: "here".into(),
        };
        assert_eq!(server.ask_as(&you, approve(1)), no(refusals::WRONG));
        assert_eq!(server.ask_as(&you, approve(7)), Reply::Sent);
        let mail = lock(&server.store).fetch(&me, 1000).unwrap();
        assert_eq!(mail[0].from, server.keys.transport.id());
        assert_eq!(mail[0].data, br#"{"meeting":"here"}"#);
        assert_eq!(server.ask_as(&you, sign_in("ben", 7)), no(refusals::WRONG));
        // Someone else can't use the message of this device.
        assert_eq!(server.ask_as(&me, sign_in("ana", 7)), no(refusals::INVALID));
        assert_eq!(server.ask_as(&you, sign_in("ana", 7)), Reply::Sent);
        let (to, code) = codes.lock().unwrap().pop().unwrap();
        assert_eq!((&*to, code.len()), ("ana@example.org", 8));
        let enter = |code: &str| Request::Code {
            name: "ana".into(),
            code: code.into(),
        };
        assert_eq!(server.ask_as(&you, enter("wrong")), no(refusals::WRONG));
        // A device was there, so it can say no for as long as someone has chosen.
        server.ask_as(
            &me,
            Request::Fetch {
                wait: 0,
                knows: None,
            },
        );
        assert_eq!(
            server.answer(&you, None, enter(&code), 10),
            Reply::Wait {
                until: 3 * 86_400 + 10
            }
        );
        assert_eq!(
            server.answer(&you, None, enter(&code), 10),
            no(refusals::WRONG)
        );
        let again = Request::Ask {
            account: log.account(),
            message: message.clone(),
        };
        let Reply::Piece { sealed, .. } = server.answer(&you, None, again.clone(), 3 * DAY + 10)
        else {
            panic!("no piece");
        };
        assert_eq!(sealed, [1, 2, 3]);
        assert_eq!(
            server.answer(&me, None, Request::Refuse, 3 * DAY + 20),
            Reply::Done
        );
        assert_eq!(
            server.answer(&you, None, again, 3 * DAY + 30),
            no(refusals::DENIED)
        );
        // After ten wrong ones, the right one doesn't help either.
        for _ in 0..PASSWORDS {
            assert_eq!(server.ask_as(&you, sign_in("ana", 1)), no(refusals::WRONG));
        }
        assert_eq!(server.ask_as(&you, sign_in("ana", 7)), no(refusals::WRONG));
    }

    #[test]
    fn how_long_to_wait() {
        let server = answers("open");
        let (keys, mut log) = account();
        let phone = DeviceKeys::generate();
        let tv = DeviceKeys::generate();
        let info = Info {
            name: "Other".into(),
            kind: "phone".into(),
            system: "Linux".into(),
        };
        for (new, is_shared) in [(&phone, false), (&tv, true)] {
            let (account, era) = (log.account(), log.state().era);
            let certificate = Certificate::new(new, &info, &account, &era).unwrap();
            log.add(&keys, &certificate, is_shared).unwrap();
        }
        let (me, you) = (keys.transport.id(), phone.transport.id());
        assert_eq!(server.ask_as(&me, put(&log, "")), Reply::Done);
        let set = |who: &TransportId, days, now| {
            server.answer(who, None, Request::Patience { days }, now)
        };
        let fetch = |who: &TransportId, now| {
            let request = Request::Fetch {
                wait: 0,
                knows: None,
            };
            match server.answer(who, None, request, now) {
                Reply::Messages {
                    messages, patience, ..
                } => (messages, patience),
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(set(&TransportId([5; 32]), 7, 0), no(refusals::DENIED));
        assert_eq!(set(&tv.transport.id(), 7, 0), no(refusals::DENIED));
        assert_eq!(set(&me, 2, 0), no(refusals::INVALID));
        assert_eq!(fetch(&you, 0), (Vec::new(), Some(Patience::default())));

        // Longer counts at once, and the others hear who it was.
        let week = Patience {
            days: 7,
            next: None,
        };
        assert_eq!(set(&me, 7, 0), Reply::Patience { patience: week });
        let (messages, patience) = fetch(&you, 0);
        assert_eq!(patience, Some(week));
        assert_eq!(messages[0].from, server.keys.transport.id());
        let news: PatienceChanged = serde_json::from_slice(&messages[0].data).unwrap();
        assert_eq!((news.patience, news.by), (week, me));
        assert!(fetch(&me, 0).0.is_empty());

        // Shorter only counts after a week, and asking again doesn't change that.
        let shorter = Patience {
            days: 7,
            next: Some(Shorter {
                days: 0,
                from: 7 * 86_400,
            }),
        };
        for now in [0, DAY] {
            assert_eq!(set(&me, 0, now), Reply::Patience { patience: shorter });
        }
        assert_eq!(fetch(&you, 7 * DAY - 1).1, Some(shorter));
        assert_eq!(fetch(&you, 7 * DAY).1.map(|p| p.days), Some(0));
        // Any other device can take it back before that.
        assert_eq!(set(&you, 7, 2 * DAY), Reply::Patience { patience: week });
        assert_eq!(fetch(&me, 30 * DAY).1, Some(week));
    }

    #[test]
    fn whoever_got_back_in_cant_change_that() {
        let (first, second) = (RecoveryKey::generate(), RecoveryKey::generate());
        let (old, new) = (DeviceKeys::generate(), DeviceKeys::generate());
        let info = Info {
            name: "Laptop".into(),
            kind: "laptop".into(),
            system: "Linux".into(),
        };
        let mut log = Log::create(&old, &info, &first, "Ana", 1).unwrap();
        let server = answers("open");
        let set = |who: &DeviceKeys, days, now| {
            let request = Request::Patience { days };
            server.answer(&who.transport.id(), None, request, now)
        };
        assert_eq!(
            server.ask_as(&old.transport.id(), put(&log, "")),
            Reply::Done
        );
        assert!(matches!(set(&old, 0, 0), Reply::Patience { .. }));

        log.recover(&first, &second, &new, &info, 5).unwrap();
        let now = DAY;
        let request = put(&log, "");
        assert_eq!(
            server.answer(&new.transport.id(), None, request, now),
            Reply::Done
        );
        assert_eq!(set(&new, 14, now), no(refusals::DENIED));
        assert_eq!(set(&old, 14, now), no(refusals::DENIED));
        // What didn't count yet is gone.
        let patience = lock(&server.store).patience(&log.account(), 30 * DAY);
        assert_eq!(patience.unwrap(), Patience::default());

        // After two weeks without a no from anywhere, it is just theirs.
        assert_eq!(set(&new, 7, now + 14 * DAY - 1), no(refusals::DENIED));
        let later = set(&new, 7, now + 14 * DAY);
        assert!(matches!(later, Reply::Patience { .. }));
        // Or once a device from before is with it again.
        let era = log.state().era;
        let agreed = log.rejoin(&old, &info, &era).unwrap();
        log.add(&new, &agreed, false).unwrap();
        assert!(is_vouched_for(&log));
        let request = put(&log, "");
        assert_eq!(
            server.answer(&new.transport.id(), None, request, now),
            Reply::Done
        );
        assert!(matches!(set(&new, 7, now), Reply::Patience { .. }));
    }

    #[test]
    fn one_place_only_has_a_few_tries() {
        let server = answers("open");
        let sign_in = |n: u8, ip: &str| {
            let request = Request::SignIn {
                name: "ana".into(),
                sign_in: vec![1; 32],
                message: Vec::new(),
            };
            server.answer(&TransportId([n; 32]), Some(ip.parse().unwrap()), request, 0)
        };
        for n in 0..SIGN_INS {
            assert_eq!(sign_in(n as u8, "2001:db8::1"), no(refusals::WRONG));
        }
        assert_eq!(sign_in(99, "2001:db8::2"), no(refusals::LIMIT));
        assert_eq!(sign_in(99, "2001:db8:1::2"), no(refusals::WRONG));
    }
}

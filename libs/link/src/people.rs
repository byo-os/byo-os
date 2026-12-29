//! Other people: who they are, and what someone has noted about them. All of one's own devices have the same notes, and nobody else sees them.
//!
//! Notes are entries with a stamp each, of which the later one counts. What a person is like, whether we are connected and whether we have
//! compared digits are separate entries. So someone who was blocked on one device stays that, if they get another name on another one.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::account::Log;
use crate::channel::Peer;
use crate::grants::{
    Answer, Feature, Grant, Grants, Kind, Membership, OWN, Role, Subject, Until, Who, is_group_id,
};
use crate::pairing::{Met, Request};
use crate::{AccountId, DeviceId, Error, OpHash, Result, base32, plain_name, random};

/// How far clocks may be apart, in milliseconds. Without a limit, one device with a wrong year would win for years.
const AHEAD: u64 = 5 * 60 * 1000;
/// For so long, nobody is reminded of comparing the digits.
const REMIND: u64 = 30 * 24 * 3600 * 1000;

const LARGEST: usize = 16 << 20;
const LARGEST_ENTRY: usize = 16 << 10;
const LONGEST_KEY: usize = 256;
/// Without those that say that something is gone, which always have some room.
const MOST: usize = 15_000;
const MOST_IN_ALL: usize = 20_000;
const MOST_GROUPS: usize = 100;
const LONGEST_CONTACT: usize = 200;
const VERSION: u32 = 1;

/// The list that is always there. Whoever is in no other one is in it.
const FRIENDS: &str = "friends";

/// When something was written: by the clock, or right after the latest that the device knew, if that was later.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Stamp {
    /// Milliseconds since 1970.
    pub time: u64,
    pub count: u32,
    pub by: DeviceId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PersonState {
    /// We have asked them.
    Asked,
    /// They have asked us.
    Asks,
    Accepted,
    Blocked,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    pub account: AccountId,
    pub name: String,
    pub groups: Vec<String>,
    /// In the address book.
    pub contact: Option<String>,
    /// The digits were compared, or they were in the same room. `People::is_verified` also knows whether that still counts.
    pub verified: bool,
    pub state: PersonState,
    pub address: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub id: String,
    pub name: String,
}

// What is in the entries.

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Details {
    name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    groups: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    contact: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    address: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Trust {
    verified: bool,
    /// From which era we see their account.
    era: OpHash,
    /// Others that were there when the digits were compared, so they are nothing new. Their devices get nothing.
    #[serde(default)]
    known: BTreeSet<OpHash>,
    /// Since when we know them, in milliseconds since 1970.
    since: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Named {
    name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Allowed {
    answer: Answer,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    until: Option<String>,
}

impl Allowed {
    fn of(grant: &Grant) -> Allowed {
        Allowed {
            answer: grant.answer,
            until: grant.until.map(|until| until.to_string()),
        }
    }

    /// Whether other devices hear of it. They decide by themselves about what can do the most.
    fn is_for_all(&self, feature: Feature) -> bool {
        !feature.is_decided_here() || self.answer >= Answer::Ask
    }
}

fn grant_key(feature: Feature, to: &Subject) -> String {
    format!("grant:{}:{to}", feature.name())
}

fn grant_of(key: &str) -> Option<(Feature, Subject)> {
    let (feature, to) = key.strip_prefix("grant:")?.split_once(':')?;
    Some((Feature::parse(feature)?, to.parse().ok()?))
}

fn account_of(key: &str, kind: &str) -> Option<AccountId> {
    key.strip_prefix(kind)?.strip_prefix(':')?.parse().ok()
}

/// Whether this version can use an entry. One of a kind that it doesn't know is kept for others.
fn is_fine(key: &str, value: Option<&str>) -> bool {
    if key.is_empty()
        || key.len() > LONGEST_KEY
        || value.is_some_and(|value| value.len() > LARGEST_ENTRY)
        || key.chars().any(char::is_control)
    {
        return false;
    }
    fn reads<'a, T: Deserialize<'a>>(value: Option<&'a str>, is_fine: impl Fn(&T) -> bool) -> bool {
        value
            .is_none_or(|value| serde_json::from_str::<T>(value).is_ok_and(|value| is_fine(&value)))
    }
    match key.split_once(':') {
        Some(("person", id)) => id.parse::<AccountId>().is_ok() && reads(value, |_: &Details| true),
        Some(("state", id)) => {
            id.parse::<AccountId>().is_ok() && reads(value, |_: &PersonState| true)
        }
        Some(("trust", id)) => id.parse::<AccountId>().is_ok() && reads(value, |_: &Trust| true),
        Some(("group", id)) => is_group_id(id) && id != OWN && reads(value, |_: &Named| true),
        Some(("grant", _)) => {
            grant_of(key).is_none()
                || reads(value, |allowed: &Allowed| {
                    allowed
                        .until
                        .as_ref()
                        .is_none_or(|until| until.parse::<Until>().is_ok())
                })
        }
        _ => true,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    stamp: Stamp,
    /// JSON, as it was written. None if it is gone.
    value: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Line<'a> {
    key: Cow<'a, str>,
    stamp: Stamp,
    value: Option<Cow<'a, str>>,
}

#[derive(Serialize, Deserialize)]
struct File<'a> {
    version: u32,
    entries: Vec<Line<'a>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Merged {
    pub changed: usize,
    /// With a stamp from the future. They come again.
    pub early: usize,
}

#[derive(Clone)]
pub struct Notes {
    me: DeviceId,
    entries: BTreeMap<String, Entry>,
}

impl std::fmt::Debug for Notes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Notes({} entries)", self.entries.len())
    }
}

fn read(bytes: &[u8]) -> Result<Vec<(String, Entry)>> {
    if bytes.len() > LARGEST {
        return Err(Error::TooLarge);
    }
    let wrong = |_| Error::Malformed("the notes about people");
    #[derive(Deserialize)]
    struct Version {
        version: u32,
    }
    if serde_json::from_slice::<Version>(bytes)
        .map_err(wrong)?
        .version
        > VERSION
    {
        return Err(Error::Newer);
    }
    let file: File = serde_json::from_slice(bytes).map_err(wrong)?;
    if file.entries.len() > MOST_IN_ALL {
        return Err(Error::TooLarge);
    }
    let entries = file.entries.into_iter();
    let entries = entries.map(|line| {
        (
            line.key.into_owned(),
            Entry {
                stamp: line.stamp,
                value: line.value.map(Cow::into_owned),
            },
        )
    });
    Ok(entries
        .filter(|(key, entry)| is_fine(key, entry.value.as_deref()))
        .collect())
}

impl Notes {
    pub fn new(me: DeviceId) -> Notes {
        Notes {
            me,
            entries: BTreeMap::new(),
        }
    }

    pub fn from_bytes(me: DeviceId, bytes: &[u8]) -> Result<Notes> {
        Ok(Notes {
            me,
            entries: read(bytes)?.into_iter().collect(),
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let line = |(key, entry): (&'_ String, &'_ Entry)| Line {
            key: Cow::Owned(key.clone()),
            stamp: entry.stamp,
            value: entry.value.clone().map(Cow::Owned),
        };
        let file = File {
            version: VERSION,
            entries: self.entries.iter().map(line).collect(),
        };
        serde_json::to_vec(&file).expect("only texts and numbers")
    }

    /// If it is the same on both sides, there is nothing to do.
    pub fn digest(&self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new_derive_key("byo-link digest of notes v1");
        for (key, Entry { stamp, value }) in &self.entries {
            hasher
                .update(&(key.len() as u64).to_be_bytes())
                .update(key.as_bytes());
            hasher
                .update(&stamp.time.to_be_bytes())
                .update(&stamp.count.to_be_bytes())
                .update(&stamp.by.0);
            let text = value.as_deref().unwrap_or_default();
            hasher
                .update(&[u8::from(value.is_some())])
                .update(&(text.len() as u64).to_be_bytes())
                .update(text.as_bytes());
        }
        *hasher.finalize().as_bytes()
    }

    /// Adds those of another own device. `now` is in milliseconds since 1970.
    pub fn merge(&mut self, other: &[u8], now: u64) -> Result<Merged> {
        let mut merged = Merged::default();
        for (key, entry) in read(other)? {
            if entry.stamp.time > now.saturating_add(AHEAD) {
                merged.early += 1;
                continue;
            }
            let known = self.entries.get(&key);
            // A copy of a device could write two with the same stamp. Everyone takes the same one of them.
            if known.is_some_and(|known| (known.stamp, &known.value) >= (entry.stamp, &entry.value))
            {
                continue;
            }
            if known.is_none() && self.entries.len() >= MOST_IN_ALL {
                return Err(Error::Full);
            }
            self.entries.insert(key, entry);
            merged.changed += 1;
        }
        Ok(merged)
    }

    /// If the clock was wrong, what we have written has a time that others don't take. It gets the time of now, in the same order.
    /// This happens by itself before something is written.
    pub fn repair(&mut self, now: u64) -> bool {
        // Others were there with a later time, so then it is our clock that is slow.
        let others = self
            .entries
            .values()
            .filter(|entry| entry.stamp.by != self.me)
            .map(|entry| entry.stamp.time)
            .max();
        let time = now.max(others.unwrap_or(0));
        let is_wrong = |entry: &Entry| {
            entry.stamp.by == self.me && entry.stamp.time > time.saturating_add(AHEAD)
        };
        let mut wrong: Vec<(Stamp, String)> = self
            .entries
            .iter()
            .filter(|(_, entry)| is_wrong(entry))
            .map(|(key, entry)| (entry.stamp, key.clone()))
            .collect();
        wrong.sort();
        let is_there = |entry: &&Entry| entry.stamp.time == time;
        let first = self
            .entries
            .values()
            .filter(is_there)
            .map(|entry| entry.stamp.count.saturating_add(1))
            .max()
            .unwrap_or(0);
        for (at, (_, key)) in wrong.iter().enumerate() {
            let count = first.saturating_add(at as u32);
            if let Some(entry) = self.entries.get_mut(key) {
                entry.stamp = Stamp {
                    time,
                    count,
                    by: self.me,
                };
            }
        }
        !wrong.is_empty()
    }

    fn write(&mut self, key: String, value: Option<String>, now: u64) -> Result<()> {
        let known = self.entries.get(&key);
        if known.map(|known| &known.value) == Some(&value) || (known.is_none() && value.is_none()) {
            return Ok(());
        }
        let most = if value.is_some() { MOST } else { MOST_IN_ALL };
        if (known.is_none() && self.entries.len() >= most) || !is_fine(&key, value.as_deref()) {
            return Err(Error::Full);
        }
        self.repair(now);
        let last = self
            .entries
            .values()
            .map(|entry| (entry.stamp.time, entry.stamp.count))
            .max();
        let (time, count) = match last {
            Some((time, count)) if time >= now => count
                .checked_add(1)
                .map_or((time.saturating_add(1), 0), |count| (time, count)),
            _ => (now, 0),
        };
        self.entries.insert(
            key,
            Entry {
                stamp: Stamp {
                    time,
                    count,
                    by: self.me,
                },
                value,
            },
        );
        Ok(())
    }

    fn put<T: Serialize>(&mut self, key: String, value: &T, now: u64) -> Result<()> {
        let value = serde_json::to_string(value).map_err(|_| Error::Malformed("a note"))?;
        self.write(key, Some(value), now)
    }

    /// Nothing can go wrong with something that is there, and else there is nothing to do.
    fn drop(&mut self, key: String, now: u64) {
        let _ = self.write(key, None, now);
    }

    fn get<T: for<'a> Deserialize<'a>>(&self, key: &str) -> Option<T> {
        serde_json::from_str(self.entries.get(key)?.value.as_deref()?).ok()
    }

    /// The keys of a kind, without those that are gone.
    fn all(&self, kind: &str) -> impl Iterator<Item = &str> {
        let begin = format!("{kind}:");
        let from = self.entries.range(begin.clone()..);
        from.take_while(move |(key, _)| key.starts_with(&begin))
            .filter(|(_, entry)| entry.value.is_some())
            .map(|(key, _)| &key[..])
    }

    // People.

    fn trust(&self, account: &AccountId) -> Option<Trust> {
        self.get(&format!("trust:{account}"))
    }

    fn set_trust(&mut self, account: &AccountId, trust: &Trust, now: u64) -> Result<()> {
        self.put(format!("trust:{account}"), trust, now)
    }

    fn state(&self, account: &AccountId) -> Option<PersonState> {
        self.get(&format!("state:{account}"))
    }

    fn set_state(&mut self, account: &AccountId, state: PersonState, now: u64) -> Result<()> {
        self.put(format!("state:{account}"), &state, now)
    }

    pub fn person(&self, account: &AccountId) -> Option<Person> {
        let state = self.state(account)?;
        // What another version has written could be longer than what we take.
        let details: Option<Details> = self.get(&format!("person:{account}"));
        let details = details.unwrap_or(Details {
            name: String::new(),
            groups: Vec::new(),
            contact: None,
            address: None,
        });
        let groups = details
            .groups
            .into_iter()
            .filter(|group| self.has_group(group))
            .collect();
        Some(Person {
            account: *account,
            name: plain_name(&details.name),
            groups,
            contact: details
                .contact
                .map(|contact| contact.chars().take(LONGEST_CONTACT).collect()),
            verified: self.trust(account).is_some_and(|trust| trust.verified),
            state,
            address: details.address,
        })
    }

    pub fn persons(&self) -> Vec<Person> {
        self.all("state")
            .filter_map(|key| self.person(&account_of(key, "state")?))
            .collect()
    }

    /// Changes someone who is there, or adds them. Nobody becomes `verified` by this, but they can stop being that.
    pub fn put_person(&mut self, person: &Person, now: u64) -> Result<()> {
        let account = &person.account;
        let mut groups: Vec<String> = person
            .groups
            .iter()
            .filter(|group| self.has_group(group))
            .cloned()
            .collect();
        groups.sort();
        groups.dedup();
        let is_text = |text: &String, most| {
            text.chars().count() <= most && !text.chars().any(char::is_control)
        };
        if !person
            .contact
            .as_ref()
            .is_none_or(|contact| is_text(contact, LONGEST_CONTACT))
            || !person
                .address
                .as_ref()
                .is_none_or(|address| is_text(address, 320))
        {
            return Err(Error::Malformed("a person"));
        }
        let details = Details {
            name: plain_name(&person.name),
            groups,
            contact: person.contact.clone(),
            address: person.address.clone(),
        };
        self.put(format!("person:{account}"), &details, now)?;
        self.set_state(account, person.state, now)?;
        match self.trust(account) {
            Some(trust) if trust.verified && !person.verified => self.set_trust(
                account,
                &Trust {
                    verified: false,
                    ..trust
                },
                now,
            ),
            _ => Ok(()),
        }
    }

    pub fn remove_person(&mut self, account: &AccountId, now: u64) {
        for kind in ["state", "trust", "person"] {
            self.drop(format!("{kind}:{account}"), now);
        }
    }

    // Lists.

    fn has_group(&self, id: &str) -> bool {
        id == FRIENDS || self.get::<Named>(&format!("group:{id}")).is_some()
    }

    pub fn groups(&self) -> Vec<Group> {
        let friends = self
            .get::<Named>("group:friends")
            .map_or_else(|| "Friends".to_owned(), |named| plain_name(&named.name));
        let mut groups = vec![Group {
            id: FRIENDS.to_owned(),
            name: friends,
        }];
        for key in self.all("group") {
            if let (Some(id), Some(named)) = (
                key.strip_prefix("group:").filter(|id| *id != FRIENDS),
                self.get::<Named>(key),
            ) {
                groups.push(Group {
                    id: id.to_owned(),
                    name: plain_name(&named.name),
                });
            }
        }
        groups
    }

    /// Without an ID, a new one. Gives its ID.
    pub fn put_group(&mut self, id: Option<&str>, name: &str, now: u64) -> Result<String> {
        let name = plain_name(name);
        if name.is_empty() {
            return Err(Error::Name);
        }
        let id = match id {
            Some(id) if self.has_group(id) => id.to_owned(),
            Some(_) => return Err(Error::NotAllowed("there is no such group")),
            None if self.all("group").count() >= MOST_GROUPS => return Err(Error::Full),
            None => format!("g{}", base32(&random::<10>())),
        };
        self.put(format!("group:{id}"), &Named { name }, now)?;
        Ok(id)
    }

    /// Whether it was there. Friends always are.
    pub fn remove_group(&mut self, id: &str, now: u64) -> bool {
        let can_go = id != FRIENDS && self.has_group(id);
        if can_go {
            self.drop(format!("group:{id}"), now);
        }
        can_go
    }

    /// This device has come from another account: people and lists that aren't here yet come along. Whoever is blocked in one of them stays that.
    /// `now` is in milliseconds since 1970. Gives how many people were new. Grants aren't taken, as they are in `devices.toml` anyway.
    pub fn take_over(&mut self, old: &Notes, own: &AccountId, now: u64) -> Result<usize> {
        for group in old.groups() {
            if !self.has_group(&group.id) {
                self.put(
                    format!("group:{}", group.id),
                    &Named { name: group.name },
                    now,
                )?;
            }
        }
        let mut count = 0;
        for person in old
            .persons()
            .into_iter()
            .filter(|person| person.account != *own)
        {
            match self.state(&person.account) {
                None => {
                    self.put_person(&person, now)?;
                    if let Some(trust) = old.trust(&person.account) {
                        self.set_trust(&person.account, &trust, now)?;
                    }
                    count += 1;
                }
                Some(_) if person.state == PersonState::Blocked => {
                    self.set_state(&person.account, PersonState::Blocked, now)?
                }
                Some(_) => {}
            }
        }
        Ok(count)
    }

    // What others may do.

    /// `devices.toml` has changed. Whether there is something to tell the others.
    pub fn take_grants(&mut self, grants: &Grants, now: u64) -> bool {
        // It says nothing, so nothing is gone.
        if grants.is_locked() {
            return false;
        }
        let mut wanted: BTreeMap<String, Allowed> = BTreeMap::new();
        for grant in grants.list() {
            let allowed = Allowed::of(grant);
            let key = grant_key(grant.feature, &grant.to);
            // If there are two, the strictest counts.
            if wanted
                .get(&key)
                .is_none_or(|other| other.answer < allowed.answer)
            {
                wanted.insert(key, allowed);
            }
        }
        wanted.retain(|key, allowed| {
            grant_of(key).is_some_and(|(feature, _)| allowed.is_for_all(feature))
        });
        let gone: Vec<String> = self
            .all("grant")
            .filter(|key| grant_of(key).is_some() && !wanted.contains_key(*key))
            .map(str::to_owned)
            .collect();
        let before = self.digest();
        for key in gone {
            self.drop(key, now);
        }
        for (key, allowed) in &wanted {
            // Compared by what it means, not how someone has written it.
            if self.get::<Allowed>(key).as_ref() != Some(allowed) {
                // With this many, there is no space for more, but here they count.
                let _ = self.put(key.clone(), allowed, now);
            }
        }
        self.digest() != before
    }

    /// Changes `devices.toml` after something was merged, but only where it differs. Whether it did.
    pub fn give_grants(&self, grants: &mut Grants) -> bool {
        if grants.is_locked() {
            return false;
        }
        let before = grants.text();
        for (key, entry) in &self.entries {
            let Some((feature, to)) = grant_of(key) else {
                continue;
            };
            let there: Vec<Grant> = grants
                .list()
                .iter()
                .filter(|grant| grant.feature == feature && grant.to == to)
                .cloned()
                .collect();
            if entry.value.is_none() {
                // What was only allowed here stays.
                if there
                    .iter()
                    .any(|grant| Allowed::of(grant).is_for_all(feature))
                {
                    grants.clear(&to, feature);
                }
                continue;
            }
            // Whoever sends it, nobody else can allow this.
            let Some(allowed) = self
                .get::<Allowed>(key)
                .filter(|allowed| allowed.is_for_all(feature))
            else {
                continue;
            };
            let until = allowed.until.as_ref().and_then(|until| until.parse().ok());
            if there.len() == 1 && Allowed::of(&there[0]) == allowed {
                continue;
            }
            // Who that is on this computer only this computer knows.
            let user = there.iter().find_map(|grant| grant.user.clone());
            grants.set(Grant {
                to,
                feature,
                answer: allowed.answer,
                until,
                user,
            });
        }
        grants.text() != before
    }
}

/// The notes, and the logs of those who are in them.
#[derive(Clone, Debug)]
pub struct People {
    pub notes: Notes,
    logs: BTreeMap<AccountId, Log>,
}

fn eras(log: &Log) -> BTreeSet<OpHash> {
    log.eras().into_iter().map(|era| era.id).collect()
}

impl People {
    pub fn new(notes: Notes) -> People {
        People {
            notes,
            logs: BTreeMap::new(),
        }
    }

    pub fn log(&self, account: &AccountId) -> Option<&Log> {
        self.logs.get(account)
    }

    pub fn log_mut(&mut self, account: &AccountId) -> Option<&mut Log> {
        self.logs.get_mut(account)
    }

    /// From a file or another device. Only for those who are in the notes.
    pub fn add_log(&mut self, log: Log, now: u64) -> Result<()> {
        let account = log.account();
        if self.notes.state(&account).is_none() {
            return Err(Error::NotAllowed("nobody knows this person"));
        }
        self.keep(log);
        self.follow();
        // Somebody has got back in to their account. Only they can say whether it was them.
        if let Some(trust) = self
            .notes
            .trust(&account)
            .filter(|trust| trust.verified && self.is_doubted(&account))
        {
            self.notes.set_trust(
                &account,
                &Trust {
                    verified: false,
                    ..trust
                },
                now,
            )?;
        }
        Ok(())
    }

    fn keep(&mut self, log: Log) {
        if let Some(known) = self.logs.get_mut(&log.account()) {
            let new = log.since(&known.heads());
            known.insert_all(new.iter().map(|operation| &operation[..]));
        } else {
            self.logs.insert(log.account(), log);
        }
    }

    /// After notes were merged: sees all accounts from the era in which someone has compared the digits, maybe on another device.
    pub fn follow(&mut self) {
        for (account, log) in &mut self.logs {
            if let Some(trust) = self
                .notes
                .trust(account)
                .filter(|trust| trust.era != log.state().era)
            {
                // If it isn't there yet, it comes with the next operations.
                let _ = log.view(&trust.era);
            }
        }
        self.logs
            .retain(|account, _| self.notes.state(account).is_some());
    }

    /// The account as we see it, and which other eras are nothing new.
    fn seen(&self, account: &AccountId) -> Option<(Cow<'_, Log>, Trust)> {
        let log = self.logs.get(account)?;
        let trust = self.notes.trust(account)?;
        if log.state().era == trust.era {
            return Some((Cow::Borrowed(log), trust));
        }
        let mut log = log.clone();
        log.view(&trust.era).ok()?;
        Some((Cow::Owned(log), trust))
    }

    /// Someone has got back in to their account since we have compared the digits.
    fn is_doubted(&self, account: &AccountId) -> bool {
        self.seen(account)
            .is_none_or(|(log, trust)| !eras(&log).is_subset(&trust.known))
    }

    /// Whether the digits were compared, and nobody has got back in to the account since.
    pub fn is_verified(&self, account: &AccountId) -> bool {
        self.notes
            .trust(account)
            .is_some_and(|trust| trust.verified)
            && !self.is_doubted(account)
    }

    /// Someone who isn't there yet.
    fn meet(
        &mut self,
        log: Log,
        state: PersonState,
        groups: &[&str],
        address: Option<&str>,
        now: u64,
    ) -> Result<()> {
        let account = log.account();
        let trust = Trust {
            verified: false,
            era: log.state().era,
            known: eras(&log),
            since: now,
        };
        let groups = groups.iter().map(|group| (*group).to_owned()).collect();
        let name = log.state().name.clone();
        let address = address.map(str::to_owned);
        self.notes.put_person(
            &Person {
                account,
                name,
                groups,
                contact: None,
                verified: false,
                state,
                address,
            },
            now,
        )?;
        self.notes.set_trust(&account, &trust, now)?;
        self.keep(log);
        self.follow();
        Ok(())
    }

    /// After pairing. Both have agreed, so whatever was before doesn't matter.
    pub fn met(&mut self, met: Met, groups: &[&str], now: u64) -> Result<()> {
        let account = met.account;
        if met.log.account() != account {
            return Err(Error::WrongAccount);
        }
        let era = met.log.state().era;
        let known = self
            .notes
            .person(&account)
            .filter(|_| self.notes.trust(&account).is_some());
        if let Some(mut person) = known {
            person.state = PersonState::Accepted;
            person
                .groups
                .extend(groups.iter().map(|group| (*group).to_owned()));
            self.notes.put_person(&person, now)?;
            self.keep(met.log);
            self.follow();
        } else {
            self.meet(met.log, PersonState::Accepted, groups, None, now)?;
        }
        if met.verified {
            self.logs
                .get_mut(&account)
                .ok_or(Error::UnknownDevice)?
                .view(&era)?;
            self.confirmed(&account, now);
        }
        self.in_a_group(&account, now)
    }

    /// In no group at all, someone could only ask us to be a contact again.
    fn in_a_group(&mut self, account: &AccountId, now: u64) -> Result<()> {
        match self.notes.person(account) {
            Some(person) if person.groups.is_empty() => self.notes.put_person(
                &Person {
                    groups: vec![FRIENDS.to_owned()],
                    ..person
                },
                now,
            ),
            _ => Ok(()),
        }
    }

    /// We have asked someone, by address.
    pub fn ask(&mut self, log: Log, address: &str, now: u64) -> Result<()> {
        let account = log.account();
        self.check_address(address, &account)?;
        let Some(person) = self.notes.person(&account) else {
            return self.meet(log, PersonState::Asked, &[], Some(address), now);
        };
        if person.state == PersonState::Blocked {
            return Err(Error::NotAllowed("this person is blocked"));
        }
        self.keep(log);
        self.follow();
        // If they have asked us, it still needs someone to accept that.
        self.notes.put_person(
            &Person {
                address: Some(address.to_owned()),
                ..person
            },
            now,
        )
    }

    /// Someone has asked us. If we had asked them, too, both want to.
    pub fn asks(&mut self, request: &Request, now: u64) -> Result<PersonState> {
        let account = request.account;
        if request.log.account() != account {
            return Err(Error::WrongAccount);
        }
        match self.notes.state(&account) {
            Some(PersonState::Blocked) => Ok(PersonState::Blocked),
            Some(state) => {
                self.add_log(request.log.clone(), now)?;
                if state == PersonState::Asked {
                    self.accept(&account, now)?;
                    return Ok(PersonState::Accepted);
                }
                Ok(state)
            }
            None => {
                self.meet(request.log.clone(), PersonState::Asks, &[], None, now)?;
                Ok(PersonState::Asks)
            }
        }
    }

    pub fn accept(&mut self, account: &AccountId, now: u64) -> Result<()> {
        match self.notes.state(account) {
            Some(PersonState::Blocked) | None => return Err(Error::NotAllowed("nobody has asked")),
            Some(PersonState::Accepted) => {}
            Some(_) => self.notes.set_state(account, PersonState::Accepted, now)?,
        }
        self.in_a_group(account, now)
    }

    pub fn block(&mut self, account: &AccountId, now: u64) -> Result<()> {
        if self.notes.state(account).is_none() {
            return Err(Error::NotAllowed("nobody knows this person"));
        }
        self.notes.set_state(account, PersonState::Blocked, now)
    }

    pub fn remove(&mut self, account: &AccountId, now: u64) {
        self.notes.remove_person(account, now);
        self.logs.remove(account);
    }

    /// An address that suddenly leads to somebody else. Their server could be anyone now.
    pub fn check_address(&self, address: &str, account: &AccountId) -> Result<()> {
        let is_that = |person: &Person| {
            person
                .address
                .as_ref()
                .is_some_and(|known| known.eq_ignore_ascii_case(address))
        };
        let is_other = self
            .notes
            .persons()
            .iter()
            .any(|person| is_that(person) && person.account != *account);
        if is_other {
            Err(Error::AddressChanged)
        } else {
            Ok(())
        }
    }

    /// Someone has compared the digits with them, and they are the same. All devices are fine that are in their account as we see it now.
    pub fn confirmed(&mut self, account: &AccountId, now: u64) {
        let Some(log) = self
            .logs
            .get(account)
            .filter(|_| self.notes.state(account).is_some())
        else {
            return;
        };
        let since = self.notes.trust(account).map_or(now, |trust| trust.since);
        let trust = Trust {
            verified: true,
            era: log.state().era,
            known: eras(log),
            since,
        };
        // Without space for it, they aren't verified, and nothing is lost.
        let _ = self.notes.set_trust(account, &trust, now);
    }

    /// Those with whom it would be time to compare the digits.
    pub fn unconfirmed(&self, now: u64) -> Vec<AccountId> {
        let persons = self
            .notes
            .persons()
            .into_iter()
            .filter(|person| person.state == PersonState::Accepted);
        let is_long = |account: &AccountId| {
            self.notes
                .trust(account)
                .is_some_and(|trust| now.saturating_sub(trust.since) >= REMIND)
        };
        persons
            .map(|person| person.account)
            .filter(|account| !self.is_verified(account) && is_long(account))
            .collect()
    }

    /// Who is at the other end. None for strangers, those that are blocked and those that we haven't accepted.
    pub fn who(&self, own: &Log, peer: &Peer) -> Option<Who> {
        if let Some(device) = own.state().by_peer(peer) {
            return Some(Who {
                device: device.id,
                person: own.account(),
                own: true,
                confirmed: false,
                shared: device.shared,
                doubted: false,
                groups: Vec::new(),
            });
        }
        let mut found = None;
        for person in self.notes.persons() {
            let Some((log, trust)) = self.seen(&person.account) else {
                continue;
            };
            let shared = match log.state().by_peer(peer) {
                Some(device) => device.shared,
                // An era that wasn't there when we compared the digits could be them, or somebody else.
                None => {
                    let Some(era) = log
                        .elsewhere(peer)
                        .filter(|era| eras(&log).contains(era) && !trust.known.contains(era))
                    else {
                        continue;
                    };
                    log.state_in(&era)
                        .and_then(|state| state.by_peer(peer))
                        .is_some_and(|device| device.shared)
                }
            };
            match person.state {
                PersonState::Blocked => return None,
                PersonState::Accepted if found.is_none() => {
                    let groups = person.groups.into_iter().map(|group| Membership {
                        group,
                        kind: Kind::List,
                        role: Role::Member,
                    });
                    found = Some(Who {
                        device: peer.device,
                        person: person.account,
                        own: false,
                        confirmed: false,
                        shared,
                        doubted: !eras(&log).is_subset(&trust.known),
                        groups: groups.collect(),
                    });
                }
                _ => {}
            }
        }
        found
    }
}

#[cfg(test)]
#[path = "people/tests.rs"]
mod tests;

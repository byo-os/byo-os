//! What is to be done with messages, whoever carries them. It has no clock, network or threads: times are given to it in
//! milliseconds since 1970, and packets go in and out.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use rusqlite::Result as Stored;

use crate::id::{Id, clean, is_reaction};
use crate::order::TOLERANCE;
use crate::people::Roster;
use crate::store::{Added, Message, Part, Stage, Store};
use crate::wire::{
    Answer, Event, File, LONGEST_TEXT, MOST_FILES, MOST_REFERENCES, Packet, Page, Place, Read,
    Since, What, Why,
};
use byo_kit::{tr, trn};

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;

/// A message that nobody has taken for so long won't arrive any more, as the mailbox doesn't keep it longer either.
const GIVEN_UP: i64 = 30 * DAY;
/// What can't be taken yet is kept for so long, and so much of it from one person.
const HELD: i64 = 7 * DAY;
const MOST_HELD: i64 = 200;
/// How many events of one device are taken on a day. Nobody writes that much.
const MOST_A_DAY: u32 = 5000;
/// What was written before that isn't news any more if another device of ours brings it.
const NEWS: i64 = 2 * DAY;
/// Someone is writing for so long after the last sign of it.
const WRITING: i64 = 8_000;
/// How many people can be shown as writing
const MOST_WRITING: usize = 1000;

/// Who has sent something. `byo-devices` has made sure of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sender {
    pub device: String,
    /// Nothing for our own devices
    pub person: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Tell others what one has read, and show what they have read
    pub receipts: bool,
    /// The same for whether someone is writing
    pub writing: bool,
}

/// How a message of one's own is
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Failed,
    Waiting,
    Sent,
    Delivered,
    Read,
}

impl State {
    pub fn word(self) -> &'static str {
        match self {
            Self::Failed => "failed",
            Self::Waiting => "waiting",
            Self::Sent => "sent",
            Self::Delivered => "delivered",
            Self::Read => "read",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Progress {
    pub state: Option<State>,
    pub reason: String,
    /// The people whose devices it waits for, or who can't get it
    pub people: Vec<String>,
}

pub struct Core {
    pub store: Store,
    pub roster: Roster,
    pub options: Options,
    /// Until when someone is writing, by conversation and person
    writing: BTreeMap<(String, String), i64>,
    /// Conversations that are different now
    changed: BTreeSet<String>,
    /// Messages of others that have just come
    news: Vec<String>,
    /// How many events each device has sent on a day
    counts: HashMap<String, (i64, u32)>,
    /// Own devices that may have something new
    pull: BTreeSet<String>,
}

fn problem(e: rusqlite::Error) -> String {
    tracing::error!("the messages can't be changed: {e}");
    tr!("The message couldn’t be saved on this device.").to_owned()
}

/// What an event is without what only own devices need to know
fn for_others(event: Event) -> Event {
    Event {
        by: String::new(),
        to: Vec::new(),
        ..event
    }
}

impl Core {
    pub fn new(store: Store) -> Self {
        Self {
            store,
            roster: Roster::default(),
            options: Options {
                receipts: true,
                writing: true,
            },
            writing: BTreeMap::new(),
            changed: BTreeSet::new(),
            news: Vec::new(),
            counts: HashMap::new(),
            pull: BTreeSet::new(),
        }
    }

    pub fn take_changed(&mut self) -> BTreeSet<String> {
        std::mem::take(&mut self.changed)
    }

    pub fn take_news(&mut self) -> Vec<String> {
        std::mem::take(&mut self.news)
    }

    // -- Writing --------------------------------------------------------------------------------

    /// Who gets what is written in a conversation now, or why nobody does
    fn receivers(&self, talk: &str) -> Result<BTreeSet<String>, String> {
        if !self.roster.is_ready || self.roster.this().is_none() {
            return Err(tr!("This device isn’t connected to an account yet.").into());
        }
        let all = self.roster.audience(talk);
        if !all.is_empty() {
            return Ok(all);
        }
        Err(match Place::of(talk) {
            Some(Place::Group(id)) if self.roster.groups.contains_key(&id) => {
                tr!("Nobody else is in this group yet.").into()
            }
            Some(Place::Group(_)) => tr!("You aren’t in this group anymore.").into(),
            Some(Place::With(id)) if self.roster.is_blocked(&id) => {
                tr!("You have blocked {person}.", person = self.name(&id))
            }
            Some(Place::With(id)) => tr!(
                "{person} isn’t one of your contacts.",
                person = self.name(&id)
            ),
            None => tr!("This conversation doesn’t exist.").into(),
        })
    }

    pub fn can_write(&self, talk: &str) -> bool {
        self.receivers(talk).is_ok()
    }

    pub fn write(
        &mut self,
        talk: &str,
        text: &str,
        files: Vec<File>,
        reply: Option<&str>,
        now: i64,
    ) -> Result<String, String> {
        let to = self.receivers(talk)?;
        let text = checked(text)?;
        if text.trim().is_empty() && files.is_empty() {
            return Err(tr!("The message is empty.").into());
        }
        if files.len() > MOST_FILES {
            return Err(trn!(
                "A message can have up to {count} file.",
                "A message can have up to {count} files.",
                MOST_FILES
            ));
        }
        let reply = reply.filter(|r| r.parse::<Id>().is_ok()).map(str::to_owned);
        let id = self.make(talk, What::Text { text, files, reply }, &to, now)?;
        self.mark_read(talk, &id);
        Ok(id)
    }

    /// A message of one's own that still can be changed, and who has got it and is still there
    fn own(&self, id: &str) -> Result<(Message, BTreeSet<String>), String> {
        let message = self.known(id)?;
        if !message.0.author.is_empty() {
            return Err(tr!("Only messages of your own can be changed.").into());
        }
        Ok(message)
    }

    fn known(&self, id: &str) -> Result<(Message, BTreeSet<String>), String> {
        let message = self.store.message(id).map_err(problem)?;
        let event = self.store.event(id).map_err(problem)?;
        let found = message.filter(|m| !m.is_gone).zip(event);
        let (message, event) = found.ok_or(tr!("This message doesn’t exist anymore."))?;
        // It is only for those who know the message, and are still there.
        let mut to = self.roster.audience(&message.talk);
        to.retain(|p| event.to.contains(p));
        Ok((message, to))
    }

    pub fn edit(&mut self, id: &str, text: &str, now: i64) -> Result<(), String> {
        let (message, to) = self.own(id)?;
        let text = checked(text)?;
        if text.trim().is_empty() && message.files.is_empty() {
            return Err(tr!("The message is empty.").into());
        }
        if text == message.text {
            return Ok(());
        }
        let of = id.to_owned();
        self.make(&message.talk, What::Edit { of, text }, &to, now)
            .map(drop)
    }

    pub fn delete(&mut self, id: &str, now: i64) -> Result<(), String> {
        let (message, to) = self.own(id)?;
        let what = What::Delete { of: id.to_owned() };
        self.make(&message.talk, what, &to, now).map(drop)
    }

    /// Add a reaction, or take it back.
    pub fn react(&mut self, id: &str, with: &str, gone: bool, now: i64) -> Result<(), String> {
        let (message, to) = self.known(id)?;
        if !is_reaction(with) {
            return Err(tr!("This can’t be a reaction.").into());
        }
        let all = self.store.reactions(id).map_err(problem)?;
        let is_there = all.iter().any(|(p, s)| p.is_empty() && s == with);
        if is_there != gone {
            return Ok(());
        }
        let what = What::React {
            of: id.to_owned(),
            with: with.to_owned(),
            gone,
        };
        self.make(&message.talk, what, &to, now).map(drop)
    }

    /// Something of our own, for all devices of these people and our other ones
    fn make(
        &mut self,
        talk: &str,
        what: What,
        to: &BTreeSet<String>,
        now: i64,
    ) -> Result<String, String> {
        let this = self
            .roster
            .this()
            .ok_or(tr!("This device isn’t connected to an account yet."))?;
        let place = Place::of(talk).ok_or(tr!("This conversation doesn’t exist."))?;
        let this = this.to_owned();
        let roster = &self.roster;
        let id = self.store.change(|store| {
            let id = Id::new(&this, store.next_counter(now)?);
            let event = Event {
                id: id.to_string(),
                place,
                time: now,
                after: store.heads(talk, MOST_REFERENCES)?,
                by: String::new(),
                to: to.iter().cloned().collect(),
                what,
            };
            store.add(&id, &event, now)?;
            for person in to {
                post(store, roster, &event.id, person, now)?;
            }
            for device in roster.own_others() {
                store.post(&event.id, "", device, now)?;
            }
            Ok(event.id)
        });
        self.changed.insert(talk.to_owned());
        id.map_err(problem)
    }

    pub fn retry(&mut self, id: &str, now: i64) -> Result<(), String> {
        let message = self.store.message(id).map_err(problem)?;
        let message = message.ok_or(tr!("This message doesn’t exist anymore."))?;
        self.receivers(&message.talk)?;
        self.store.retry(id, now).map_err(problem)?;
        self.sort_copies(now).map_err(problem)?;
        self.changed.insert(message.talk);
        Ok(())
    }

    /// Someone has read up to a message, here.
    pub fn mark_read(&mut self, talk: &str, id: &str) {
        let receipts = self.options.receipts;
        let roster = &self.roster;
        let done = self.store.change(|store| {
            if !store.mark(talk, "", id)? {
                return Ok(false);
            }
            let own = roster.own_others().map(str::to_owned);
            let mut devices: Vec<String> = own.collect();
            if receipts {
                let people = roster.audience(talk);
                let theirs = people.iter().flat_map(|p| roster.devices_of(p));
                devices.extend(theirs.map(str::to_owned));
            }
            for device in devices {
                store.add_errand(&device, "read", talk, id)?;
            }
            Ok(true)
        });
        if done.map_err(problem) == Ok(true) {
            self.changed.insert(talk.to_owned());
        }
    }

    // -- People ---------------------------------------------------------------------------------

    pub fn name(&self, id: &str) -> String {
        if self.roster.people.contains_key(id) {
            return self.roster.name(id);
        }
        let known = self.store.name(id).ok().flatten();
        known.unwrap_or_else(|| self.roster.name(id))
    }

    pub fn title(&self, talk: &str) -> String {
        let title = self.roster.title(talk);
        let known = || {
            let place = Place::of(talk)?;
            self.store.name(place.id()).ok().flatten()
        };
        title
            .or_else(known)
            .unwrap_or_else(|| tr!("Former Conversation").to_owned())
    }

    /// Devices, people or groups are different.
    pub fn set_roster(&mut self, roster: Roster, now: i64) {
        if roster == self.roster {
            return;
        }
        let old = std::mem::replace(&mut self.roster, roster);
        let was_online = |id: &String| old.devices.get(id).is_some_and(|d| d.is_online);
        let devices = self.roster.devices.iter();
        let back = devices.filter(|(id, d)| d.is_online && !d.is_this && !was_online(id));
        let back: Vec<_> = back.map(|(id, d)| (id.clone(), d.is_own)).collect();
        for (device, is_own) in back {
            if is_own {
                self.pull.insert(device.clone());
            }
            let _ = self.store.hurry(&device).map_err(problem);
        }
        // All of it could be different, such as names.
        self.changed.extend(self.store.talks().unwrap_or_default());
        self.changed.extend(self.roster.talks());
        // While `byo-devices` starts, nothing is known. That doesn't mean that everyone has left.
        if self.roster.is_ready {
            let done = self.keep_names().and_then(|()| self.sort_copies(now));
            let _ = done.map_err(problem);
            self.take_held(now);
        }
    }

    fn keep_names(&mut self) -> Stored<()> {
        let roster = &self.roster;
        self.store.change(|store| {
            for (id, group) in &roster.groups {
                store.set_name(id, &group.name)?;
                for (person, name) in &group.members {
                    store.set_name(person, name)?;
                }
            }
            for (id, person) in &roster.people {
                store.set_name(id, &person.name)?;
            }
            Ok(())
        })
    }

    /// Give what isn't delivered yet to the devices that there are now.
    fn sort_copies(&mut self, now: i64) -> Stored<()> {
        let roster = &self.roster;
        let blocked = |person: &str| match roster.is_blocked(person) {
            true => tr!("They are blocked."),
            false => tr!("They aren’t one of your contacts anymore."),
        };
        self.store.change(|store| {
            let mut left: BTreeMap<(String, String), usize> = BTreeMap::new();
            for (event, person, device, talk) in store.open_copies()? {
                if person.is_empty() {
                    if !roster.own_others().any(|d| d == device) {
                        store.drop_copy(&event, "", &device)?;
                    }
                    continue;
                }
                let is_there = roster.audience(&talk).contains(&person);
                match Place::of(&talk) {
                    // Whoever has left gets nothing any more.
                    Some(Place::Group(id)) if !is_there && roster.groups.contains_key(&id) => {
                        store.drop_copy(&event, &person, &device)?;
                        continue;
                    }
                    Some(Place::With(id)) if !is_there && roster.people.contains_key(&id) => {
                        store.sent(&event, &device, Stage::Failed, 0, blocked(&id))?;
                        continue;
                    }
                    _ => {}
                }
                let count = left.entry((event.clone(), person.clone())).or_default();
                match roster.devices_of(&person).contains(&device.as_str()) {
                    true => *count += 1,
                    false => store.drop_copy(&event, &person, &device)?,
                }
            }
            // All devices that were to get it are gone, but there can be others.
            let none = left.into_iter().filter(|(_, count)| *count == 0);
            for ((event, person), _) in none {
                let is_delivered =
                    |c: &crate::store::Outgoing| c.person == person && c.state == Stage::Delivered;
                if !store.copies(&event)?.iter().any(is_delivered) {
                    post(store, roster, &event, &person, now)?;
                }
            }
            store.keep_errands(&roster.devices.keys().map(String::as_str).collect())
        })
    }

    // -- Going out ------------------------------------------------------------------------------

    /// Devices that something is there for
    pub fn wanted(&self) -> BTreeSet<String> {
        let mut all = self.store.wanted().unwrap_or_default();
        all.extend(self.pull.iter().cloned());
        all.retain(|d| self.roster.devices.contains_key(d));
        all
    }

    /// What a device should get now. `is_direct` is whether it can be reached, and not only its mailbox.
    pub fn packet(&mut self, device: &str, is_direct: bool, now: i64) -> Option<Packet> {
        let is_own = self.roster.devices.get(device)?.is_own;
        let packet = self.pack(device, is_own, is_direct, now).map_err(problem);
        packet.ok().filter(|p| !p.is_empty())
    }

    fn pack(&self, device: &str, is_own: bool, is_direct: bool, now: i64) -> Stored<Packet> {
        let mut events = self.store.due(device, is_direct, now)?;
        if !is_own {
            events = events.into_iter().map(for_others).collect();
        }
        let read = self.store.errands(device, "read")?.into_iter();
        let read = read.filter_map(|(talk, to)| {
            let by = String::new();
            Place::of(&talk).map(|place| Read { place, to, by })
        });
        let got = self.store.errands(device, "got")?.into_iter();
        let history = match is_own && is_direct && self.pull.contains(device) {
            true => {
                let (epoch, after) = self.store.since(device)?;
                Some(Since { epoch, after })
            }
            false => None,
        };
        Ok(Packet {
            events,
            read: read.collect(),
            got: got.map(|(id, _)| id).collect(),
            writing: None,
            history,
        })
    }

    /// The other side has answered.
    pub fn answered(&mut self, device: &str, packet: &Packet, answer: Answer, now: i64) {
        let name = self.roster.device_name(device);
        let done = self.store.change(|store| {
            for event in &packet.events {
                let refused = answer.refused.iter().find(|(id, _)| *id == event.id);
                let hour = now + 60 * MINUTE;
                match refused {
                    _ if answer.taken.contains(&event.id) => {
                        store.sent(&event.id, device, Stage::Delivered, 0, "")?;
                    }
                    Some((_, Why::Never)) => {
                        let reason = match &name {
                            Some(device) => tr!("“{device}” didn’t accept it.", device),
                            None => tr!("The other device didn’t accept it.").to_owned(),
                        };
                        store.sent(&event.id, device, Stage::Failed, 0, &reason)?;
                    }
                    Some((_, Why::Later)) => {
                        store.sent(&event.id, device, Stage::Waiting, now + 5 * MINUTE, "")?;
                    }
                    None => store.sent(&event.id, device, Stage::Waiting, hour, "")?,
                }
            }
            store.raise_counter(answer.highest.min(now + DAY))?;
            end_errands(store, device, packet)
        });
        let _ = done.map_err(problem);
        self.touch(&packet.events);
        if let (Some(since), Some(page)) = (&packet.history, answer.history) {
            self.take_history(device, since, page, now);
        }
    }

    /// A packet is in the mailbox now.
    pub fn posted(&mut self, device: &str, packet: &Packet, now: i64) {
        let done = self.store.change(|store| {
            for event in &packet.events {
                // If the device can be reached before it has said that it got it, it gets it again.
                store.sent(&event.id, device, Stage::Sent, now + MINUTE, "")?;
            }
            end_errands(store, device, packet)
        });
        let _ = done.map_err(problem);
        self.touch(&packet.events);
    }

    fn touch(&mut self, events: &[Event]) {
        self.changed.extend(events.iter().map(|e| e.place.talk()));
    }

    /// What is only done from time to time
    pub fn tidy(&mut self, now: i64) {
        let reason = tr!("It couldn’t be delivered within 30 days.");
        let done = self.store.change(|store| {
            let count = store.give_up(now - GIVEN_UP, reason)?;
            for (event, _, since) in store.held()? {
                if since < now - HELD {
                    store.let_go(&event.id)?;
                }
            }
            Ok(count)
        });
        if done.map_err(problem).is_ok_and(|count| count > 0) {
            self.changed.extend(self.store.talks().unwrap_or_default());
        }
        self.counts.retain(|_, (day, _)| *day == now / DAY);
    }

    // -- Coming in ------------------------------------------------------------------------------

    /// Which conversation something of another person belongs to, if it may be there now
    fn place_of(&self, person: &str, place: &Place) -> Result<Place, Why> {
        match place {
            Place::Group(id) => match self.roster.groups.get(id) {
                Some(group) if group.members.contains_key(person) => Ok(place.clone()),
                // They may have joined just now, and we don't know yet.
                _ => Err(Why::Later),
            },
            Place::With(_) => match self.roster.people.get(person) {
                Some(p) if p.is_accepted || p.is_blocked => Ok(Place::With(person.to_owned())),
                _ => Err(Why::Later),
            },
        }
    }

    /// Whether a device may still send something today
    fn has_room(&mut self, device: &str, now: i64) -> bool {
        let count = self.counts.entry(device.to_owned()).or_default();
        if count.0 != now / DAY {
            *count = (now / DAY, 0);
        }
        count.1 += 1;
        count.1 <= MOST_A_DAY
    }

    /// Take a packet. `is_letter` is whether it was in the mailbox, so whoever has sent it doesn't get the answer.
    pub fn receive(&mut self, from: &Sender, packet: Packet, is_letter: bool, now: i64) -> Answer {
        if !packet.is_possible() || !self.roster.is_ready {
            return Answer::default();
        }
        let is_own = from.person.is_empty();
        // Not all that belong to the account may know everything, see [`Roster::read`].
        if is_own && !self.roster.own_others().any(|d| d == from.device) {
            return Answer::default();
        }
        let mut answer = Answer::default();
        let (mut events, mut held) = (Vec::new(), Vec::new());
        for event in packet.events {
            let Some((id, mut event)) = event.check() else {
                continue;
            };
            if id.device != from.device {
                answer.refused.push((event.id, Why::Never));
                continue;
            }
            if is_own {
                if event.by.is_empty() {
                    events.push((id, event));
                } else {
                    answer.refused.push((event.id, Why::Never));
                }
                continue;
            }
            if !self.has_room(&from.device, now) {
                answer.refused.push((event.id, Why::Later));
                continue;
            }
            match self.place_of(&from.person, &event.place) {
                // They shouldn't notice.
                Ok(_) if self.roster.is_blocked(&from.person) => answer.taken.push(event.id),
                Ok(place) => {
                    event.to = self.roster.members(&place.talk()).into_iter().collect();
                    event.by = from.person.clone();
                    event.place = place;
                    events.push((id, event));
                }
                Err(Why::Later) if is_letter => held.push(event),
                Err(why) => answer.refused.push((event.id, why)),
            }
        }
        let stored = self.store.change(|store| {
            let mut new = Vec::new();
            for event in &held {
                if store.hold(event, &from.person, now, MOST_HELD)? {
                    answer.taken.push(event.id.clone());
                } else {
                    answer.refused.push((event.id.clone(), Why::Later));
                }
            }
            for (id, event) in &events {
                match store.add(id, event, now)? {
                    Added::Taken => {
                        answer.refused.push((event.id.clone(), Why::Never));
                        continue;
                    }
                    Added::New => new.push(event),
                    Added::Known => {}
                }
                answer.taken.push(event.id.clone());
                if is_letter {
                    store.add_errand(&from.device, "got", &event.id, "")?;
                }
            }
            store.settle()?;
            for id in packet.got.iter().filter(|id| id.parse::<Id>().is_ok()) {
                store.sent(id, &from.device, Stage::Delivered, 0, "")?;
            }
            answer.highest = store.highest(&from.device)?;
            Ok(new)
        });
        let new = match stored {
            Ok(new) => new,
            Err(e) => {
                problem(e);
                return Answer::default();
            }
        };
        for event in new {
            self.changed.insert(event.place.talk());
            self.writing.remove(&(event.place.talk(), event.by.clone()));
            if !is_own && matches!(event.what, What::Text { .. }) {
                self.news.push(event.id.clone());
            }
        }
        for id in &packet.got {
            if let Ok(Some(event)) = self.store.event(id) {
                self.changed.insert(event.place.talk());
            }
        }
        for read in packet.read {
            self.others_read(from, read);
        }
        if let Some(place) = packet.writing
            && !is_own
            && self.options.writing
            && !self.roster.is_blocked(&from.person)
            && let Ok(place) = self.place_of(&from.person, &place)
            && self.writing.len() < MOST_WRITING
        {
            let key = (place.talk(), from.person.clone());
            self.writing.insert(key, now + WRITING);
            self.changed.insert(place.talk());
        }
        if let Some(since) = packet.history.filter(|_| is_own && !is_letter) {
            answer.history = self.history(&since).map_err(problem).ok();
        }
        answer
    }

    fn others_read(&mut self, from: &Sender, read: Read) {
        let is_own = from.person.is_empty();
        if read.to.parse::<Id>().is_err() {
            return;
        }
        let (place, by) = match is_own {
            true if read.by.is_empty() && Place::of(&read.place.talk()).is_some() => {
                (read.place, "")
            }
            // What it says of others comes with the history.
            true => return,
            false if !self.options.receipts => return,
            false => match self.place_of(&from.person, &read.place) {
                Ok(place) => (place, from.person.as_str()),
                Err(_) => return,
            },
        };
        let talk = place.talk();
        if self.store.mark(&talk, by, &read.to).map_err(problem) == Ok(true) {
            self.changed.insert(talk);
        }
    }

    /// Look again at what couldn't be taken before.
    fn take_held(&mut self, now: i64) {
        let held = self.store.held().unwrap_or_default();
        for (event, person, _) in held {
            if self.place_of(&person, &event.place).is_err() {
                continue;
            }
            let id = event.id.clone();
            let Some(device) = id.parse::<Id>().ok().map(|id| id.device) else {
                continue;
            };
            let packet = Packet {
                events: vec![event],
                ..Packet::default()
            };
            let from = Sender { device, person };
            let answer = self.receive(&from, packet, true, now);
            if !answer.taken.is_empty() || answer.refused.iter().any(|(_, why)| *why == Why::Never)
            {
                let _ = self.store.let_go(&id).map_err(problem);
            }
        }
    }

    // -- Own devices ----------------------------------------------------------------------------

    /// What another device of ours hasn't got yet
    fn history(&self, since: &Since) -> Stored<Page> {
        let is_same = since.epoch == self.store.epoch()?;
        self.store
            .page(if is_same { since.after.max(0) } else { 0 })
    }

    fn take_history(&mut self, device: &str, since: &Since, page: Page, now: i64) {
        let is_same = page.epoch == since.epoch;
        // It has to go on, or this would never end.
        let goes_on = page.more && (!is_same || page.next > since.after);
        if !goes_on {
            self.pull.remove(device);
        }
        let mut talks = BTreeSet::new();
        let mut recent = Vec::new();
        let done = self.store.change(|store| {
            for event in page.events {
                if let Some((id, event)) = event.check()
                    && store.add(&id, &event, now)? == Added::New
                {
                    talks.insert(event.place.talk());
                    let is_text = matches!(event.what, What::Text { .. });
                    if is_text && !event.by.is_empty() && event.time > now - NEWS {
                        recent.push(event.id);
                    }
                }
            }
            store.settle()?;
            for read in page.read {
                let is_fine = read.to.parse::<Id>().is_ok()
                    && Place::of(&read.place.talk()).is_some()
                    && (read.by.is_empty() || crate::id::is_name(&read.by));
                if is_fine && store.mark(&read.place.talk(), &read.by, &read.to)? {
                    talks.insert(read.place.talk());
                }
            }
            store.set_since(device, &page.epoch, page.next)
        });
        if done.map_err(problem).is_err() {
            self.pull.remove(device);
            return;
        }
        // It can be here before it comes from whoever has written it.
        for id in recent {
            let message = self.store.message(&id).ok().flatten();
            let is_unread = message.is_some_and(|m| {
                let read = self.store.read_to(&m.talk).unwrap_or_default().remove("");
                read.is_none_or(|read| read < m.spot)
            });
            if is_unread {
                self.news.push(id);
            }
        }
        self.changed.extend(talks);
    }

    // -- What is shown --------------------------------------------------------------------------

    /// Who is writing in a conversation
    pub fn who_writes(&self, talk: &str) -> Vec<String> {
        let all = self.writing.keys().filter(|(t, _)| t == talk);
        all.map(|(_, person)| person.clone()).collect()
    }

    /// Forget who isn't writing any more. Returns when to look again.
    pub fn end_writing(&mut self, now: i64) -> Option<i64> {
        let changed = &mut self.changed;
        self.writing.retain(|(talk, _), until| {
            if *until <= now {
                changed.insert(talk.clone());
            }
            *until > now
        });
        self.writing.values().min().copied()
    }

    /// When a message was written, as far as that can be believed
    pub fn time_of(&self, message: &Message) -> i64 {
        let sorted = message.spot.0;
        if self.roster.this() == Some(message.spot.1.as_str()) {
            message.claimed
        } else if message.claimed > message.received + TOLERANCE {
            message.received
        } else if sorted > message.claimed + TOLERANCE {
            sorted.min(message.received)
        } else {
            message.claimed
        }
    }

    /// Who has read at least up to a message
    pub fn read_by(&self, message: &Message) -> Vec<String> {
        if !self.options.receipts {
            return Vec::new();
        }
        let all = self.store.read_to(&message.talk).unwrap_or_default();
        let all = all
            .into_iter()
            .filter(|(p, spot)| !p.is_empty() && *spot >= message.spot);
        all.map(|(person, _)| person).collect()
    }

    /// How a message of one's own is
    pub fn progress(&self, message: &Message) -> Progress {
        if !message.author.is_empty() {
            return Progress::default();
        }
        let copies = self.store.copies(&message.id).unwrap_or_default();
        let mut people: BTreeMap<&str, (Stage, &str)> = BTreeMap::new();
        for copy in &copies {
            let best = people
                .entry(copy.person.as_str())
                .or_insert((copy.state, copy.reason.as_str()));
            if copy.state > best.0 {
                *best = (copy.state, copy.reason.as_str());
            }
        }
        let read = self.read_by(message);
        let is_read = |person: &str| read.iter().any(|r| r == person);
        people.retain(|person, _| !is_read(person));
        let is_ours = self.roster.this() == Some(message.spot.1.as_str());
        let Some((worst, reason)) = people.values().min_by_key(|(stage, _)| *stage).copied() else {
            let state = match (read.is_empty(), is_ours) {
                (false, _) => Some(State::Read),
                (true, true) => Some(State::Delivered),
                // Only the device that has sent it knows.
                (true, false) => None,
            };
            return Progress {
                state,
                ..Progress::default()
            };
        };
        let state = match worst {
            Stage::Failed => State::Failed,
            Stage::Waiting => State::Waiting,
            Stage::Sent => State::Sent,
            Stage::Delivered => State::Delivered,
        };
        let worst = people.iter().filter(|(_, (stage, _))| *stage == worst);
        Progress {
            state: Some(state),
            reason: reason.to_owned(),
            people: worst.map(|(person, _)| (*person).to_owned()).collect(),
        }
    }

    pub fn messages(
        &self,
        talk: &str,
        part: &Part,
        most: usize,
    ) -> Result<(Vec<Message>, bool), String> {
        self.store.messages(talk, part, most).map_err(problem)
    }
}

fn checked(text: &str) -> Result<String, String> {
    let text = clean(text);
    if text.len() > LONGEST_TEXT {
        return Err(tr!("The message is too long. Send it as a file instead.").into());
    }
    Ok(text)
}

/// Have an event go to all devices of a person. If there are none now, it waits for one.
fn post(store: &Store, roster: &Roster, event: &str, person: &str, now: i64) -> Stored<()> {
    let devices = roster.devices_of(person);
    if devices.is_empty() {
        return store.post(event, person, "", now);
    }
    let mut all = devices.into_iter();
    all.try_for_each(|device| store.post(event, person, device, now))
}

fn end_errands(store: &Store, device: &str, packet: &Packet) -> Stored<()> {
    for read in &packet.read {
        store.end_errand(device, "read", &read.place.talk(), &read.to)?;
    }
    for id in &packet.got {
        store.end_errand(device, "got", id, "")?;
    }
    Ok(())
}

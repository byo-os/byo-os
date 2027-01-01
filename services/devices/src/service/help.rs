//! Help while someone is here: another person sees or controls this screen until one of both ends it, and can ask for administrator access, which
//! only someone here can give. See “Help and management” in `CONNECTED.md`.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::val;
use byo_kit::page::flag_if;
use byo_kit::props::get;
use byo_kit::{tr, trc};
use byo_link::elevation::{By, Did, For, LONGEST, PATIENCE, Session};
use byo_link::grants::{Answer, Feature, Who};
use byo_link::people::PersonState;
use byo_link::{AccountId, DeviceId, TransportId};

use super::objects::All;
use super::questions::{About, settings};
use super::talk::Say;
use super::{Service, now};
use crate::clock;

type Answered = Result<Vec<Prop>, &'static str>;

/// How many can help at once, and how many devices are asked
const MOST: usize = 4;
const MOST_ASKED: usize = 10;
/// How long to wait for an answer
const WAITING: Duration = Duration::from_secs(600);
/// How long the connection can be gone, and how long nobody has to look
const GONE: Duration = Duration::from_secs(120);
const UNUSED: Duration = Duration::from_secs(300);
/// How long someone stays connected who has only helped
const LEAVING: Duration = Duration::from_secs(5);
/// The program that shows the screen
const VIEWER: &str = "apps:byo-remote-desktop";
/// All of what is marked as from elsewhere comes from this seat.
const SEAT: &str = "compositor:seat";

#[derive(Default)]
pub(super) struct Work {
    all: BTreeMap<u64, Help>,
    /// When each elevation ends: by the steady clock, and what others are told
    ends: BTreeMap<Session, (u64, u64)>,
    /// Those whose help is over. They still have to hear of it.
    leaving: Vec<(AccountId, Instant)>,
}

struct Help {
    person: AccountId,
    /// Nobody has agreed yet without it.
    device: Option<(TransportId, DeviceId)>,
    /// We help them.
    is_giver: bool,
    /// Someone here has agreed to that as well, once they wanted it.
    control: bool,
    /// The one who helps has heard that they can begin, or was told to.
    is_active: bool,
    /// The devices that show a question about it
    asked: BTreeSet<TransportId>,
    /// For administrator access
    session: Session,
    /// The program that has asked for that
    seq: Option<u64>,
    since: Instant,
    /// When they were connected, and when someone has looked
    there: Instant,
    used: Instant,
}

impl Help {
    fn is_with(&self, key: &TransportId) -> bool {
        self.device.is_some_and(|(k, _)| k == *key)
    }

    /// They see this screen, and nobody was asked for more yet.
    fn only_looks(&self, person: &AccountId, device: &DeviceId) -> bool {
        let is_theirs = self.person == *person && self.device.is_some_and(|(_, d)| d == *device);
        is_theirs && !self.is_giver && self.is_active && !self.control
    }
}

impl Service {
    // -- Beginning -------------------------------------------------------------------------------------------------------

    fn add_help(
        &mut self,
        person: AccountId,
        device: Option<(TransportId, DeviceId)>,
        is_giver: bool,
    ) -> u64 {
        let session = self.manage.new_session();
        let time = Instant::now();
        let help = Help {
            person,
            device,
            is_giver,
            control: false,
            is_active: false,
            asked: BTreeSet::new(),
            session,
            seq: None,
            since: time,
            there: time,
            used: time,
        };
        let number = self.number();
        self.help.all.insert(number, help);
        self.dirty.shown = true;
        self.dirty.network = true;
        number
    }

    pub(super) fn get_help(&mut self, seq: u64, props: &[Prop]) {
        const KIND: &str = "get-help";
        if !self.is_ready() || self.kept.is_paused {
            return self.fail(KIND, seq, "not-ready");
        }
        if self.help.all.len() >= MOST {
            return self.fail(KIND, seq, "busy");
        }
        if get(props, "way") == Some("code") {
            return self.help_with_code(seq);
        }
        let Some(person) = self.person(props).filter(|p| !self.is_own(p)) else {
            return self.fail(KIND, seq, "unknown");
        };
        if self.help.all.values().any(|h| h.person == person) {
            return self.fail(KIND, seq, "busy");
        }
        let mut there = Vec::new();
        for key in self.talking() {
            if let Some(who) = self.who_is(&key).filter(|w| w.person == person) {
                there.push((key, who));
            }
        }
        if there.is_empty() {
            return self.fail(KIND, seq, "offline");
        }
        there.retain(|(_, who)| self.may_help(who));
        there.truncate(MOST_ASKED);
        if there.is_empty() {
            return self.fail(KIND, seq, "not-allowed");
        }
        let number = self.add_help(person, None, false);
        for (key, _) in there {
            self.say(&key, &Say::WantHelp { number });
            if let Some(help) = self.help.all.get_mut(&number) {
                help.asked.insert(key);
            }
        }
        self.respond(KIND, seq, &[]);
    }

    /// What adults have decided counts here, too.
    fn may_help(&self, who: &Who) -> bool {
        !who.doubted && !who.shared && self.at_least(who, Feature::Screen) != Answer::Never
    }

    /// Someone needs help.
    fn help_wanted(&mut self, key: &TransportId, who: &Who, number: u64) {
        let is_asked = |q: &super::questions::Question| match &q.about {
            About::Help { key: other, .. } => {
                *other == *key || self.who_is(other).is_some_and(|w| w.person == who.person)
            }
            _ => false,
        };
        let questions = self.questions.values();
        let count = questions
            .filter(|q| matches!(q.about, About::Help { .. }))
            .count();
        let is_busy = self.questions.values().any(is_asked) || count >= MOST;
        if is_busy || self.help.all.len() >= MOST || who.doubted {
            return self.say(key, &Say::NoHelp { number });
        }
        self.ask(About::Help { key: *key, number });
    }

    pub(super) fn answer_help(&mut self, key: &TransportId, number: u64, is_yes: bool) {
        let who = self.who_is(key).filter(|_| is_yes);
        let Some(who) = who.filter(|_| self.help.all.len() < MOST) else {
            return self.say(key, &Say::NoHelp { number });
        };
        self.add_help(who.person, Some((*key, who.device)), true);
        self.say(key, &Say::GiveHelp { number });
    }

    fn help_given(&mut self, key: &TransportId, who: &Who, number: u64) {
        let is_there = |h: &Help| !h.is_giver && h.is_active && h.is_with(key);
        if self.help.all.values().any(is_there) {
            // They have used a code, and may have missed that they can begin.
            return self.greet_help(key);
        }
        let is_asked = |h: &&mut Help| h.device.is_none() && h.asked.contains(key);
        let help = self.help.all.get_mut(&number).filter(is_asked);
        let Some(help) = help.filter(|h| h.person == who.person) else {
            return self.say(key, &Say::HelpOver);
        };
        help.device = Some((*key, who.device));
        help.is_active = true;
        help.there = Instant::now();
        help.used = Instant::now();
        let asked = std::mem::take(&mut help.asked);
        for other in asked.iter().filter(|k| *k != key) {
            self.say(other, &Say::HelpOver);
        }
        self.say(key, &Say::HelpReady);
        self.dirty.shown = true;
        self.greet_all();
    }

    fn help_refused(&mut self, key: &TransportId, number: u64) {
        let Some(help) = self.help.all.get_mut(&number) else {
            return;
        };
        if help.device.is_none() && help.asked.remove(key) && help.asked.is_empty() {
            let person = help.person;
            self.end_help(number);
            self.nobody_helps(&person);
        }
    }

    fn nobody_helps(&mut self, person: &AccountId) {
        let name = self.name_of_person(person);
        // Translators: Stands in for the name of a person
        let name = name.unwrap_or_else(|| trc!("person", "Unknown").into());
        let title = tr!("“{name}” can’t help now", name);
        self.notify_about(
            &settings("people"),
            &title,
            tr!("You can ask someone else."),
        );
    }

    /// Both have the same code, and someone who needs help has agreed. `is_new`: they only know each other for this.
    pub(super) fn help_paired(
        &mut self,
        person: AccountId,
        device: (TransportId, DeviceId),
        is_giver: bool,
    ) {
        let number = self.add_help(person, Some(device), is_giver);
        self.greet_all();
        if is_giver {
            return self.say(&device.0, &Say::GiveHelp { number });
        }
        if let Some(help) = self.help.all.get_mut(&number) {
            help.is_active = true;
        }
        self.greet_help(&device.0);
    }

    /// They aren't a contact, and only stay for as long as this takes.
    pub(super) fn keep_helper(&mut self, person: &AccountId) {
        let Some(mut known) = self.people.notes.person(person) else {
            return;
        };
        // They get nothing but this.
        known.groups.clear();
        if let Err(e) = self.people.notes.put_person(&known, clock::wall() + 1) {
            tracing::warn!("a person can't be changed: {e}");
        }
        self.kept.helpers.insert(*person);
        self.dirty.kept = true;
    }

    pub(super) fn is_blocked(&self, person: &AccountId) -> bool {
        let known = self.people.notes.person(person);
        known.is_some_and(|p| p.state == PersonState::Blocked)
    }

    /// On each connection, as one may have been lost in between
    pub(super) fn greet_help(&self, key: &TransportId) {
        let is_it = |h: &&Help| !h.is_giver && h.is_active && h.is_with(key);
        if self.help.all.values().any(|h| is_it(&h)) {
            self.say(key, &Say::HelpReady);
        }
    }

    /// They let us in.
    fn help_ready(&mut self, key: &TransportId) {
        let is_it = |h: &&mut Help| h.is_giver && h.is_with(key);
        let Some(help) = self.help.all.values_mut().find(is_it) else {
            // It was ended here while they were away, unless we are about to hear that both have the same code.
            if !self.has_open_help() {
                self.say(key, &Say::HelpOver);
            }
            return;
        };
        if help.is_active {
            return;
        }
        help.is_active = true;
        let Some((_, device)) = help.device else {
            return;
        };
        self.seq += 1;
        let seq = self.seq;
        let props = [val("url", format!("byo-device:{device}"))];
        self.out
            .batch(|em| em.request("launch", seq, VIEWER, &props));
    }

    // -- While it lasts ----------------------------------------------------------------------------------------------------

    /// What someone gets only because one of both helps the other, or manages this device now
    pub(super) fn gives_to(&self, who: &Who, feature: Feature) -> bool {
        if who.doubted || who.shared {
            return false;
        }
        let helps = self.help.all.values();
        let is_helped = helps
            .filter(|h| h.person == who.person)
            .filter(|h| h.device.is_some_and(|(_, d)| d == who.device))
            .any(|h| match feature {
                // Without it, they wouldn't be connected.
                Feature::Presence => true,
                Feature::Screen => !h.is_giver && h.is_active,
                Feature::Control => !h.is_giver && h.is_active && h.control,
                _ => false,
            });
        let mut leaving = self.help.leaving.iter();
        let is_leaving = feature == Feature::Presence && leaving.any(|(p, _)| *p == who.person);
        let is_seen = matches!(feature, Feature::Screen | Feature::Control);
        is_helped || is_leaving || (is_seen && self.is_managed_by(who))
    }

    /// Whoever helps only sees the screen at first. They can ask for more, once they need it, whatever they may do at other times.
    pub(super) fn may_want_control(&self, who: &Who) -> bool {
        !who.doubted
            && !who.shared
            && self
                .help
                .all
                .values()
                .any(|h| h.only_looks(&who.person, &who.device))
    }

    /// Someone here has agreed to that, until the help ends.
    pub(super) fn control_given(&mut self, who: &Who) {
        for help in self.help.all.values_mut() {
            if help.only_looks(&who.person, &who.device) {
                help.control = true;
                self.dirty.shown = true;
            }
        }
    }

    /// Only one at a time can press things with more rights, as all from elsewhere have the same seat.
    pub(super) fn is_held_by_other(&self, who: &Who) -> bool {
        let mut all = self.manage.elevations.iter();
        all.any(|e| e.device != who.device)
    }

    pub(super) fn end_help_named(&mut self, props: &[Prop]) -> Answered {
        let number = match get(props, "session") {
            Some(id) => {
                let id = id.rsplit(':').next();
                let number: Option<u64> = id.and_then(|i| i.strip_prefix('h')?.parse().ok());
                number.filter(|n| self.help.all.contains_key(n))
            }
            // Whoever stops sharing the screen only knows who has seen it.
            None => {
                let device = self.device_id(props);
                let is_it = |h: &Help| !h.is_giver && h.device.map(|(_, d)| d) == device;
                let mut all = self.help.all.iter().filter(|(_, h)| h.device.is_some());
                all.find(|(_, h)| is_it(h)).map(|(n, _)| *n)
            }
        };
        self.end_help(number.ok_or("unknown")?);
        Ok(Vec::new())
    }

    fn end_help(&mut self, number: u64) {
        let Some(help) = self.help.all.remove(&number) else {
            return;
        };
        let device = help.device.map(|(key, _)| key);
        for key in help.asked.iter().chain(&device) {
            self.say(key, &Say::HelpOver);
        }
        if let Some(seq) = help.seq {
            self.fail("request-elevation", seq, "interrupted");
        }
        let ended = self.manage.elevations.closed(help.session);
        self.elevations_ended(ended.into_iter().collect());
        self.end_questions(|a| matches!(a, About::Elevate(n) if *n == number));
        if let Some((_, device)) = help.device.filter(|_| !help.is_giver) {
            self.end_hands_of(&device);
        }
        self.help.leaving.push((help.person, Instant::now()));
        self.dirty.shown = true;
        self.dirty.network = true;
        self.greet_all();
    }

    /// Those who were only here to help, and are still there after a crash
    pub(super) fn drop_helpers(&mut self) {
        for person in std::mem::take(&mut self.kept.helpers) {
            self.dirty.kept = true;
            self.drop_person(&person);
        }
    }

    fn help_over(&mut self, key: &TransportId) {
        self.end_questions(|a| matches!(a, About::Help { key: k, .. } if k == key));
        let over = self.help.all.iter().filter(|(_, h)| h.is_with(key));
        for number in over.map(|(n, _)| *n).collect::<Vec<_>>() {
            self.end_help(number);
        }
    }

    pub(super) fn tick_help(&mut self) {
        let time = Instant::now();
        let mut over = Vec::new();
        for (number, help) in &mut self.help.all {
            let Some((key, device)) = help.device else {
                if help.since.elapsed() > WAITING {
                    over.push((*number, Some(help.person)));
                }
                continue;
            };
            if self.lines.contains_key(&key) {
                help.there = time;
            }
            let is_used = self.streams.values().any(|s| s.is_hands_of(&device));
            // Only their side sees whether someone looks.
            if is_used || help.is_giver {
                help.used = time;
            }
            if help.there.elapsed() > GONE || help.used.elapsed() > UNUSED {
                over.push((*number, None));
            }
        }
        self.help_left();
        for (number, person) in over {
            self.end_help(number);
            if let Some(person) = person {
                self.nobody_helps(&person);
            }
        }
        self.tick_elevations();
    }

    fn help_left(&mut self) {
        let (gone, left): (Vec<_>, Vec<_>) = std::mem::take(&mut self.help.leaving)
            .into_iter()
            .partition(|(_, since)| since.elapsed() > LEAVING);
        self.help.leaving = left;
        for (person, _) in gone {
            self.dirty.network = true;
            let is_needed = self.help.all.values().any(|h| h.person == person);
            if !is_needed && self.kept.helpers.remove(&person) {
                self.dirty.kept = true;
                self.drop_person(&person);
            }
        }
    }

    fn tick_elevations(&mut self) {
        let time = clock::steady() / 1000;
        let mut ended = self.manage.elevations.tick(time);
        if self.is_locked() {
            ended.extend(self.manage.elevations.locked());
        }
        let helping = self.manage.elevations.iter();
        let helping: Vec<_> = helping
            .filter(|e| e.what != For::Management)
            .copied()
            .collect();
        for one in helping {
            if !self.has_control(&one.device) {
                ended.extend(self.manage.elevations.closed(one.session));
            } else if one.what == For::Once && one.until + PATIENCE <= time + LONGEST {
                // Nobody tells us when the one thing was done, so there is little time for it.
                let used = self.manage.elevations.use_it(one.session, false, time);
                ended.extend(used.ok().flatten());
            }
        }
        if !ended.is_empty() {
            self.elevations_ended(ended);
        }
    }

    // -- Administrator access ------------------------------------------------------------------------------------------------

    /// A program shows their screen, and the one who helps needs more.
    pub(super) fn request_elevation(&mut self, seq: u64, props: &[Prop]) {
        const KIND: &str = "request-elevation";
        let device = self.device_id(props);
        let helps = self.help.all.values_mut();
        let mut fitting = helps.filter(|h| {
            h.is_giver && h.is_active && h.device.map(|(_, d)| d) == device && device.is_some()
        });
        let Some(help) = fitting.next() else {
            return self.fail(KIND, seq, "unknown");
        };
        if help.seq.is_some() {
            return self.fail(KIND, seq, "busy");
        }
        let Some((key, _)) = help.device.filter(|(k, _)| self.lines.contains_key(k)) else {
            return self.fail(KIND, seq, "offline");
        };
        help.seq = Some(seq);
        self.say(&key, &Say::WantAccess);
    }

    fn access_wanted(&mut self, key: &TransportId, who: &Who) {
        let is_it = |h: &Help| !h.is_giver && h.is_active && h.is_with(key);
        let help = self.help.all.iter().find(|(_, h)| is_it(h));
        let Some((number, session)) = help.map(|(n, h)| (*n, h.session)) else {
            return;
        };
        let error = match () {
            () if !self.outside.is_administrator => Some("not-administrator"),
            () if self.is_locked() => Some("locked"),
            () if !self.has_control(&who.device) || self.is_held_by_other(who) => Some("busy"),
            () => match self
                .manage
                .elevations
                .ask(session, who, clock::steady() / 1000)
            {
                Ok(true) => {
                    self.ask(About::Elevate(number));
                    None
                }
                // There is a question already.
                Ok(false) => None,
                Err(_) => Some("denied"),
            },
        };
        if let Some(error) = error {
            let error = Some(error.to_owned());
            self.say(key, &Say::AccessGiven { error });
        }
    }

    pub(super) fn who_wants_access(&self, number: u64) -> Option<String> {
        let person = self.help.all.get(&number)?.person;
        self.name_of_person(&person)
    }

    /// Someone here has agreed, and it was their password.
    pub(super) fn give_access(&mut self, number: u64, is_once: bool) {
        let Some(help) = self.help.all.get(&number) else {
            return;
        };
        let (session, person, device) = (help.session, help.person, help.device);
        let Some((key, device)) = device else {
            return;
        };
        let what = if is_once { For::Once } else { For::Session };
        let time = clock::steady() / 1000;
        let agreed = self
            .manage
            .elevations
            .agree(session, what, By::Here, time)
            .is_ok();
        let began = Did::Began {
            management: false,
            by: None,
        };
        let is_fine = agreed && self.write_down(session, (device, person), began);
        if agreed && !is_fine {
            // It must not happen if nobody could read about it later.
            self.manage.elevations.stop(session);
        }
        if is_fine {
            self.end_control_of_others(&device);
        }
        let error = (!is_fine).then(|| "expired".to_owned());
        self.say(&key, &Say::AccessGiven { error });
        self.dirty.shown = true;
    }

    pub(super) fn refuse_access(&mut self, number: u64) {
        let Some(help) = self.help.all.get(&number) else {
            return;
        };
        let (session, person) = (help.session, help.person);
        let Some((key, device)) = help.device else {
            return;
        };
        self.manage.elevations.refuse(session);
        self.write_down(session, (device, person), Did::Refused);
        let error = Some("denied".to_owned());
        self.say(&key, &Say::AccessGiven { error });
    }

    fn access_given(&mut self, key: &TransportId, error: Option<&str>) {
        let is_it = |h: &&mut Help| h.is_giver && h.is_with(key);
        let help = self.help.all.values_mut().find(is_it);
        let Some(seq) = help.and_then(|h| h.seq.take()) else {
            return;
        };
        let known = ["not-administrator", "locked", "busy", "expired"];
        match error {
            None => self.respond("request-elevation", seq, &[]),
            Some(error) => {
                let error = known.into_iter().find(|k| *k == error).unwrap_or("denied");
                self.fail("request-elevation", seq, error);
            }
        }
    }

    // -- Both --------------------------------------------------------------------------------------------------------------------

    pub(super) fn help_said(&mut self, key: &TransportId, who: &Who, what: &Say) {
        match what {
            Say::WantHelp { number } => self.help_wanted(key, who, *number),
            Say::GiveHelp { number } => self.help_given(key, who, *number),
            Say::NoHelp { number } => self.help_refused(key, *number),
            Say::HelpReady => self.help_ready(key),
            Say::HelpOver => self.help_over(key),
            Say::WantAccess => self.access_wanted(key, who),
            Say::AccessGiven { error } => self.access_given(key, error.as_deref()),
            _ => {}
        }
    }

    /// Before objects are made. The time that others are told must not change with every rounding.
    pub(super) fn note_ends(&mut self) {
        let (time, date) = (clock::steady() / 1000, now());
        let all: Vec<(Session, u64)> = self
            .manage
            .elevations
            .iter()
            .map(|e| (e.session, e.until))
            .collect();
        self.help
            .ends
            .retain(|s, _| all.iter().any(|(session, _)| session == s));
        for (session, until) in all {
            let known = self.help.ends.get(&session);
            if known.is_none_or(|(u, _)| *u != until) {
                let shown = date + until.saturating_sub(time);
                self.help.ends.insert(session, (until, shown));
            }
        }
    }

    pub(super) fn help_objects(&self, all: &mut All) {
        for (number, help) in self.help.all.iter().filter(|(_, h)| !h.is_giver) {
            let name = self.name_of_person(&help.person).unwrap_or_default();
            let state = if help.is_active { "active" } else { "waiting" };
            let mut props = vec![val("name", name), val("state", state)];
            flag_if(&mut props, "control", help.control);
            let mut elevations = self.manage.elevations.iter();
            let is_elevated = elevations.any(|e| e.session == help.session);
            flag_if(&mut props, "elevated", is_elevated);
            all.insert(format!("h{number}"), ("help-session", props));
        }
        for one in self.manage.elevations.iter() {
            let Some((_, until)) = self.help.ends.get(&one.session) else {
                continue;
            };
            // The seat is that of everyone from elsewhere, so it only has more rights while they are the one who uses it.
            if self.has_control(&one.device) {
                let props = vec![val("seat", SEAT), val("until", until.to_string())];
                all.insert(format!("e{}", one.session.0), ("elevation", props));
            }
        }
    }
}

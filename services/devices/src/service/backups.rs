//! Reading one's own backups after all devices are lost. The device that stores them allows it by itself after some days, if someone has
//! chosen that before, and only if none of the devices from before refuses. See “Reading backups” in `CONNECTED.md`.

use std::collections::BTreeMap;

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::flag_if;
use byo_kit::props::get;
use byo_kit::{tr, trn};
use byo_link::frame::{Class, Header, Refusal};
use byo_link::grants::{Decision, Feature, Who};
use byo_link::{DeviceId, OpHash, TransportId, keys, plain_name};
use byo_peers::wire;
use serde::{Deserialize, Serialize};

use super::letters::Letter;
use super::questions::About;
use super::requests::Answered;
use super::streams::{Stream, What};
use super::talk::Say;
use super::{Service, now};
use crate::clock;
use crate::net::api::WAITS;
use crate::net::{Held, Verdict};
use crate::reading::{Counter, Reading};

/// The only service that such a device gets to, and what the program there hears instead of `own`
const STORE: &str = "store";
const GROUP: &str = "recovered";
const NEVER: &str = "never";
/// What these are sealed for
const BEGUN: &str = "byo-reading";
const REFUSED: &str = "byo-no-reading";
/// So many others can have told us something about it.
const MOST: usize = 50;
const DAY: u64 = 86_400;

#[derive(Default)]
pub(super) struct Work {
    counter: Counter,
    /// On the new device: what those from before say about the backups that they store
    sources: BTreeMap<DeviceId, Source>,
    /// On the others: which device wants to read them, by the one that stores them
    begun: BTreeMap<DeviceId, Begun>,
    /// The others know that nobody waits for that here any more.
    is_told: bool,
    /// The time is over, and that was said.
    is_ready: bool,
}

struct Source {
    key: TransportId,
    status: Status,
    /// About when it will be allowed, in seconds since 1970
    until: u64,
}

/// What the device that stores backups tells the new one
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Status {
    /// Someone has to let it rejoin there.
    Never,
    /// After so many days, if it asks
    Possible {
        days: u8,
    },
    /// In seconds
    Waiting {
        left: u64,
    },
    Ready,
    Refused,
}

impl Status {
    fn word(self) -> &'static str {
        match self {
            Self::Never => NEVER,
            Self::Possible { .. } => "possible",
            Self::Waiting { .. } => "waiting",
            Self::Ready => "ready",
            Self::Refused => "refused",
        }
    }
}

/// What it tells all others, sealed for each of them
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Begun {
    era: OpHash,
    /// The name of the new device
    name: String,
    /// How many seconds it still has to wait
    left: u64,
}

/// `never`, or one of the days that can be chosen
fn choice(word: &str) -> Option<Option<u8>> {
    match word {
        NEVER => Some(None),
        days => WAITS.into_iter().find(|w| w.to_string() == days).map(Some),
    }
}

/// Whether what another device says about itself makes sense
pub(super) fn is_choice(word: &str) -> bool {
    choice(word).is_some()
}

impl Service {
    // -- Choosing it -------------------------------------------------------------------------------------------

    pub(super) fn own_backup_recovery(&self) -> String {
        let days = self.kept.backup_recovery;
        days.map_or_else(|| NEVER.into(), |d| d.to_string())
    }

    fn holder(&self, props: &[Prop]) -> Result<DeviceId, &'static str> {
        match get(props, "device") {
            None | Some("") => Ok(self.me()),
            Some(_) => self.device_id(props).ok_or("unknown"),
        }
    }

    /// What is wrong with a wish, before anyone is asked for the password, and otherwise whether that is needed
    pub(super) fn check_backup_recovery(&self, props: &[Prop]) -> Result<bool, &'static str> {
        let days = get(props, "days").and_then(choice).ok_or("wrong")?;
        if !self.is_ready() {
            return Err("not-ready");
        }
        let device = self.holder(props)?;
        if device != self.me() {
            self.may_choose_there(&device)?;
        }
        // It can always be taken back.
        Ok(days.is_some())
    }

    /// Only what we could do there anyway, without anyone being asked
    fn may_choose_there(&self, device: &DeviceId) -> Result<TransportId, &'static str> {
        let key = self
            .peer_by_id(device)
            .map(|p| p.transport)
            .ok_or("unknown")?;
        let who = self.who_is(&key).ok_or("unknown")?;
        if !who.own || !who.confirmed || self.is_shared() {
            return Err("denied");
        }
        if self.lines.get(&key).is_none_or(|l| l.talk.is_none()) {
            return Err("offline");
        }
        let about = self.kept.abouts.get(&key).ok_or("offline")?;
        if about.backup_recovery.is_empty() {
            return Err("version");
        }
        let strong = [Feature::Shell, Feature::Manage];
        let is_granted = strong
            .iter()
            .any(|f| about.granted.iter().any(|g| g == f.name()));
        is_granted.then_some(key).ok_or("denied")
    }

    pub(super) fn set_backup_recovery(&mut self, props: &[Prop]) -> Answered {
        self.check_backup_recovery(props)?;
        let days = get(props, "days").and_then(choice).ok_or("wrong")?;
        let device = self.holder(props)?;
        if device == self.me() {
            self.choose_backup_recovery(days);
        } else {
            let key = self.may_choose_there(&device)?;
            self.say(&key, &Say::BackupRecovery { days });
        }
        Ok(Vec::new())
    }

    /// Another device of ours wants that. It says so only after someone has entered the password there, but what counts is what it may do here.
    pub(super) fn backup_recovery_wanted(&mut self, who: &Who, days: Option<u8>) {
        let is_known = days.is_none_or(|d| WAITS.contains(&d));
        let strong = [Feature::Shell, Feature::Manage];
        let may = |f: &Feature| self.decision(who, *f) == Decision::Allow;
        if !is_known || !who.own || !who.confirmed || who.shared || !strong.iter().any(may) {
            return;
        }
        if self.kept.backup_recovery == days {
            return;
        }
        self.choose_backup_recovery(days);
        let name = self.name_of_device(&who.device).unwrap_or_default();
        let text = match days {
            Some(0) => tr!(
                "If you lose all your devices and recover your account, the new device can read your backups here at once."
            )
            .into(),
            Some(days) => trn!(
                "If you lose all your devices and recover your account, the new device can read your backups here after {count} day.",
                "If you lose all your devices and recover your account, the new device can read your backups here after {count} days.",
                days
            ),
            None => tr!(
                "Someone has to confirm a recovered account here before it can read your backups."
            )
            .into(),
        };
        self.notify(
            &tr!(
                "“{name}” changed what is possible after account recovery",
                name
            ),
            &text,
        );
    }

    fn choose_backup_recovery(&mut self, days: Option<u8>) {
        if self.kept.backup_recovery == days {
            return;
        }
        self.kept.backup_recovery = days;
        // A no stays one, whatever is chosen later.
        if days.is_none() && self.kept.reading.as_ref().is_some_and(|r| !r.is_refused) {
            self.kept.reading = None;
        }
        self.reading_changed();
        self.greet_all();
    }

    // -- Where they are stored ---------------------------------------------------------------------------------

    /// The device with which someone has got back in to our account, if nobody has said that it wasn't them
    fn recovered_here(&self) -> Option<(&byo_link::account::Device, OpHash)> {
        let elsewhere = self.kept.elsewhere.as_ref()?;
        let log = self.log.as_ref().filter(|_| self.is_ready())?;
        let there = log.state_in(&elsewhere.era)?;
        Some((there.devices.get(&elsewhere.device)?, elsewhere.era))
    }

    fn is_era_refused(&self, era: &OpHash) -> bool {
        let is_here = self
            .kept
            .elsewhere
            .as_ref()
            .is_some_and(|e| e.era == *era && e.is_refused);
        let refused = self.log.as_ref().map(|l| &l.state().refused);
        is_here || refused.is_some_and(|r| r.get(era).is_some_and(|by| !by.is_empty()))
    }

    /// Whether a device can read the backups that are stored here, and nothing else
    pub(super) fn may_read_backups(&self, peer: &TransportId) -> bool {
        self.kept.backup_recovery.is_some()
            && !self.kept.is_paused
            && self.recovered_here().is_some_and(|(device, era)| {
                let reading = self.kept.reading.as_ref();
                device.transport == *peer
                    && !self.is_era_refused(&era)
                    && reading.is_some_and(|r| r.is_of(&era, &device.id) && r.may_read())
            })
    }

    fn status(&self) -> Status {
        let Some((device, era)) = self.recovered_here() else {
            return Status::Never;
        };
        let reading = self.kept.reading.as_ref();
        let reading = reading.filter(|r| r.is_of(&era, &device.id));
        if self.is_era_refused(&era) || reading.is_some_and(|r| r.is_refused) {
            return Status::Refused;
        }
        match (self.kept.backup_recovery, reading) {
            (None, _) => Status::Never,
            (Some(days), None) => Status::Possible { days },
            (_, Some(reading)) if reading.may_read() => Status::Ready,
            (_, Some(reading)) => Status::Waiting {
                left: reading.left(),
            },
        }
    }

    /// Tell the new device how it is, if it is there.
    pub(super) fn say_status(&self) {
        if let Some((device, _)) = self.recovered_here() {
            self.say(&device.transport, &Say::Backups(self.status()));
        }
    }

    /// The new device wants to read them.
    pub(super) fn reading_wanted(&mut self, peer: &TransportId) {
        let there = self.recovered_here();
        let there = there.filter(|(d, _)| d.transport == *peer);
        let Some((id, name, era)) = there.map(|(d, era)| (d.id, d.name.clone(), era)) else {
            return;
        };
        let Status::Possible { days } = self.status() else {
            // It has begun already, or can't.
            return self.say_status();
        };
        self.kept.reading = Some(Reading::new(era, id, days));
        // They have to be able to refuse in the whole time, so it is safe here before anyone hears of it.
        self.reading_changed();
        self.save();
        self.say_status();
        self.tell_about_reading(None);
        let text = match days {
            0 => tr!("It has recovered your account.").to_owned(),
            days => trn!(
                "It has recovered your account. It can read your backups here in {count} day, if none of your devices refuses.",
                "It has recovered your account. It can read your backups here in {count} days, if none of your devices refuses.",
                days
            ),
        };
        self.notify(&tr!("“{name}” wants to read your backups", name), &text);
        self.ask_about_reading(self.me());
    }

    /// Whether this is another device of ours that someone has confirmed
    fn can_refuse(&self, key: &TransportId) -> bool {
        let who = self.who_is(key);
        who.is_some_and(|w| w.own && w.confirmed && !w.shared && w.device != self.me())
    }

    /// Tell our other devices, so that each of them can refuse. `only` is one that has just connected.
    pub(super) fn tell_about_reading(&mut self, only: Option<&TransportId>) {
        let Some((device, era)) = self.recovered_here() else {
            return;
        };
        let reading = self.kept.reading.as_ref();
        let Some(left) = reading
            .filter(|r| r.is_of(&era, &device.id) && !r.is_refused)
            .map(Reading::left)
        else {
            return;
        };
        let begun = Begun {
            era,
            name: device.name.clone(),
            left,
        };
        let (Ok(text), Some(log)) = (serde_json::to_vec(&begun), &self.log) else {
            return;
        };
        let mut all = Vec::new();
        for device in log.state().devices.values() {
            let is_meant = only.is_none_or(|o| *o == device.transport);
            if is_meant && self.can_refuse(&device.transport) {
                match keys::seal(&self.keys, &device.box_key, BEGUN, &text) {
                    Ok(sealed) => all.push((device.transport, sealed)),
                    Err(e) => tracing::error!("“{}” can’t be told: {e}", device.name),
                }
            }
        }
        for (key, sealed) in all {
            self.say(&key, &Say::Reading(sealed.clone()));
            if only.is_none() {
                self.post(&key, &Letter::Reading(sealed));
            }
        }
    }

    /// Something about it is different here.
    fn reading_changed(&mut self) {
        self.dirty.kept = true;
        self.dirty.shown = true;
        // What may not go on ends now.
        self.review();
        self.say_status();
        let is_any = self.kept.reading.as_ref().is_some_and(|r| !r.is_refused);
        if is_any {
            self.backups.is_told = false;
        } else if !std::mem::replace(&mut self.backups.is_told, true) {
            for peer in self.talking() {
                if self.can_refuse(&peer) {
                    self.say(&peer, &Say::ReadingOver);
                }
            }
            let me = self.me();
            self.end_questions(|a| matches!(a, About::Reading(holder) if *holder == me));
        }
    }

    pub(super) fn tick_backups(&mut self) {
        let passed = self.backups.counter.step(clock::since_start());
        let Some(reading) = &self.kept.reading else {
            return;
        };
        let there = self.recovered_here().map(|(d, era)| (d.id, era));
        if !there.is_some_and(|(device, era)| reading.is_of(&era, &device)) {
            // We are in the same account again, or someone else has got back in later.
            self.kept.reading = None;
            return self.reading_changed();
        }
        if reading.is_refused {
            return;
        }
        if self.is_era_refused(&reading.era) {
            return self.refuse_here(None);
        }
        // Without connections, nobody could refuse.
        let passed = if self.kept.is_paused { 0 } else { passed };
        let Some(reading) = &mut self.kept.reading else {
            return;
        };
        self.dirty.kept |= reading.pass(passed);
        let is_new = reading.may_read() && !self.backups.is_ready;
        self.backups.is_ready = reading.may_read();
        if is_new {
            self.reading_changed();
        }
    }

    fn refuse_here(&mut self, by: Option<&str>) {
        let Some(reading) = self.kept.reading.as_mut().filter(|r| !r.is_refused) else {
            return;
        };
        reading.is_refused = true;
        self.reading_changed();
        let title = tr!("The recovered account can’t read your backups");
        let text = match by {
            Some(name) => tr!("Someone has refused that on “{name}”.", name),
            None => String::new(),
        };
        self.notify(title, &text);
    }

    /// The new device has opened a stream. It gets to the program that stores backups if it may read them, and nowhere else.
    pub(super) fn reader_asked(
        &mut self,
        stream: u64,
        peer: TransportId,
        header: &Header,
        held: Held,
    ) {
        let is_store = header.feature == Some(Feature::Store) && header.service == STORE;
        if !is_store || !self.may_read_backups(&peer) {
            return held.say(Verdict::No(Refusal::Denied));
        }
        let is_served = self
            .served
            .get(STORE)
            .is_some_and(|f| f.contains(&Feature::Store));
        if !is_served || !self.serving.contains(STORE) {
            return held.say(Verdict::No(Refusal::Unknown));
        }
        let is_large = header.class == Class::Bulk && self.is_metered();
        if is_large && self.metered != Some(true) {
            return held.say(Verdict::No(Refusal::Busy));
        }
        let Some((device, _)) = self.recovered_here() else {
            return held.say(Verdict::No(Refusal::Denied));
        };
        let shown = recovered_peer(&device.id, &device.name);
        held.say(Verdict::Give {
            service: STORE.into(),
            peer: shown,
        });
        let what = What::Reading;
        self.streams.insert(stream, Stream { peer, held, what });
    }

    // -- On the others -------------------------------------------------------------------------------------------

    /// One of ours stores backups that the new device wants to read.
    pub(super) fn reading_begun(&mut self, sealed: &[u8]) {
        let Some((holder, data)) = self.open_from_own(BEGUN, sealed) else {
            return;
        };
        let Ok(mut begun) = serde_json::from_slice::<Begun>(&data) else {
            return;
        };
        begun.name = plain_name(&begun.name);
        begun.left = begun.left.min(u64::from(WAITS[WAITS.len() - 1]) * DAY);
        let is_new = self
            .backups
            .begun
            .get(&holder)
            .is_none_or(|b| b.era != begun.era);
        if is_new && self.backups.begun.len() >= MOST {
            return;
        }
        self.backups.begun.insert(holder, begun);
        self.dirty.shown = true;
        if is_new {
            self.ask_about_reading(holder);
        }
    }

    /// It isn't so any more.
    pub(super) fn reading_over(&mut self, holder: &DeviceId) {
        if self.backups.begun.remove(holder).is_some() {
            self.dirty.shown = true;
            self.end_questions(|a| matches!(a, About::Reading(h) if h == holder));
        }
    }

    fn ask_about_reading(&mut self, holder: DeviceId) {
        self.end_questions(|a| matches!(a, About::Reading(h) if *h == holder));
        self.ask(About::Reading(holder));
    }

    /// The new device, the one with the backups, and how many seconds are left
    pub(super) fn reading_of(&self, holder: &DeviceId) -> Option<(String, String, u64)> {
        let there = self.name_of_device(holder)?;
        if *holder != self.me() {
            let begun = self.backups.begun.get(holder)?;
            return Some((begun.name.clone(), there, begun.left));
        }
        let reading = self.kept.reading.as_ref().filter(|r| !r.is_refused)?;
        let (device, era) = self.recovered_here()?;
        reading
            .is_of(&era, &device.id)
            .then(|| (device.name.clone(), there, reading.left()))
    }

    /// `?refuse-reading`
    pub(super) fn refuse_reading_request(&mut self, props: &[Prop]) -> Answered {
        let holder = self.holder(props)?;
        self.reading_of(&holder).ok_or("unknown")?;
        self.refuse_reading(&holder);
        Ok(Vec::new())
    }

    pub(super) fn refuse_reading(&mut self, holder: &DeviceId) {
        if *holder == self.me() {
            let name = self.own_name();
            return self.refuse_here(Some(&name));
        }
        let Some(begun) = self.backups.begun.get(holder) else {
            return;
        };
        let log = self.log.as_ref();
        let Some(there) = log.and_then(|l| l.state().devices.get(holder)) else {
            return;
        };
        let (key, era) = (there.transport, begun.era);
        match keys::seal(&self.keys, &there.box_key, REFUSED, &era.0) {
            Ok(sealed) => {
                self.say(&key, &Say::NoReading(sealed.clone()));
                self.post(&key, &Letter::NoReading(sealed));
            }
            Err(e) => tracing::error!("nobody can be told that this was refused: {e}"),
        }
    }

    pub(super) fn reading_refused(&mut self, sealed: &[u8]) {
        let Some((device, era)) = self.open_from_own(REFUSED, sealed) else {
            return;
        };
        let reading = self.kept.reading.as_ref();
        if reading.is_some_and(|r| r.era.0[..] == era[..]) {
            let name = self.name_of_device(&device).unwrap_or_default();
            self.refuse_here(Some(&name));
        }
    }

    /// What a confirmed device of ours has sealed for this one
    fn open_from_own(&self, purpose: &str, sealed: &[u8]) -> Option<(DeviceId, Vec<u8>)> {
        let opened = keys::open(&self.keys.box_key, purpose, sealed).ok()?;
        let device = opened.claims();
        let there = self.log.as_ref()?.state().devices.get(&device)?;
        let is_trusted =
            self.kept.confirmed.has(&device) && !self.is_lost(&device) && !there.shared;
        if !is_trusted {
            return None;
        }
        Some((device, opened.verify(&there.sign).ok()?))
    }

    // -- On the new device -----------------------------------------------------------------------------------------

    /// One that was in our account before it was recovered on this device
    fn from_before(&self, key: &TransportId) -> Option<DeviceId> {
        let log = self.log.as_ref()?;
        let eras = self.eras_before();
        let mut states = eras.iter().rev().filter_map(|e| log.state_in(e));
        states.find_map(|s| s.by_transport(key).map(|d| d.id))
    }

    fn name_from_before(&self, id: &DeviceId) -> Option<String> {
        let log = self.log.as_ref()?;
        let eras = self.eras_before();
        let mut states = eras.iter().rev().filter_map(|e| log.state_in(e));
        states.find_map(|s| s.devices.get(id).map(|d| d.name.clone()))
    }

    /// Something that a device from before says about the backups there
    pub(super) fn source_said(&mut self, peer: &TransportId, status: Status) {
        let is_fine = match status {
            Status::Possible { days } => WAITS.contains(&days),
            Status::Waiting { left } => left <= u64::from(WAITS[WAITS.len() - 1]) * DAY,
            Status::Never | Status::Ready | Status::Refused => true,
        };
        let Some(device) = self.from_before(peer).filter(|_| is_fine) else {
            return;
        };
        let left = match status {
            Status::Waiting { left } => left,
            _ => 0,
        };
        let source = Source {
            key: *peer,
            status,
            until: now() + left,
        };
        self.backups.sources.insert(device, source);
        self.dirty.shown = true;
    }

    /// `?read-backups`
    pub(super) fn read_backups(&mut self, props: &[Prop]) -> Answered {
        let device = self.device_id(props).ok_or("unknown")?;
        let source = self.source(&device).ok_or("unknown")?;
        let key = source.key;
        if self.lines.get(&key).is_none_or(|l| l.talk.is_none()) {
            return Err("offline");
        }
        self.say(&key, &Say::WantBackups);
        Ok(Vec::new())
    }

    /// Those that are in the account again are ordinary devices.
    fn source(&self, device: &DeviceId) -> Option<&Source> {
        let log = self.log.as_ref().filter(|_| self.is_ready())?;
        let is_back = log.state().devices.contains_key(device);
        self.backups.sources.get(device).filter(|_| !is_back)
    }

    /// Where a program gets to with the ID of such a device, or nothing if it is none
    pub(super) fn source_key(
        &self,
        id: &str,
        feature: Feature,
        service: &str,
    ) -> Option<Result<TransportId, &'static str>> {
        let id = id.rsplit(':').next()?.parse().ok()?;
        let source = self.source(&id)?;
        let is_fine =
            source.status == Status::Ready && feature == Feature::Store && service == STORE;
        Some(is_fine.then_some(source.key).ok_or("denied"))
    }

    pub(super) fn source_peer(
        &self,
        key: &TransportId,
        feature: Feature,
        service: &str,
    ) -> Option<wire::Peer> {
        let id = self.from_before(key)?;
        let key = self.source_key(&id.to_string(), feature, service)?;
        key.ok()?;
        Some(recovered_peer(&id, &self.name_from_before(&id)?))
    }

    pub(super) fn backup_objects(&self, all: &mut super::objects::All) {
        for device in self.backups.sources.keys() {
            let (Some(source), Some(name)) = (self.source(device), self.name_from_before(device))
            else {
                continue;
            };
            let line = self.lines.get(&source.key);
            let is_there = line.is_some_and(|l| l.talk.is_some());
            let mut props = vec![
                val("device", device.to_string()),
                val("name", name),
                val("state", if is_there { "online" } else { "offline" }),
                val("reading", source.status.word()),
            ];
            match source.status {
                Status::Possible { days } => props.push(val("days", days.to_string())),
                Status::Waiting { .. } => props.push(val("until", source.until.to_string())),
                _ => {}
            }
            all.insert(format!("source-{device}"), ("backup-source", props));
        }
    }

    /// For the `linked-device` of this one and of others
    pub(super) fn backup_props(&self, device: &DeviceId, key: &TransportId) -> Vec<Prop> {
        let is_this = *device == self.me();
        let choice = match is_this {
            true => self.own_backup_recovery(),
            false => {
                let about = self.kept.abouts.get(key);
                about.map(|a| a.backup_recovery.clone()).unwrap_or_default()
            }
        };
        let mut props = Vec::new();
        if !choice.is_empty() {
            props.push(val("backup-recovery", choice));
            let may = is_this || self.may_choose_there(device).is_ok();
            flag_if(&mut props, "backup-recovery-fixed", !may);
        }
        if let Some((name, ..)) = self.reading_of(device) {
            // Programs can offer `?refuse-reading`.
            props.push(val("reading", name));
            props.push(flag("can-refuse-reading"));
        }
        props
    }
}

/// It isn't one of ours, so nothing may take it for one.
fn recovered_peer(device: &DeviceId, name: &str) -> wire::Peer {
    wire::Peer {
        device: device.to_string(),
        name: name.to_owned(),
        group: GROUP.into(),
        feature: Feature::Store.name().into(),
        ..wire::Peer::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_can_be_chosen() {
        assert_eq!(choice("never"), Some(None));
        assert_eq!(choice("0"), Some(Some(0)));
        assert_eq!(choice("14"), Some(Some(14)));
        for wrong in ["", "2", "-1", "03", "1.0", "always", "256"] {
            assert_eq!(choice(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn programs_see_no_device_of_ours() {
        let peer = recovered_peer(&DeviceId([1; 32]), "New");
        assert!(!peer.own && !peer.ask && peer.person.is_empty());
        assert_eq!((&*peer.group, &*peer.feature), ("recovered", "store"));
    }
}

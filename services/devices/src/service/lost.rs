//! Devices that are lost. Any of our own can have another one lock itself with a message, and from then on, nobody gives that one
//! anything until it was found. What it is told is signed and sealed, as it can also come through the server. This also has waking a
//! device that sleeps, which another one in its network has to do.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::val;
use byo_kit::props::get;
use byo_link::grants::{Feature, Who};
use byo_link::{DeviceId, TransportId, keys};
use serde::{Deserialize, Serialize};

use super::letters::Letter;
use super::talk::Say;
use super::{Service, now};
use crate::clock;
use crate::net::Held;
use crate::store::{Lost, LostHere};
use crate::wake;

/// The word for programs that want to give something to a lost device
pub(super) const LOST: &str = "lost";
/// What it is sealed for
const PURPOSE: &str = "byo-lost";
/// How long a message can be, in characters
const LONGEST: usize = 500;
const MOST: usize = 200;
const SEALED: usize = 64 << 10;
/// When to try again if the screen isn't locked yet
const AGAIN: Duration = Duration::from_secs(10);
/// How far the clocks of our devices can be apart, in milliseconds
const AHEAD: u64 = 24 * 60 * 60 * 1000;
/// How long others have to say that they have woken one
const WAKING: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct Work {
    asked: Option<Instant>,
    /// Requests to wake a device, which others were asked to do
    waking: Vec<(DeviceId, u64, Instant)>,
    /// Streams of programs here to other devices
    streams: Vec<(DeviceId, Feature, Held)>,
}

impl Work {
    pub fn hold(&mut self, device: DeviceId, feature: Feature, held: Held) {
        self.streams.retain(|(_, _, held)| !held.is_over());
        self.streams.push((device, feature, held));
    }
}

/// What helps to get things back from a lost device. With everything else, whoever has it would get something.
fn is_for_getting_back(feature: Feature) -> bool {
    matches!(feature, Feature::Shell | Feature::Screen | Feature::Manage)
}

/// What the lost device is told
#[derive(Serialize, Deserialize)]
struct Wish {
    /// Milliseconds since 1970. Only a newer one counts, so that nobody can send an old one again.
    time: u64,
    is_locked: bool,
    message: String,
}

/// People write it, and it is shown on the lost device.
fn plain(message: &str) -> String {
    let fine = message
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c });
    fine.take(LONGEST).collect::<String>().trim().to_owned()
}

/// Whether `new` says something that isn't in `old`
fn is_news(old: Option<&Lost>, new: &Lost) -> bool {
    old.is_none_or(|old| {
        new.time > old.time || (new.time == old.time && new.is_heard && !old.is_heard)
    })
}

impl Service {
    /// It gets nothing until someone says that it was found.
    pub(super) fn is_lost(&self, device: &DeviceId) -> bool {
        self.kept.lost.get(device).is_some_and(|l| l.is_locked)
    }

    /// Whether a stream would give something to a lost device of ours
    pub(super) fn gives_to_lost(&self, who: &Who, feature: Feature) -> bool {
        who.own && self.is_lost(&who.device) && !is_for_getting_back(feature)
    }

    fn end_what_it_gets(&mut self) {
        let lost = self.kept.lost.iter().filter(|(_, l)| l.is_locked);
        let lost: BTreeSet<DeviceId> = lost.map(|(device, _)| *device).collect();
        self.lost
            .streams
            .retain(|(device, feature, _)| !lost.contains(device) || is_for_getting_back(*feature));
        self.refuse_wanted(&lost, is_for_getting_back);
    }

    /// `?lost do=lock` and `do=found`
    pub(super) fn set_lost(
        &mut self,
        props: &[Prop],
        is_locked: bool,
    ) -> Result<Vec<Prop>, &'static str> {
        let device = self
            .device_id(props)
            .filter(|d| *d != self.me())
            .ok_or("unknown")?;
        let log = self
            .log
            .as_ref()
            .filter(|_| self.is_ready())
            .ok_or("not-ready")?;
        let there = log.state().devices.get(&device).ok_or("unknown")?;
        if self.is_shared() || !self.kept.confirmed.has(&device) {
            return Err("denied");
        }
        if !is_locked && !self.is_lost(&device) {
            return Ok(Vec::new());
        }
        let last = self.kept.lost.get(&device).map_or(0, |l| l.time);
        let wish = Wish {
            time: clock::wall().max(last.saturating_add(1)),
            is_locked,
            message: plain(get(props, "message").unwrap_or_default()),
        };
        let text = serde_json::to_vec(&wish).map_err(|_| "failed")?;
        let sealed =
            keys::seal(&self.keys, &there.box_key, PURPOSE, &text).map_err(|_| "failed")?;
        let key = there.transport;
        let lost = Lost {
            time: wish.time,
            is_locked,
            is_heard: false,
            sealed: sealed.clone(),
        };
        self.kept.lost.insert(device, lost);
        self.lost_changed();
        self.say(&key, &Say::Lost(sealed.clone()));
        self.post(&key, &Letter::Lost(sealed));
        if !is_locked {
            self.send_notes();
            self.send_ways();
            self.send_remote();
        }
        Ok(Vec::new())
    }

    fn lost_changed(&mut self) {
        self.dirty.kept = true;
        self.dirty.shown = true;
        self.end_what_it_gets();
        self.review();
        self.greet_all();
        self.say_to_full(&Say::AllLost(self.kept.lost.clone()));
    }

    /// Someone has connected.
    pub(super) fn greet_lost(&self, peer: &TransportId) {
        if self.is_full(peer) && !self.kept.lost.is_empty() {
            self.say(peer, &Say::AllLost(self.kept.lost.clone()));
        }
        let device = self.who_is(peer).filter(|w| w.own).map(|w| w.device);
        let lost = device
            .and_then(|d| self.kept.lost.get(&d))
            .filter(|l| !l.is_heard);
        if let Some(lost) = lost {
            self.say(peer, &Say::Lost(lost.sealed.clone()));
        }
    }

    /// What another device of ours knows. What it says about itself doesn't count, as it may be the lost one.
    pub(super) fn take_all_lost(&mut self, peer: &TransportId, all: BTreeMap<DeviceId, Lost>) {
        let from = self.who_is(peer).map(|w| w.device);
        let me = self.me();
        let Some(log) = &self.log else {
            return;
        };
        let mut is_new = false;
        // With a time that is far ahead, nobody could ever say that it was found.
        let latest = clock::wall().saturating_add(AHEAD);
        for (device, lost) in all.into_iter().take(MOST) {
            let is_other = device != me && Some(device) != from;
            let is_ours = is_other && log.state().devices.contains_key(&device);
            if is_ours
                && lost.time <= latest
                && lost.sealed.len() <= SEALED
                && is_news(self.kept.lost.get(&device), &lost)
            {
                self.kept.lost.insert(device, lost);
                is_new = true;
            }
        }
        if is_new {
            self.lost_changed();
            // Perhaps we are connected with it, and whoever has said so isn't.
            for peer in self.talking() {
                self.greet_if_lost(&peer);
            }
        }
    }

    fn greet_if_lost(&self, peer: &TransportId) {
        let is_own = self
            .who_is(peer)
            .is_some_and(|w| w.own && self.kept.lost.contains_key(&w.device));
        if is_own {
            self.greet_lost(peer);
        }
    }

    /// It has done what it was told.
    pub(super) fn lost_heard(&mut self, device: &DeviceId, time: u64) {
        let lost = self
            .kept
            .lost
            .get_mut(device)
            .filter(|l| l.time == time && !l.is_heard);
        if let Some(lost) = lost {
            lost.is_heard = true;
            self.lost_changed();
        }
    }

    /// Those that aren't in the account any more
    pub(super) fn tidy_lost(&mut self) {
        if let Some(log) = &self.log {
            let devices = &log.state().devices;
            self.kept
                .lost
                .retain(|device, _| devices.contains_key(device));
        }
    }

    // -- On the lost device ---------------------------------------------------------------------------------------

    pub(super) fn take_lost(&mut self, sealed: &[u8]) {
        let Ok(opened) = keys::open(&self.keys.box_key, PURPOSE, sealed) else {
            return;
        };
        let device = opened.claims();
        let Some(log) = self
            .log
            .as_ref()
            .filter(|_| self.kept.confirmed.has(&device) && !self.is_lost(&device))
        else {
            return;
        };
        let Some(there) = log.state().devices.get(&device).filter(|d| !d.shared) else {
            return;
        };
        let name = there.name.clone();
        let wish = opened
            .verify(&there.sign)
            .ok()
            .and_then(|w| serde_json::from_slice::<Wish>(&w).ok());
        let Some(wish) = wish else {
            return;
        };
        if let Some(here) = self.kept.lost_here.as_ref().filter(|h| h.time >= wish.time) {
            if here.is_done {
                self.say_heard(here.time);
            }
            return;
        }
        let message = plain(&wish.message);
        self.kept.lost_here = Some(LostHere {
            time: wish.time,
            is_locked: wish.is_locked,
            is_done: !wish.is_locked,
            message: message.clone(),
        });
        self.dirty.kept = true;
        self.dirty.shown = true;
        if !wish.is_locked {
            self.out.page(|page| page.remove("notification", "lost"));
            return self.say_heard(wish.time);
        }
        self.end_remote_hands();
        self.show_lost(&name, &message);
        self.lock_here();
        self.tick_lost();
    }

    fn lock_here(&mut self) {
        let message = self
            .kept
            .lost_here
            .as_ref()
            .map(|h| h.message.clone())
            .unwrap_or_default();
        self.out.page(|page| {
            if !message.is_empty() {
                page.message("note", "lock:screen", &[val("text", message)]);
            }
            page.message("lock", "lock:screen", &[] as &[Prop]);
        });
        self.lost.asked = Some(Instant::now());
    }

    fn say_heard(&self, time: u64) {
        for peer in self.talking() {
            if self.who_is(&peer).is_some_and(|w| w.own) {
                self.say(&peer, &Say::LostHeard { time });
            }
        }
    }

    pub(super) fn tick_lost(&mut self) {
        let here = self
            .kept
            .lost_here
            .as_ref()
            .filter(|h| !h.is_done)
            .map(|h| h.time);
        if let Some(time) = here {
            if self.is_locked() {
                // Whoever unlocks it now knows the password, so it isn't locked again.
                if let Some(here) = &mut self.kept.lost_here {
                    here.is_done = true;
                }
                self.dirty.kept = true;
                self.say_heard(time);
            } else if self.lost.asked.is_none_or(|a| a.elapsed() > AGAIN) {
                self.lock_here();
            }
        }
        for (_, seq, _) in self
            .lost
            .waking
            .extract_if(.., |one| one.2.elapsed() > WAKING)
            .collect::<Vec<_>>()
        {
            self.fail("wake", seq, "offline");
        }
    }

    // -- Waking ------------------------------------------------------------------------------------------------------

    pub(super) fn wake(&mut self, seq: u64, props: &[Prop]) {
        let log = self.log.as_ref().filter(|_| self.is_ready());
        let device = self.device_id(props).filter(|d| *d != self.me());
        let there = device
            .and_then(|d| log?.state().devices.get(&d))
            .map(|d| (d.id, d.transport));
        let Some((device, key)) = there else {
            return self.fail("wake", seq, "unknown");
        };
        if self.lines.contains_key(&key) || self.wake_from_here(&device) {
            return self.respond("wake", seq, &[]);
        }
        let helpers: Vec<TransportId> = self
            .talking()
            .into_iter()
            .filter(|p| self.is_full(p))
            .collect();
        if helpers.is_empty() {
            return self.fail("wake", seq, "offline");
        }
        self.lost.waking.push((device, seq, Instant::now()));
        for helper in helpers {
            self.say(&helper, &Say::Wake { device });
        }
    }

    /// Whether this device is in the same network as that one was last. It has told us then what its network cards are called.
    fn wake_from_here(&self, device: &DeviceId) -> bool {
        let there = self
            .log
            .as_ref()
            .and_then(|l| l.state().devices.get(device));
        let Some(key) = there.map(|d| d.transport) else {
            return false;
        };
        let (Some(about), Some(places)) = (self.kept.abouts.get(&key), self.kept.places.get(&key))
        else {
            return false;
        };
        let is_sent = wake::wake(&about.cards, &places.addresses);
        if is_sent {
            tracing::info!("a device was woken at {}", now());
        }
        is_sent
    }

    pub(super) fn wake_for(&self, peer: &TransportId, device: DeviceId) {
        if self.wake_from_here(&device) {
            self.say(peer, &Say::Woken { device });
        }
    }

    pub(super) fn woken(&mut self, device: &DeviceId) {
        for (_, seq, _) in self
            .lost
            .waking
            .extract_if(.., |one| one.0 == *device)
            .collect::<Vec<_>>()
        {
            self.respond("wake", seq, &[]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_counts() {
        let lost = |time, is_heard| Lost {
            time,
            is_heard,
            ..Lost::default()
        };
        assert!(is_news(None, &lost(1, false)));
        assert!(is_news(Some(&lost(1, true)), &lost(2, false)));
        assert!(is_news(Some(&lost(2, false)), &lost(2, true)));
        assert!(!is_news(Some(&lost(2, true)), &lost(2, false)));
        assert!(!is_news(Some(&lost(3, false)), &lost(2, true)));
    }

    #[test]
    fn messages_are_plain() {
        assert_eq!(plain(" Call\u{1b}me\n"), "Call me");
        assert_eq!(plain(&"a".repeat(1000)).len(), LONGEST);
    }
}

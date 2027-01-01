//! A device that is the controller of a game on another one. Several can be that at once, and have nothing to do with the one that
//! has the pointer.
//!
//! What goes there is only how everything on it is held, as `State::text` of `byo-pads` has it, again and again. So nothing
//! stays pressed if some of it is lost, and `byo-controllers` takes a controller away that says nothing for a while.

use std::collections::BTreeMap;

use byo_kit::out::val;
use byo_kit::page::Page;

use crate::wire::{PadEcho, PadState};

/// What takes the controllers
const CONTROLLERS: &str = "controllers:all";

/// Not more often than that, in milliseconds
const EACH: u64 = 8;
/// How often to say the same again: soon after something has changed, and then only so that the other side knows that it is there
const AGAIN: u64 = 25;
const SOON: u64 = 200;
const RESTING: u64 = 150;
/// Without an answer for so long, it is lost.
const LOST: u64 = 1000;
/// Without news for so long, nobody has it in their hands any more.
const GONE: u64 = 1200;
const ECHO_EACH: u64 = 100;

/// The side where the hands are
#[derive(Debug, Default)]
pub struct Holder {
    state: String,
    seq: u32,
    changed: u64,
    sent: Option<u64>,
    is_new: bool,
    /// When something was sent that nobody has answered yet
    waiting: Option<u64>,
}

impl Holder {
    pub fn hold(&mut self, state: &str, now: u64) {
        if state != self.state {
            state.clone_into(&mut self.state);
            (self.changed, self.is_new) = (now, true);
        }
    }

    pub fn is_lost(&self, now: u64) -> bool {
        self.waiting.is_some_and(|since| now >= since + LOST)
    }

    pub fn next(&self) -> u64 {
        let Some(sent) = self.sent else {
            return 0;
        };
        sent + match () {
            () if self.is_new => EACH,
            () if sent < self.changed + SOON => AGAIN,
            () => RESTING,
        }
    }

    pub fn poll(&mut self, session: u32, now: u64) -> Option<Vec<u8>> {
        if self.next() > now {
            return None;
        }
        (self.sent, self.is_new) = (Some(now), false);
        self.waiting.get_or_insert(now);
        self.seq += 1;
        let state = PadState {
            session,
            seq: self.seq,
            state: self.state.clone(),
        };
        Some(state.encode())
    }

    pub fn hear(&mut self, session: u32, echo: PadEcho) {
        if echo.session == session && echo.seq <= self.seq {
            self.waiting = None;
        }
    }
}

#[derive(Debug)]
struct Held {
    name: String,
    session: u32,
    seq: u32,
    heard: u64,
    answered: u64,
}

/// The controllers that other devices are here, by their streams
#[derive(Debug, Default)]
pub struct Pads {
    all: BTreeMap<u64, Held>,
    /// The sessions that someone here has stopped
    stopped: BTreeMap<u64, u32>,
}

/// What became of a datagram
#[derive(Debug, Default, PartialEq)]
pub struct Heard {
    pub echo: Option<PadEcho>,
    /// It wasn't there before.
    pub is_new: bool,
}

fn from(stream: u64) -> String {
    format!("device-{stream}")
}

impl Pads {
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.all.values().map(|held| held.name.as_str())
    }

    #[cfg(test)]
    pub fn has(&self, stream: u64) -> bool {
        self.all.contains_key(&stream)
    }

    pub fn streams(&self) -> Vec<u64> {
        self.all.keys().copied().collect()
    }

    pub fn hear(
        &mut self,
        stream: u64,
        name: &str,
        new: PadState,
        now: u64,
        page: &mut Page,
    ) -> Heard {
        if self.stopped.get(&stream) == Some(&new.session) {
            return Heard::default();
        }
        let old = self.all.get(&stream);
        let is_new = old.is_none_or(|held| held.session != new.session);
        // One that was overtaken says nothing about now.
        if !is_new && old.is_some_and(|held| held.seq >= new.seq) {
            return Heard::default();
        }
        let answered = old.filter(|_| !is_new).map_or(0, |held| held.answered);
        let has_to_answer = is_new || now >= answered + ECHO_EACH;
        let held = Held {
            name: name.to_owned(),
            session: new.session,
            seq: new.seq,
            heard: now,
            answered: if has_to_answer { now } else { answered },
        };
        self.all.insert(stream, held);
        let props = [
            val("from", from(stream)),
            val("name", name),
            val("state", new.state),
        ];
        page.message("hold", CONTROLLERS, &props);
        let echo = has_to_answer.then_some(PadEcho {
            session: new.session,
            seq: new.seq,
        });
        Heard { echo, is_new }
    }

    pub fn leave(&mut self, stream: u64, page: &mut Page) {
        if self.all.remove(&stream).is_some() {
            page.message("leave", CONTROLLERS, &[val("from", from(stream))]);
        }
    }

    pub fn gone(&mut self, stream: u64, page: &mut Page) {
        self.leave(stream, page);
        self.stopped.remove(&stream);
    }

    /// Someone here doesn't want it. Returns the session, which has to be told.
    pub fn stop(&mut self, stream: u64, page: &mut Page) -> Option<u32> {
        let session = self.all.get(&stream)?.session;
        self.stopped.insert(stream, session);
        self.leave(stream, page);
        Some(session)
    }

    pub fn next(&self) -> Option<u64> {
        self.all.values().map(|held| held.heard + GONE).min()
    }

    pub fn tick(&mut self, now: u64, page: &mut Page) {
        for stream in self.streams() {
            if self.all[&stream].heard + GONE <= now {
                self.leave(stream, page);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_the_same_again_and_again() {
        let mut holder = Holder::default();
        holder.hold("south=1", 1000);
        assert!(holder.poll(1, 1000).is_some());
        assert!(holder.poll(1, 1010).is_none());
        assert!(holder.poll(1, 1025).is_some());
        holder.hold("", 1030);
        assert!(holder.poll(1, 1033).is_some());
        assert!(holder.poll(1, 2000).is_some());
        assert!(holder.poll(1, 2100).is_none());
        assert!(holder.is_lost(2100));
        holder.hear(1, PadEcho { session: 1, seq: 4 });
        assert!(!holder.is_lost(2100));
    }

    #[test]
    fn what_was_overtaken_is_left_out() {
        let (mut pads, mut page) = (Pads::default(), Page::new(()));
        let state = |session, seq| PadState {
            session,
            seq,
            state: String::new(),
        };
        assert!(pads.hear(7, "Phone", state(1, 2), 1000, &mut page).is_new);
        assert!(!pads.hear(7, "Phone", state(1, 3), 1010, &mut page).is_new);
        assert!(
            pads.hear(7, "Phone", state(1, 1), 1020, &mut page)
                .echo
                .is_none()
        );
        assert_eq!(pads.stop(7, &mut page), Some(1));
        pads.hear(7, "Phone", state(1, 9), 1030, &mut page);
        assert!(!pads.has(7));
        // They want to again.
        assert!(pads.hear(7, "Phone", state(2, 10), 1040, &mut page).is_new);
        pads.tick(3000, &mut page);
        assert!(!pads.has(7));
    }
}

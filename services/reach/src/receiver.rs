//! The side of an input session where something happens. It has no network and no clock either, see [`crate::sender`].
//!
//! What is held here is only lent: without news for [`LEASE`], everything is let go of.

use std::collections::BTreeMap;

use crate::codes;
use crate::sender::LEASE;
use crate::wire::{BUTTONS, Desk, Echo, Event, Hands, Sum, UNIT, What, bit};

/// What someone did longer ago isn't done any more, as it may no longer be what they want.
const STALE: f64 = 1000.0;
/// Keys are only pressed again while the news are as fresh as that.
const REPEATS: u64 = 250;
const REPEAT_AFTER: u64 = 400;
const REPEAT_EACH: u64 = 33;
/// How often to answer if nothing is urgent
const ECHO_EACH: u64 = 30;

/// How many events there can be in a second, and at once
const RATE: f64 = 500.0;
const BURST: f64 = 200.0;

/// Nobody scrolls further at once, in logical pixels.
const FARTHEST: f64 = 4000.0;

/// How much faster or slower the clock of the other side may be
const DRIFT: f64 = 0.000_2;

/// Texts over the stream that have arrived before their event, and how long they can be
const MOST_LONG: usize = 32;
pub const LONGEST_LONG: usize = 4096;

/// What should happen now
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// In logical pixels
    Move(f64, f64),
    Press(u8),
    Release(u8),
    /// To the right and down, in logical pixels
    Scroll(f64, f64),
    ScrollStart,
    ScrollEnd,
    KeyDown {
        code: &'static str,
        key: String,
        text: String,
        mods: u8,
        is_repeat: bool,
    },
    KeyUp {
        code: &'static str,
    },
    Text(String),
    Desk(Desk),
}

#[derive(Debug, Clone)]
struct Held {
    code: &'static str,
    number: u8,
    key: String,
    text: String,
    mods: u8,
}

#[derive(Debug)]
pub struct Receiver {
    session: u32,
    /// The newest datagram
    seq: u32,
    time: u32,
    /// When that came
    came: u64,
    /// When something came the last time that wasn't late
    heard: Option<u64>,
    /// How far our clock is ahead of the other one, with the fastest way that a datagram has found so far
    ahead: Option<(f64, u64)>,
    /// Up to where the pointer has moved
    moved: Sum,
    /// Where it should be
    target: Sum,
    scrolled: Sum,
    has_fingers: bool,
    /// The number of the last event that was done
    done: u32,
    keys: Vec<Held>,
    buttons: u8,
    /// The number of the key that is pressed again next, and when
    repeat: Option<(u8, u64)>,
    tokens: f64,
    filled: u64,
    long: BTreeMap<u32, String>,
    missed: u32,
    /// When to answer, and when that was done last
    owes: Option<u64>,
    answered: u64,
}

impl Receiver {
    pub fn new(session: u32, now: u64) -> Self {
        Self {
            session,
            seq: 0,
            time: 0,
            came: now,
            heard: None,
            ahead: None,
            moved: (0, 0),
            target: (0, 0),
            scrolled: (0, 0),
            has_fingers: false,
            done: 0,
            keys: Vec::new(),
            buttons: 0,
            repeat: None,
            tokens: BURST,
            filled: now,
            long: BTreeMap::new(),
            missed: 0,
            owes: None,
            answered: 0,
        }
    }

    pub fn session(&self) -> u32 {
        self.session
    }

    pub fn holds_button(&self) -> bool {
        self.buttons != 0
    }

    /// How many events came too late since the last time that someone has asked
    pub fn take_missed(&mut self) -> u32 {
        std::mem::take(&mut self.missed)
    }

    /// When the last news came
    pub fn heard(&self) -> Option<u64> {
        self.heard
    }

    // -- Datagrams ------------------------------------------------------------------------

    pub fn hear(&mut self, data: &[u8], now: u64, acts: &mut Vec<Act>) {
        let Some(hands) = Hands::decode(data).filter(|h| h.session == self.session) else {
            return;
        };
        self.tick(now, acts);
        let ahead = self.learn_clock(hands.time, now);
        let age = |time: u32| now as f64 - ahead - f64::from(time);
        let is_stale = age(hands.time) > STALE;
        let is_newer = hands.seq > self.seq;
        if is_newer {
            self.seq = hands.seq;
            self.time = hands.time;
            self.came = now;
            self.target = hands.moved;
            // What was held up on its way says nothing about what is held now.
            if age(hands.time) <= LEASE as f64 {
                self.heard = Some(now);
            }
            if is_stale {
                self.moved = hands.moved;
                self.scrolled = hands.scrolled;
            }
        }
        let was = self.done;
        for (i, event) in hands.events.iter().enumerate() {
            let number = hands.first.saturating_add(i as u32);
            if number <= self.done {
                continue;
            }
            // There may be some missing in between, and there may be too many. The other side sends them again.
            if number != self.done + 1 || !self.take_token(now) {
                break;
            }
            if !self.event(event, age(event.time) > STALE, now, acts) {
                break;
            }
            self.done = number;
        }
        if is_newer {
            self.scroll(&hands, acts);
            if self.done == hands.last {
                self.let_go_of_others(&hands, acts);
            }
        }
        self.move_to(self.target, acts);
        let due = match self.done == was {
            true => (self.answered + ECHO_EACH).max(now),
            false => now,
        };
        self.owes = Some(self.owes.map_or(due, |old| old.min(due)));
    }

    /// The fastest datagram says how the clocks differ, and the others by how much they are late. Clocks don't run at quite the
    /// same speed, so this follows slowly.
    fn learn_clock(&mut self, time: u32, now: u64) -> f64 {
        let new = now as f64 - f64::from(time);
        let ahead = match self.ahead {
            Some((old, since)) => new.min(old + now.saturating_sub(since) as f64 * DRIFT),
            None => new,
        };
        self.ahead = Some((ahead, now));
        ahead
    }

    fn take_token(&mut self, now: u64) -> bool {
        let time = now.saturating_sub(self.filled) as f64 / 1000.0;
        self.filled = now;
        self.tokens = (self.tokens + time * RATE).min(BURST);
        let has_one = self.tokens >= 1.0;
        self.tokens -= if has_one { 1.0 } else { 0.0 };
        has_one
    }

    fn move_to(&mut self, to: Sum, acts: &mut Vec<Act>) {
        let by = |to: i32, from: i32| f64::from(to.wrapping_sub(from)) * UNIT;
        let (x, y) = (by(to.0, self.moved.0), by(to.1, self.moved.1));
        self.moved = to;
        if (x, y) != (0.0, 0.0) {
            acts.push(Act::Move(x, y));
        }
    }

    /// Returns whether it is done, also if that means that nothing happens.
    fn event(&mut self, event: &Event, is_stale: bool, now: u64, acts: &mut Vec<Act>) -> bool {
        if let What::Long(number) = event.what
            && !is_stale
            && !self.long.contains_key(&number)
        {
            // It is still on its way, over the stream.
            return false;
        }
        if is_stale && !event.what.is_release() {
            if let What::Long(number) = event.what {
                self.long.remove(&number);
            }
            self.missed += 1;
            return true;
        }
        match &event.what {
            What::Press(button) if self.buttons & bit(*button) == 0 => {
                // It is about what was below the pointer at that time.
                self.move_to(event.at, acts);
                self.buttons |= bit(*button);
                acts.push(Act::Press(*button));
            }
            What::Release(button) if self.buttons & bit(*button) != 0 => {
                if !is_stale {
                    self.move_to(event.at, acts);
                }
                self.release(*button, acts);
            }
            What::KeyDown {
                code,
                mods,
                key,
                text,
            } => {
                let Some(name) = codes::name(*code) else {
                    return true;
                };
                if self.keys.iter().any(|h| h.number == *code) {
                    return true;
                }
                let held = Held {
                    code: name,
                    number: *code,
                    key: key.clone(),
                    text: text.clone(),
                    mods: *mods,
                };
                acts.push(held.down(false));
                self.keys.push(held);
                if !codes::is_modifier(name) {
                    self.repeat = Some((*code, now + REPEAT_AFTER));
                }
            }
            What::KeyUp(code) => self.key_up(*code, acts),
            What::Text(text) => acts.push(Act::Text(text.clone())),
            What::Long(number) => {
                let text = self.long.remove(number).unwrap_or_default();
                acts.push(Act::Text(text));
            }
            What::Desk(desk) => acts.push(Act::Desk(*desk)),
            What::Press(_) | What::Release(_) => {}
        }
        true
    }

    fn release(&mut self, button: u8, acts: &mut Vec<Act>) {
        self.buttons &= !bit(button);
        acts.push(Act::Release(button));
    }

    fn key_up(&mut self, code: u8, acts: &mut Vec<Act>) {
        if let Some(at) = self.keys.iter().position(|h| h.number == code) {
            let Held { code, .. } = self.keys.remove(at);
            acts.push(Act::KeyUp { code });
        }
        if self.repeat.is_some_and(|(repeated, _)| repeated == code) {
            self.repeat = None;
        }
    }

    fn scroll(&mut self, hands: &Hands, acts: &mut Vec<Act>) {
        let by = |to: i32, from: i32| {
            let by = f64::from(to.wrapping_sub(from)) * UNIT;
            by.clamp(-FARTHEST, FARTHEST)
        };
        let (x, y) = (
            by(hands.scrolled.0, self.scrolled.0),
            by(hands.scrolled.1, self.scrolled.1),
        );
        self.scrolled = hands.scrolled;
        let was_there = self.has_fingers;
        if hands.has_fingers && !was_there {
            self.has_fingers = true;
            acts.push(Act::ScrollStart);
        }
        if (x, y) != (0.0, 0.0) {
            acts.push(Act::Scroll(x, y));
        }
        if !hands.has_fingers && was_there {
            self.has_fingers = false;
            acts.push(Act::ScrollEnd);
        }
    }

    /// All events were done, so what isn't held there can't be held here. The other way round, it isn't pressed: that was too
    /// long ago.
    fn let_go_of_others(&mut self, hands: &Hands, acts: &mut Vec<Act>) {
        let keys: Vec<u8> = self.keys.iter().map(|h| h.number).collect();
        for code in keys {
            if !hands.keys.contains(&code) {
                self.key_up(code, acts);
            }
        }
        for button in 0..BUTTONS {
            if self.buttons & !hands.buttons & bit(button) != 0 {
                self.release(button, acts);
            }
        }
    }

    /// Text that has come over the stream. The event for it says when it is inserted.
    pub fn long(&mut self, number: u32, text: String) {
        if self.long.len() < MOST_LONG && text.len() <= LONGEST_LONG {
            self.long.insert(number, text);
        }
    }

    // -- Time -------------------------------------------------------------------------------

    /// When to call [`Receiver::tick`] and [`Receiver::echo`] if nothing else happens
    pub fn next(&self) -> Option<u64> {
        let lease = self.lease_end();
        let repeat = self.repeat.map(|(_, next)| next);
        [lease, repeat, self.owes].into_iter().flatten().min()
    }

    fn lease_end(&self) -> Option<u64> {
        let is_held = !self.keys.is_empty() || self.buttons != 0 || self.has_fingers;
        is_held.then(|| self.heard.unwrap_or(0) + LEASE)
    }

    pub fn tick(&mut self, now: u64, acts: &mut Vec<Act>) {
        if self.lease_end().is_some_and(|end| end <= now) {
            self.release_all(acts);
        }
        if let Some((code, next)) = self.repeat
            && next <= now
        {
            let is_fresh = self.heard.is_some_and(|heard| now - heard <= REPEATS);
            match self.keys.iter().find(|h| h.number == code) {
                Some(held) if is_fresh => {
                    acts.push(held.down(true));
                    self.repeat = Some((code, now + REPEAT_EACH));
                }
                _ => self.repeat = None,
            }
        }
    }

    pub fn release_all(&mut self, acts: &mut Vec<Act>) {
        self.repeat = None;
        for Held { code, .. } in std::mem::take(&mut self.keys).into_iter().rev() {
            acts.push(Act::KeyUp { code });
        }
        for button in 0..BUTTONS {
            if self.buttons & bit(button) != 0 {
                self.release(button, acts);
            }
        }
        if std::mem::take(&mut self.has_fingers) {
            acts.push(Act::ScrollEnd);
        }
    }

    /// The answer, if it is time for one
    pub fn echo(&mut self, now: u64) -> Option<Vec<u8>> {
        if self.seq == 0 || self.owes.is_none_or(|due| due > now) {
            return None;
        }
        self.owes = None;
        self.answered = now;
        let echo = Echo {
            session: self.session,
            seq: self.seq,
            time: self.time,
            held: u16::try_from(now - self.came).unwrap_or(u16::MAX),
            done: self.done,
        };
        Some(echo.encode())
    }
}

impl Held {
    fn down(&self, is_repeat: bool) -> Act {
        Act::KeyDown {
            code: self.code,
            key: self.key.clone(),
            text: self.text.clone(),
            mods: self.mods,
            is_repeat,
        }
    }
}

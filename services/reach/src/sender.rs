//! The side of an input session where the hands are. It has no network and no clock: whoever uses it says what time it is, in
//! milliseconds that never go back, and sends what comes out of [`Sender::poll`] as datagrams.

use std::collections::VecDeque;

use crate::codes;
use crate::wire::{
    BUTTONS, Desk, Echo, Event, Hands, LONGEST_TEXT, MOST_KEYS, Sum, UNIT, What, bit,
};

/// Not more often than that, however fast someone moves
const EACH: u64 = 8;
/// How often to say the same again while something is held or not confirmed. It also keeps the radio of a laptop awake.
const AGAIN: u64 = 20;
/// How often while the pointer is over there
const WATCHING: u64 = 100;
/// How often to try if nobody answers
const LOST: u64 = 200;
/// Without an answer for so long, the other side has let go of everything.
pub const LEASE: u64 = 500;

/// More events at once can only be a mistake.
const MOST_WAITING: usize = 512;

/// Movement that is less than a step of the sum, until there is more
#[derive(Debug, Clone, Copy, Default)]
struct Rest {
    x: f64,
    y: f64,
}

impl Rest {
    /// Returns whether the sum is different now.
    fn add(&mut self, sum: &mut Sum, x: f64, y: f64) -> bool {
        let step = |rest: &mut f64, by: f64| {
            let by = if by.is_finite() { by } else { 0.0 };
            *rest += by.clamp(-1e4, 1e4) / UNIT;
            let whole = rest.trunc();
            *rest -= whole;
            whole as i32
        };
        let by = (step(&mut self.x, x), step(&mut self.y, y));
        *sum = (sum.0.wrapping_add(by.0), sum.1.wrapping_add(by.1));
        by != (0, 0)
    }
}

#[derive(Debug)]
pub struct Sender {
    start: u64,
    hands: Hands,
    moved: Rest,
    scrolled: Rest,
    events: VecDeque<Event>,
    /// Something has changed since the last datagram.
    is_new: bool,
    /// The first datagram that had the last change
    changed: u32,
    confirmed: u32,
    sent: Option<u64>,
    /// Since when nobody has answered
    waiting: Option<u64>,
    is_lost: bool,
    is_watching: bool,
    rtt: Option<f64>,
}

impl Sender {
    /// With `is_watching`, it says something all the time, so that both sides notice quickly if the other one is gone.
    pub fn new(session: u32, is_watching: bool, now: u64) -> Self {
        let hands = Hands {
            session,
            first: 1,
            ..Hands::default()
        };
        Self {
            start: now,
            hands,
            moved: Rest::default(),
            scrolled: Rest::default(),
            events: VecDeque::new(),
            is_new: true,
            changed: 0,
            confirmed: 0,
            sent: None,
            waiting: None,
            is_lost: false,
            is_watching,
            rtt: None,
        }
    }

    /// Nobody has answered for so long that nothing is held there any more. New keys and buttons don't count until someone does.
    pub fn is_lost(&self) -> bool {
        self.is_lost
    }

    /// There and back, in milliseconds
    pub fn rtt(&self) -> Option<f64> {
        self.rtt
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty() && !self.is_new && self.confirmed >= self.changed
    }

    // -- What the hands do ----------------------------------------------------------------

    /// In logical pixels, with the acceleration that there is here
    pub fn move_by(&mut self, x: f64, y: f64) {
        self.is_new |= self.moved.add(&mut self.hands.moved, x, y);
    }

    /// To the right and down, in logical pixels
    pub fn scroll_by(&mut self, x: f64, y: f64) {
        self.is_new |= self.scrolled.add(&mut self.hands.scrolled, x, y);
    }

    pub fn set_fingers(&mut self, has_fingers: bool) {
        self.is_new |= self.hands.has_fingers != has_fingers;
        self.hands.has_fingers = has_fingers;
    }

    /// Returns whether it will arrive, as far as anyone knows.
    pub fn press(&mut self, button: u8, now: u64) -> bool {
        if button >= BUTTONS || self.hands.buttons & bit(button) != 0 {
            return false;
        }
        let is_sent = self.push(What::Press(button), now);
        if is_sent {
            self.hands.buttons |= bit(button);
        }
        is_sent
    }

    pub fn release(&mut self, button: u8, now: u64) -> bool {
        if self.hands.buttons & bit(button) == 0 {
            return false;
        }
        self.hands.buttons &= !bit(button);
        self.push(What::Release(button), now)
    }

    pub fn key_down(&mut self, code: &str, mods: u8, key: &str, text: &str, now: u64) -> bool {
        let Some(code) = codes::number(code) else {
            return false;
        };
        // The other side presses it again and again by itself.
        if self.hands.keys.contains(&code) {
            return true;
        }
        if self.hands.keys.len() >= MOST_KEYS || !codes::is_key(key) {
            return false;
        }
        let down = What::KeyDown {
            code,
            mods,
            key: key.to_owned(),
            text: text.to_owned(),
        };
        let is_sent = self.push(down, now);
        if is_sent {
            self.hands.keys.push(code);
        }
        is_sent
    }

    pub fn key_up(&mut self, code: &str, now: u64) -> bool {
        let held = codes::number(code);
        let Some(at) = self.hands.keys.iter().position(|k| Some(*k) == held) else {
            return false;
        };
        let code = self.hands.keys.remove(at);
        self.push(What::KeyUp(code), now)
    }

    /// Text that fits into a datagram, see [`Sender::long`]
    pub fn text(&mut self, text: &str, now: u64) -> bool {
        text.len() <= LONGEST_TEXT && self.push(What::Text(text.to_owned()), now)
    }

    /// Text that was sent over the stream by this number
    pub fn long(&mut self, number: u32, now: u64) -> bool {
        self.push(What::Long(number), now)
    }

    pub fn desk(&mut self, desk: Desk, now: u64) -> bool {
        self.push(What::Desk(desk), now)
    }

    pub fn release_all(&mut self, now: u64) {
        for code in std::mem::take(&mut self.hands.keys) {
            self.push(What::KeyUp(code), now);
        }
        for button in 0..BUTTONS {
            self.release(button, now);
        }
        self.set_fingers(false);
    }

    fn push(&mut self, what: What, now: u64) -> bool {
        let is_full = self.is_lost || self.events.len() >= MOST_WAITING;
        // What is let go of is let go of in any case.
        if is_full && !what.is_release() {
            return false;
        }
        self.events.push_back(Event {
            time: self.time(now),
            at: self.hands.moved,
            what,
        });
        self.hands.last += 1;
        self.is_new = true;
        true
    }

    fn time(&self, now: u64) -> u32 {
        now.saturating_sub(self.start) as u32
    }

    // -- What goes there and comes back ---------------------------------------------------------

    /// When to call [`Sender::poll`] if nothing else happens. `None` if there is nothing to say.
    pub fn next(&self) -> Option<u64> {
        let Some(sent) = self.sent else {
            return Some(self.start);
        };
        let is_held = self.hands.buttons != 0 || !self.hands.keys.is_empty();
        let is_open = is_held || self.hands.has_fingers || self.confirmed < self.changed;
        let after = match () {
            () if self.is_lost => LOST,
            () if self.is_new => EACH,
            () if is_open || !self.events.is_empty() => AGAIN,
            () if self.is_watching => WATCHING,
            () => return None,
        };
        Some(sent + after)
    }

    /// The next datagram, of at most `most` bytes, if it is time for one
    pub fn poll(&mut self, now: u64, most: usize) -> Option<Vec<u8>> {
        if self.next().is_none_or(|next| next > now) {
            return None;
        }
        if self.waiting.is_some_and(|since| now - since > LEASE) {
            self.is_lost = true;
        }
        self.waiting.get_or_insert(now);
        self.sent = Some(now);
        self.hands.seq += 1;
        self.hands.time = self.time(now);
        self.hands.first = self.hands.last + 1 - self.events.len() as u32;
        if std::mem::take(&mut self.is_new) {
            self.changed = self.hands.seq;
        }
        Some(self.hands.encode(self.events.iter(), most))
    }

    /// Something has come back. Returns whether it was about this.
    pub fn hear(&mut self, data: &[u8], now: u64) -> bool {
        let Some(echo) = Echo::decode(data) else {
            return false;
        };
        let is_ours = echo.session == self.hands.session
            && echo.seq <= self.hands.seq
            && echo.done <= self.hands.last;
        if !is_ours || echo.seq < self.confirmed {
            return false;
        }
        // One that was under way for a long time says nothing about now.
        let there_and_back = u64::from(self.time(now).saturating_sub(echo.time));
        if there_and_back > LEASE + u64::from(echo.held) {
            return false;
        }
        let rtt = there_and_back.saturating_sub(echo.held.into()) as f64;
        self.rtt = Some(self.rtt.map_or(rtt, |old| old + (rtt - old) / 8.0));
        self.confirmed = echo.seq;
        self.waiting = None;
        self.is_lost = false;
        let first = self.hands.last + 1 - self.events.len() as u32;
        let done = (echo.done + 1).saturating_sub(first) as usize;
        self.events.drain(..done.min(self.events.len()));
        true
    }
}

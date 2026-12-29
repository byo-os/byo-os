//! How much to send, so that what someone sees is never old. What counts is how many bytes are on their way: as many as the
//! connection takes in the time there and back, and a bit more, so that it is always busy. While there is no space, newer
//! pictures take the place of those that weren't sent. If the connection is slow, photos get coarser first, and then frames
//! smaller.
//!
//! How fast it is follows from how much arrives in which time. Someone who sends little only measures themselves, so that never
//! makes it slower. If answers take longer than they should, something waits on the way, and there is less.

use std::collections::VecDeque;

use crate::lossy::{COARSEST, FINEST};

/// More only wait somewhere.
const MOST_FRAMES: usize = 32;

/// So long one frame should take, in milliseconds
const GOAL: f64 = 50.0;

/// In bytes
const SMALLEST: f64 = 2_000.0;
const LARGEST: f64 = 6_000_000.0;

/// Bytes in a millisecond: 1 Mbit/s until it is known, and what nobody is slower or faster than
const FIRST: f64 = 125.0;
const SLOWEST: f64 = 4.0;
const FASTEST: f64 = 2_000_000.0;

/// How long nothing takes, in milliseconds, until it is known
const DELAY: f64 = 100.0;

/// The shortest way there and back is only true for so long, as it can become another one.
const TRUE_FOR: u64 = 10_000;

/// If answers are late for so long, although there is less already, the way itself has become longer.
const LATE_FOR: u64 = 1_500;

/// What may wait on the way, in milliseconds
const LATE: f64 = 30.0;

/// A photo that has just appeared looks well with this.
const USUAL: u8 = 6;

/// With so much space for a frame, there is no reason for coarse photos.
const ENOUGH: f64 = 150_000.0;

struct Sent {
    number: u32,
    bytes: usize,
    /// In milliseconds
    at: u64,
    /// How much had arrived when it was sent, and when that was
    before: u64,
    before_at: u64,
    /// There was space for more, so it says nothing about the connection.
    is_small: bool,
}

pub struct Rate {
    waiting: VecDeque<Sent>,
    on_way: usize,
    /// Bytes in a millisecond
    speed: f64,
    /// Nobody wants more than this.
    most: f64,
    /// How long nothing takes, in milliseconds, and when that was last so
    delay: f64,
    delay_at: u64,
    is_delay_known: bool,
    /// How much this changes by itself
    jitter: f64,
    /// Until it has been found out how fast it is
    is_starting: bool,
    /// Send little until then, to find out `delay` again. The number is the shortest so far.
    probe: Option<(u64, f64)>,
    late_since: Option<u64>,
    lowered_at: u64,
    /// All bytes that have arrived, and when the last ones have
    arrived: u64,
    arrived_at: u64,
    /// What was on its way when there was too little to send
    small_until: u64,
    coarseness: u8,
}

impl Default for Rate {
    fn default() -> Self {
        Self::with_speed(FIRST)
    }
}

impl Rate {
    /// With what [`Rate::speed`] was when there was a connection to the same computer
    pub fn with_speed(speed: f64) -> Self {
        let speed = if speed.is_finite() { speed } else { FIRST };
        Self {
            waiting: VecDeque::new(),
            on_way: 0,
            speed: speed.clamp(SLOWEST, FASTEST),
            most: FASTEST,
            delay: DELAY,
            delay_at: 0,
            is_delay_known: false,
            jitter: 0.0,
            is_starting: true,
            probe: None,
            late_since: None,
            lowered_at: 0,
            arrived: 0,
            arrived_at: 0,
            small_until: 0,
            coarseness: USUAL,
        }
    }

    /// Bytes in a millisecond
    pub fn speed(&self) -> f64 {
        self.speed.min(self.most)
    }

    /// The time there and back, in milliseconds
    pub fn delay(&self) -> f64 {
        self.delay
    }

    /// Never more than this many bytes in a millisecond, such as where people pay for them
    pub fn set_most(&mut self, most: f64) {
        self.most = if most.is_finite() { most } else { FASTEST }.clamp(SLOWEST, FASTEST);
    }

    /// What someone else knows about the connection: the time there and back in milliseconds, and bytes in a millisecond, or 0
    /// if they don't. If it is another one now, all begins anew with a part of the old speed.
    pub fn hint(&mut self, delay: f64, speed: f64) {
        if delay.is_finite() && delay > 0.0 {
            let is_other = self.is_delay_known && delay > self.delay * 2.0 + 50.0;
            if is_other {
                self.speed = (self.speed / 4.0).max(SLOWEST);
                self.is_starting = true;
                self.probe = None;
                self.late_since = None;
            }
            if is_other || !self.is_delay_known {
                self.delay = delay;
                self.is_delay_known = true;
                self.delay_at = self.arrived_at;
            }
        }
        if speed.is_finite() && speed > 0.0 && self.is_starting {
            // It may be wrong, so this isn't all of it.
            self.speed = self.speed.max(speed * 0.7).min(FASTEST);
        }
    }

    /// How many bytes may be on their way
    fn limit(&self) -> f64 {
        let speed = self.speed();
        if self.probe.is_some() {
            return (speed * self.delay * 0.5).max(SMALLEST);
        }
        let more = match self.is_starting {
            // This is how it gets faster.
            true => speed * 90.0,
            // Someone who is far away doesn't need more, but it has to be enough to notice that there could be more.
            false => (speed * GOAL).min(90_000.0 + speed * (4.0 + self.delay / 20.0)),
        };
        (speed * self.delay + more).max(SMALLEST * 4.0)
    }

    /// How large a frame should be. Large ones on a long way would look like something that waits there.
    fn frame(&self) -> f64 {
        let limit = self.limit();
        let more = limit - self.speed() * self.delay;
        (self.speed() * GOAL).min((more / 2.0).max(limit / 20.0))
    }

    pub fn can_send(&self) -> bool {
        // Not for the little that a small answer has made free
        let least = (self.frame() / 2.0).max(SMALLEST);
        let is_space = self.on_way as f64 + least <= self.limit();
        self.waiting.is_empty() || self.waiting.len() < MOST_FRAMES && is_space
    }

    /// Nobody waits for more if there is nothing on its way.
    pub fn is_idle(&self) -> bool {
        self.waiting.is_empty()
    }

    /// Whether there is much space, so that something that nobody waits for can be sent
    pub fn is_calm(&self) -> bool {
        self.waiting.is_empty() || (self.on_way * 2) as f64 <= self.limit()
    }

    /// How many bytes the next frame can have
    pub fn bytes(&self) -> usize {
        let free = self.limit() - self.on_way as f64;
        self.frame().min(free).clamp(SMALLEST, LARGEST) as usize
    }

    pub fn coarseness(&self) -> u8 {
        self.coarseness
    }

    pub fn sent(&mut self, number: u32, bytes: usize, now: u64) {
        let wanted = self.bytes();
        if bytes * 10 >= wanted * 8 && self.speed() * GOAL < ENOUGH {
            self.coarseness = (self.coarseness + 1).min(COARSEST / 2);
        } else {
            self.coarseness = (self.coarseness - 1).max(FINEST + 1);
        }
        if self.waiting.is_empty() {
            // Nothing was on its way before, so that time doesn't count.
            self.arrived_at = now;
        }
        self.on_way += bytes;
        if (self.on_way as f64) < self.limit() * 0.8 {
            self.small_until = self.arrived + self.on_way as u64;
        }
        self.waiting.push_back(Sent {
            number,
            bytes,
            at: now,
            before: self.arrived,
            before_at: self.arrived_at,
            is_small: self.arrived < self.small_until,
        });
    }

    /// The other side has this one. Those before it must have come as well, as all are sent one after the other.
    pub fn arrived(&mut self, number: u32, now: u64) {
        let Some(at) = self.waiting.iter().position(|s| s.number == number) else {
            return;
        };
        for before in self.waiting.drain(..at) {
            self.on_way -= before.bytes;
            self.arrived += before.bytes as u64;
        }
        self.arrived_alone(number, now);
    }

    /// The other side has this one. Others can still be on their way, if there are several streams.
    pub fn arrived_alone(&mut self, number: u32, now: u64) {
        let Some(sent) = self.take(number) else {
            return;
        };
        self.arrived += sent.bytes as u64;
        self.arrived_at = now;
        self.measure_delay(now.saturating_sub(sent.at) as f64, now);
        // What has arrived since the last answer before it was sent, so all of these were on the way together.
        let time = now.saturating_sub(sent.before_at).max(1) as f64;
        let speed = (self.arrived - sent.before) as f64 / time;
        let late = now.saturating_sub(sent.at) as f64 - self.delay;
        self.measure_speed(speed, late, sent.is_small, now);
    }

    /// It never comes, as its stream was ended.
    pub fn forget(&mut self, number: u32) {
        self.take(number);
    }

    fn take(&mut self, number: u32) -> Option<Sent> {
        let at = self.waiting.iter().position(|s| s.number == number)?;
        let sent = self.waiting.remove(at)?;
        self.on_way -= sent.bytes;
        Some(sent)
    }

    fn measure_delay(&mut self, delay: f64, now: u64) {
        if !self.is_delay_known || delay <= self.delay + 2.0 {
            if self.is_delay_known {
                self.jitter = self.jitter * 0.9 + (delay - self.delay).abs().min(50.0) * 0.1;
            }
            self.delay = if self.is_delay_known {
                self.delay.min(delay)
            } else {
                delay
            };
            self.is_delay_known = true;
            self.delay_at = now;
        }
        if let Some((end, shortest)) = &mut self.probe {
            *shortest = shortest.min(delay);
            if now >= *end {
                self.delay = *shortest;
                self.delay_at = now;
                self.probe = None;
                // The speed has suffered from what was only the way.
                self.is_starting |= self.late_since.take().is_some();
            }
        } else if now.saturating_sub(self.delay_at) > TRUE_FOR {
            self.begin_probe(now);
        }
    }

    fn begin_probe(&mut self, now: u64) {
        // Until what is on its way now has gone, and something else was there and back
        let gone = self.on_way as f64 / self.speed().max(1.0);
        let time = (self.delay.max(20.0) + gone).min(2_000.0) as u64 + 100;
        self.probe = Some((now + time, f64::INFINITY));
    }

    fn measure_speed(&mut self, speed: f64, late: f64, is_small: bool, now: u64) {
        // A bit always waits, if it is busy.
        let usual = (self.limit() / self.speed() - self.delay).max(0.0);
        let usual = if self.probe.is_some() { GOAL } else { usual };
        if late > usual + LATE + self.jitter * 2.0 {
            self.is_starting = false;
            if self.lowered_at + self.delay as u64 <= now {
                self.lowered_at = now;
                self.speed = (speed.min(self.speed) * 0.85).max(SLOWEST);
            }
            let since = *self.late_since.get_or_insert(now);
            if since + LATE_FOR < now && self.probe.is_none() {
                self.begin_probe(now);
            }
            return;
        }
        if late > LATE + self.jitter * 2.0 {
            self.is_starting = false;
        }
        self.late_since = None;
        if speed > self.speed {
            self.speed = speed.min(FASTEST);
        } else if !is_small && self.probe.is_none() {
            self.speed += (speed - self.speed) * 0.1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A connection that takes `speed` bytes in a millisecond, and `delay` milliseconds there and back
    struct Line {
        speed: f64,
        delay: u64,
        rate: Rate,
        now: u64,
        next: u32,
        /// When the last byte so far is through
        free_at: f64,
        answers: VecDeque<(u64, u32)>,
        bytes: u64,
        /// The longest that something had to wait
        longest: f64,
    }

    impl Line {
        fn new(speed: f64, delay: u64) -> Self {
            Self {
                speed,
                delay,
                rate: Rate::default(),
                now: 1000,
                next: 0,
                free_at: 0.0,
                answers: VecDeque::new(),
                bytes: 0,
                longest: 0.0,
            }
        }

        /// For so many milliseconds. `most` says how many bytes there are for each frame.
        fn run(&mut self, time: u64, most: impl Fn(u32) -> usize) {
            for _ in 0..time {
                self.now += 1;
                while self.answers.front().is_some_and(|a| a.0 <= self.now) {
                    let (_, number) = self.answers.pop_front().unwrap();
                    self.rate.arrived(number, self.now);
                }
                while self.rate.can_send() {
                    let bytes = self.rate.bytes().min(most(self.next));
                    if bytes == 0 {
                        break;
                    }
                    self.rate.sent(self.next, bytes, self.now);
                    self.bytes += bytes as u64;
                    let start = self.free_at.max(self.now as f64);
                    self.free_at = start + bytes as f64 / self.speed;
                    self.longest = self.longest.max(self.free_at - self.now as f64);
                    let back = self.free_at.ceil() as u64 + self.delay;
                    self.answers.push_back((back, self.next));
                    self.next += 1;
                }
            }
        }

        /// How much of the connection was used, in percent
        fn used(&mut self, time: u64) -> u64 {
            let before = self.bytes;
            self.run(time, |_| usize::MAX);
            ((self.bytes - before) as f64 / (self.speed * time as f64) * 100.0) as u64
        }
    }

    #[test]
    fn it_finds_out_how_fast_it_is() {
        let mut slow = Line::new(125.0, 200);
        slow.run(10_000, |_| usize::MAX);
        assert!(slow.rate.bytes() < 10_000);
        assert!(slow.rate.coarseness() > USUAL);
        let mut fast = Line::new(50_000.0, 2);
        fast.run(5_000, |_| usize::MAX);
        assert!(fast.rate.speed() > 30_000.0, "{}", fast.rate.speed());
        assert!(fast.rate.coarseness() < USUAL);
    }

    #[test]
    fn far_away_but_fast() {
        // 50 Mbit/s and 200 ms
        let mut line = Line::new(6250.0, 200);
        line.run(6_000, |_| usize::MAX);
        let used = line.used(20_000);
        assert!(used > 80, "{used} %");
    }

    #[test]
    fn slow_and_far_away() {
        // 1 Mbit/s and 200 ms. Nothing may wait long, also at the start.
        let mut line = Line::new(125.0, 200);
        line.run(30_000, |_| usize::MAX);
        assert!(line.longest <= 210.0, "{}", line.longest);
        let used = line.used(10_000);
        assert!(used > 80, "{used} %");
    }

    #[test]
    fn slower_and_faster_again() {
        let mut line = Line::new(6250.0, 20);
        line.run(5_000, |_| usize::MAX);
        line.speed = 125.0;
        line.run(4_000, |_| usize::MAX);
        line.longest = 0.0;
        line.run(5_000, |_| usize::MAX);
        assert!(line.longest < 300.0, "{}", line.longest);
        line.speed = 6250.0;
        line.run(10_000, |_| usize::MAX);
        let used = line.used(5_000);
        assert!(used > 80, "{used} %");
    }

    #[test]
    fn a_way_that_gets_longer() {
        let mut line = Line::new(1250.0, 20);
        line.run(5_000, |_| usize::MAX);
        line.delay = 200;
        line.run(20_000, |_| usize::MAX);
        let used = line.used(10_000);
        assert!(used > 70, "{used} %");
        assert!(line.rate.delay() < 260.0, "{}", line.rate.delay());
    }

    #[test]
    fn little_says_nothing_about_the_speed() {
        let mut line = Line::new(1250.0, 50);
        line.run(5_000, |_| usize::MAX);
        let before = line.rate.speed();
        line.run(20_000, |_| 100);
        assert!(line.rate.speed() >= before * 0.9);
    }

    #[test]
    fn never_too_many() {
        let mut rate = Rate::default();
        rate.sent(0, 10, 0);
        assert!(rate.can_send() && !rate.is_idle());
        for number in 1..32 {
            rate.sent(number, 10, 0);
        }
        assert!(!rate.can_send());
        // One that was never sent
        rate.arrived(99, 5);
        assert!(!rate.can_send());
        // The last one says that all are there.
        rate.arrived(31, 5);
        assert!(rate.is_idle() && rate.on_way == 0);
        rate.sent(40, 10, 9);
        rate.sent(41, 10, 9);
        rate.arrived_alone(41, 20);
        rate.forget(40);
        rate.forget(40);
        assert!(rate.is_idle() && rate.on_way == 0);
    }

    #[test]
    fn what_others_know() {
        let mut rate = Rate::default();
        rate.hint(10.0, 10_000.0);
        assert_eq!((rate.delay(), rate.speed()), (10.0, 7_000.0));
        // From Wi-Fi to a phone
        rate.hint(90.0, 0.0);
        assert_eq!((rate.delay(), rate.speed()), (90.0, 1_750.0));
        rate.hint(f64::NAN, f64::INFINITY);
        rate.set_most(250.0);
        assert_eq!(rate.speed(), 250.0);
        assert!(Rate::with_speed(f64::NAN).speed() > 0.0);
    }
}

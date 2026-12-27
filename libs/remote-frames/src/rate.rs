//! How much to send, so that what someone sees is never old. At most two frames are on their way. While they are, newer pictures
//! take the place of those that weren't sent. If the connection is slow, photos get coarser first, and then frames smaller.

use std::collections::VecDeque;

use crate::lossy::{COARSEST, FINEST};

/// More only wait somewhere.
const MOST_FRAMES: usize = 2;

/// So long one frame should take, in milliseconds
const GOAL: f64 = 50.0;

/// In bytes
const SMALLEST: f64 = 12_000.0;
const LARGEST: f64 = 6_000_000.0;

/// A photo that has just appeared looks well with this.
const USUAL: u8 = 6;

struct Sent {
    number: u32,
    bytes: usize,
    /// In milliseconds
    at: u64,
}

pub struct Rate {
    waiting: VecDeque<Sent>,
    /// Bytes in a millisecond
    speed: f64,
    /// How long nothing takes, in milliseconds
    delay: f64,
    /// When the last answer came
    heard: u64,
    coarseness: u8,
}

impl Default for Rate {
    fn default() -> Self {
        Self {
            waiting: VecDeque::new(),
            // About 8 Mbit/s, until it is known
            speed: 1000.0,
            delay: 500.0,
            heard: 0,
            coarseness: USUAL,
        }
    }
}

impl Rate {
    pub fn can_send(&self) -> bool {
        self.waiting.len() < MOST_FRAMES
    }

    /// Nobody waits for more if there is nothing on its way.
    pub fn is_idle(&self) -> bool {
        self.waiting.is_empty()
    }

    /// How many bytes the next frame can have
    pub fn bytes(&self) -> usize {
        (self.speed * GOAL).clamp(SMALLEST, LARGEST) as usize
    }

    pub fn coarseness(&self) -> u8 {
        self.coarseness
    }

    pub fn sent(&mut self, number: u32, bytes: usize, now: u64) {
        self.waiting.push_back(Sent {
            number,
            bytes,
            at: now,
        });
    }

    /// The other side shows this one. Those before it must have come as well.
    pub fn arrived(&mut self, number: u32, now: u64) {
        let Some(at) = self.waiting.iter().position(|s| s.number == number) else {
            return;
        };
        let all: Vec<Sent> = self.waiting.drain(..=at).collect();
        let bytes: usize = all.iter().map(|s| s.bytes).sum();
        let start = all.first().map_or(now, |s| s.at);
        let whole = now.saturating_sub(start) as f64;
        if bytes < 2000 {
            // Hardly anything, so this is only the way there and back. It can get longer over time.
            self.delay = whole.min(self.delay * 1.02 + 0.1);
        }
        // What came right after another one didn't have to wait for the way.
        let after = now.saturating_sub(start.max(self.heard)) as f64;
        let took = after.min((whole - self.delay).max(1.0)).max(1.0);
        self.heard = now;
        if bytes >= 4000 {
            let speed = bytes as f64 / took;
            // Slower counts at once, faster only if it stays so.
            let share = if speed < self.speed { 0.5 } else { 0.2 };
            self.speed += (speed - self.speed) * share;
            self.coarseness = match took {
                t if t > GOAL * 2.5 => (self.coarseness + 3).min(COARSEST / 2),
                t if t > GOAL * 1.2 => (self.coarseness + 1).min(COARSEST / 2),
                t if t < GOAL * 0.6 => (self.coarseness - 1).max(FINEST + 1),
                _ => self.coarseness,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A connection that takes `speed` bytes in a millisecond, and `delay` milliseconds there and back
    fn run(speed: usize, delay: u64) -> Rate {
        let mut rate = Rate::default();
        let mut now = 1000;
        for number in 0..200 {
            assert!(rate.can_send() && rate.is_idle());
            // From time to time, there is only something small.
            let bytes = if number % 5 == 0 { 100 } else { rate.bytes() };
            rate.sent(number, bytes, now);
            now += delay + (bytes / speed) as u64;
            rate.arrived(number, now);
        }
        rate
    }

    #[test]
    fn it_finds_out_how_fast_it_is() {
        let slow = run(100, 80);
        assert_eq!(slow.bytes(), SMALLEST as usize);
        assert!(slow.coarseness() > USUAL);
        let fast = run(50_000, 2);
        assert!(fast.bytes() > 1_000_000, "{}", fast.bytes());
        assert!(fast.coarseness() < USUAL);
    }

    #[test]
    fn never_more_than_two() {
        let mut rate = Rate::default();
        rate.sent(1, 10, 0);
        assert!(rate.can_send() && !rate.is_idle());
        rate.sent(2, 10, 0);
        assert!(!rate.can_send());
        // One that was never sent
        rate.arrived(9, 5);
        assert!(!rate.can_send());
        // The second one says that both are there.
        rate.arrived(2, 5);
        assert!(rate.is_idle());
    }
}

//! How long the new device of a recovered account has to wait before it can read the backups that are stored here. Others can refuse
//! in that time, so only time counts in which this program runs and the computer is awake: nothing that is wrong with a clock, no
//! restart and no sleep makes it shorter. They only make it longer.

use std::time::Duration;

use byo_link::{DeviceId, OpHash};
use serde::{Deserialize, Serialize};

const DAY: u64 = 86_400;
/// In seconds. Between two looks at the clock, more than that hasn't passed for anyone who could refuse.
const MOST: u64 = 60;

/// A device wants to read them, or can.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    /// The era that began when someone has got back in with this device
    pub era: OpHash,
    pub device: DeviceId,
    /// What was chosen when it began. Later choices don't change it.
    pub days: u8,
    /// In seconds
    pub waited: u64,
    pub is_refused: bool,
}

impl Reading {
    pub fn new(era: OpHash, device: DeviceId, days: u8) -> Self {
        Self {
            era,
            device,
            days,
            waited: 0,
            is_refused: false,
        }
    }

    pub fn is_of(&self, era: &OpHash, device: &DeviceId) -> bool {
        (&self.era, &self.device) == (era, device)
    }

    /// How many seconds it still takes at least
    pub fn left(&self) -> u64 {
        (u64::from(self.days) * DAY).saturating_sub(self.waited)
    }

    pub fn may_read(&self) -> bool {
        !self.is_refused && self.left() == 0
    }

    /// Returns whether it is worth saving. What gets lost if the power goes away is waited for again.
    pub fn pass(&mut self, seconds: u64) -> bool {
        if self.is_refused || self.left() == 0 {
            return false;
        }
        let before = self.waited / MOST;
        self.waited = self.waited.saturating_add(seconds.min(MOST));
        self.left() == 0 || self.waited / MOST != before
    }
}

/// Counts whole seconds with a clock that only this start of the computer has.
#[derive(Debug, Default)]
pub struct Counter(Option<Duration>);

impl Counter {
    /// How many have passed since the last time. It should be asked at least each second.
    pub fn step(&mut self, clock: Duration) -> u64 {
        let Some(last) = self.0.filter(|l| *l <= clock) else {
            self.0 = Some(clock);
            return 0;
        };
        let seconds = clock.saturating_sub(last).as_secs();
        self.0 = Some(match seconds {
            // What is left of a second counts the next time.
            0..=MOST => last + Duration::from_secs(seconds),
            _ => clock,
        });
        seconds.min(MOST)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Always the same numbers for the same seed
    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, sides: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % sides
        }
    }

    fn reading(days: u8) -> Reading {
        Reading::new(OpHash([1; 32]), DeviceId([2; 32]), days)
    }

    #[test]
    fn whole_seconds() {
        let mut counter = Counter::default();
        let at = Duration::from_millis;
        assert_eq!(counter.step(at(5_000)), 0);
        // Many short steps are as long as one long one.
        let all: u64 = (1..=100).map(|n| counter.step(at(5_000 + n * 100))).sum();
        assert_eq!(all, 10);
        // Asleep, or stopped by someone
        assert_eq!(counter.step(at(90_000_000)), MOST);
        assert_eq!(counter.step(at(90_000_500)), 0);
        // A clock that goes back
        assert_eq!(counter.step(at(1_000)), 0);
        assert_eq!(counter.step(at(3_000)), 2);
        assert_eq!(counter.step(Duration::MAX), MOST);
        assert_eq!(counter.step(Duration::MAX), 0);
    }

    #[test]
    fn at_once_or_later() {
        assert!(reading(0).may_read());
        let mut one = reading(1);
        for _ in 0..DAY / MOST - 1 {
            assert!(one.pass(u64::MAX));
            assert!(!one.may_read());
        }
        assert_eq!(one.left(), MOST);
        one.is_refused = true;
        assert!(!one.pass(MOST) && !one.may_read());
        one.is_refused = false;
        assert!(one.pass(MOST) && one.may_read());
        assert!(!one.pass(MOST));
        one.is_refused = true;
        assert!(!one.may_read());
    }

    #[test]
    fn whatever_happens_it_isnt_shorter() {
        for seed in 1..200 {
            let mut dice = Dice(seed * 7_919);
            let mut one = reading(1);
            let mut saved = one.clone();
            let mut counter = Counter::default();
            let mut clock = Duration::from_secs(dice.roll(100_000));
            // The time in which someone could have refused, in milliseconds. After a jump, nobody knows how long that was, and at most
            // a minute counts.
            let mut real = 0;
            for _ in 0..20_000 {
                match dice.roll(1000) {
                    // The power is gone, and all that wasn't saved.
                    0 => {
                        let text = serde_json::to_string(&saved).unwrap();
                        one = serde_json::from_str(&text).unwrap();
                        counter = Counter::default();
                        clock = Duration::from_secs(dice.roll(1_000_000));
                    }
                    // It sleeps, or is stopped for a while.
                    1 => {
                        clock += Duration::from_secs(dice.roll(1_000_000));
                        real += MOST * 1000;
                    }
                    2 => {
                        clock = Duration::from_secs(dice.roll(1_000));
                        real += MOST * 1000;
                    }
                    _ => {
                        let step = dice.roll(20_000);
                        clock += Duration::from_millis(step);
                        real += step;
                    }
                }
                if one.pass(counter.step(clock)) {
                    saved = one.clone();
                }
                if one.may_read() {
                    assert!(real >= DAY * 1000, "{seed}: {real}");
                    break;
                }
            }
        }
    }
}

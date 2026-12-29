//! When something was changed, so that all devices agree on which change is the last one, even if their clocks don't: a
//! time that never goes back, and that is at least as late as all others that were heard of.

use serde::{Deserialize, Serialize};

/// A stamp that is further ahead than that isn't taken, in milliseconds. Otherwise, a device whose clock is a year ahead would
/// win for a year.
pub const AHEAD: i64 = 300_000;

/// The one with the higher time, then count, then device is the later one.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Stamp {
    /// In milliseconds since 1970
    pub time: i64,
    /// Which one it is at that time
    pub count: u32,
    pub device: String,
}

impl Stamp {
    pub fn is_ahead(&self, clock: i64) -> bool {
        self.time > clock.saturating_add(AHEAD)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Clock {
    time: i64,
    count: u32,
}

impl Clock {
    /// One that is later than all before
    pub fn next(&mut self, clock: i64, device: &str) -> Stamp {
        if clock > self.time {
            (self.time, self.count) = (clock, 0);
        } else if self.count == u32::MAX {
            (self.time, self.count) = (self.time + 1, 0);
        } else {
            self.count += 1;
        }
        Stamp {
            time: self.time,
            count: self.count,
            device: device.to_owned(),
        }
    }

    /// Whether it is taken
    pub fn hear(&mut self, stamp: &Stamp, clock: i64) -> bool {
        if stamp.is_ahead(clock) {
            return false;
        }
        (self.time, self.count) = (self.time, self.count).max((stamp.time, stamp.count));
        true
    }

    /// Our own clock was ahead, and somebody has corrected it.
    pub fn is_ahead(&self, clock: i64) -> bool {
        self.time > clock.saturating_add(AHEAD)
    }

    pub fn set_back(&mut self, clock: i64) {
        (self.time, self.count) = (clock, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn later_is_later() {
        let (mut a, mut b) = (Clock::default(), Clock::default());
        let first = a.next(1000, "a");
        // The clock of the other one is behind, but it has heard of the first one.
        assert!(b.hear(&first, 500));
        let second = b.next(500, "b");
        assert!(second > first);
        assert!(a.hear(&second, 1000));
        assert!(a.next(1000, "a") > second);
        assert!(a.next(900, "a") > second);
        assert!(a.next(2000, "a").count == 0);
    }

    #[test]
    fn a_clock_that_is_far_ahead_is_not_believed() {
        let mut clock = Clock::default();
        let year = 31_536_000_000;
        let wrong = Clock::default().next(year, "b");
        assert!(!clock.hear(&wrong, 1000));
        assert!(clock.next(1000, "a") < wrong && !clock.is_ahead(1000));
        let mut own = Clock::default();
        own.next(year, "a");
        assert!(own.is_ahead(1000));
        own.set_back(1000);
        assert!(!own.next(1000, "a").is_ahead(1000));
    }

    #[test]
    fn counts_have_an_end() {
        let mut clock = Clock::default();
        let last = Stamp {
            time: 5,
            count: u32::MAX,
            device: "b".into(),
        };
        assert!(clock.hear(&last, 5));
        assert!(clock.next(5, "a") > last);
    }
}

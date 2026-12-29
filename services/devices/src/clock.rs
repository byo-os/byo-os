//! Clocks. `Instant` stands still while the computer sleeps, which is how we notice that it did.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use byo_link::grants::Now;

/// Shorter pauses can also be a computer that was very busy.
const NAP: Duration = Duration::from_secs(20);

/// Milliseconds since 1970
pub fn wall() -> u64 {
    let time = SystemTime::now().duration_since(UNIX_EPOCH);
    time.map_or(0, |t| u64::try_from(t.as_millis()).unwrap_or(u64::MAX))
}

/// The time since the computer was started, with that in sleep. It never goes back.
pub fn since_start() -> Duration {
    // On a Mac, this one goes on during sleep.
    #[cfg(target_os = "macos")]
    const CLOCK: libc::clockid_t = libc::CLOCK_MONOTONIC;
    #[cfg(not(target_os = "macos"))]
    const CLOCK: libc::clockid_t = libc::CLOCK_BOOTTIME;
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: it only writes to `time`.
    let result = unsafe { libc::clock_gettime(CLOCK, &mut time) };
    if result != 0 {
        return Duration::ZERO;
    }
    let seconds = u64::try_from(time.tv_sec).unwrap_or(0);
    let rest = u32::try_from(time.tv_nsec).unwrap_or(0);
    Duration::new(seconds, rest)
}

/// The same in milliseconds, for pairing
pub fn steady() -> u64 {
    u64::try_from(since_start().as_millis()).unwrap_or(u64::MAX)
}

/// For grants, which can end at a time of the day here
pub fn for_grants() -> Now {
    let time = wall() / 1000;
    let mut local: libc::tm = unsafe { std::mem::zeroed() };
    let seconds = libc::time_t::try_from(time).unwrap_or(0);
    // SAFETY: both pointers are to something of our own. With an error, it stays zero, which is UTC.
    unsafe { libc::localtime_r(&seconds, &mut local) };
    Now {
        time,
        offset: i32::try_from(local.tm_gmtoff).unwrap_or(0),
    }
}

/// Compares both clocks.
#[derive(Debug)]
pub struct Watch {
    awake: Instant,
    all: Duration,
}

impl Watch {
    pub fn new(awake: Instant, all: Duration) -> Self {
        Self { awake, all }
    }

    pub fn now() -> Self {
        Self::new(Instant::now(), since_start())
    }

    /// Whether the computer has slept since the last call
    pub fn has_slept(&mut self, awake: Instant, all: Duration) -> bool {
        let ran = awake.saturating_duration_since(self.awake);
        let passed = all.saturating_sub(self.all);
        *self = Self::new(awake, all);
        passed.saturating_sub(ran) > NAP
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_hour_of_sleep() {
        let (start, all) = (Instant::now(), Duration::from_secs(500));
        let mut watch = Watch::new(start, all);
        let second = Duration::from_secs(1);
        assert!(!watch.has_slept(start + second, all + second));
        let hour = Duration::from_secs(3600);
        assert!(watch.has_slept(start + 2 * second, all + 2 * second + hour));
        // Only once
        assert!(!watch.has_slept(start + 3 * second, all + 3 * second + hour));
        // A computer that was busy hasn't slept.
        assert!(!watch.has_slept(start + hour, all + 2 * hour - Duration::from_secs(5)));
        // Clocks that go back are no reason for anything.
        assert!(!watch.has_slept(start, Duration::ZERO));
    }

    #[test]
    fn clocks_go_on() {
        let first = since_start();
        assert!(first > Duration::ZERO);
        assert!(since_start() >= first);
        assert!(wall() > 1_700_000_000_000);
        assert!(for_grants().offset.abs() <= 14 * 3600);
    }
}

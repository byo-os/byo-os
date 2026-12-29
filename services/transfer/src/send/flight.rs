//! How much is on its way at once.
//!
//! There are large buffers between two devices. If we just fill them, a slow connection has many parts in it of which
//! none is complete, and all of them are lost if it is cut. So the other side says when a part has arrived, and only as
//! much is sent ahead as gets there in a second or two.

use std::sync::{Condvar, Mutex};
use std::time::Duration;

use super::CHUNK;
use crate::door::lock;

/// So much is always sent ahead, so that nobody waits for an answer meanwhile.
const LEAST: u64 = 2 * CHUNK;
const MOST: u64 = 64 * CHUNK;
/// Parts that take less than that have room for more, those that take more than the second wait in some buffer.
const QUICK: Duration = Duration::from_secs(1);
const SLOW: Duration = Duration::from_secs(3);
/// Each stream after the first one begins once there is so much more to send ahead.
const PER_STREAM: u64 = 4 * CHUNK;
/// How often to see whether all of it was stopped
const LOOK: Duration = Duration::from_millis(100);

pub struct Flight {
    state: Mutex<State>,
    changed: Condvar,
}

struct State {
    /// How much may be on its way
    size: u64,
    /// How much is
    sent: u64,
}

impl Flight {
    pub fn new() -> Self {
        let state = Mutex::new(State {
            size: LEAST,
            sent: 0,
        });
        Self {
            state,
            changed: Condvar::new(),
        }
    }

    /// Wait until stream number `n` is any use. `false` if `is_over` says so before.
    pub fn joins(&self, n: usize, is_over: impl Fn() -> bool) -> bool {
        self.wait(is_over, |s| s.size >= LEAST + n as u64 * PER_STREAM)
            .is_some()
    }

    /// Wait until so many bytes can be sent. `false` if `is_over` says so before.
    pub fn takes_off(&self, bytes: u64, is_over: impl Fn() -> bool) -> bool {
        // One part is always possible, however large.
        let state = self.wait(is_over, |s| s.sent == 0 || s.sent + bytes <= s.size);
        state.map(|mut s| s.sent += bytes).is_some()
    }

    /// They are there after `time`.
    pub fn lands(&self, bytes: u64, time: Duration) {
        let mut state = lock(&self.state);
        state.sent = state.sent.saturating_sub(bytes);
        if time < QUICK {
            state.size = (state.size + bytes).min(MOST);
        } else if time > SLOW {
            state.size = state.size.saturating_sub(bytes / 2).max(LEAST);
        }
        drop(state);
        self.changed.notify_all();
    }

    fn wait(
        &self,
        is_over: impl Fn() -> bool,
        can: impl Fn(&State) -> bool,
    ) -> Option<std::sync::MutexGuard<'_, State>> {
        let mut state = lock(&self.state);
        while !can(&state) {
            if is_over() {
                return None;
            }
            let woken = self.changed.wait_timeout(state, LOOK);
            state = woken.expect("nobody panics with it").0;
        }
        Some(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_much_as_the_connection_can_take() {
        let flight = Flight::new();
        let (now, later) = (|| true, Duration::from_secs(10));
        assert!(flight.takes_off(CHUNK, now) && flight.takes_off(CHUNK, now));
        assert!(!flight.takes_off(1, now));
        assert!(flight.joins(0, now) && !flight.joins(1, now));
        // A quick one makes room for more.
        for _ in 0..4 {
            flight.lands(CHUNK, Duration::ZERO);
        }
        assert!(flight.joins(1, now) && !flight.joins(2, now));
        for _ in 0..1000 {
            flight.lands(CHUNK, Duration::ZERO);
        }
        assert_eq!(lock(&flight.state).size, MOST);
        // Neither quick nor slow is just right.
        flight.lands(CHUNK, Duration::from_secs(2));
        assert_eq!(lock(&flight.state).size, MOST);
        for _ in 0..1000 {
            flight.lands(CHUNK, later);
        }
        assert_eq!(lock(&flight.state).size, LEAST);
        // Something large goes alone.
        assert!(flight.takes_off(100 * CHUNK, now));
        assert!(!flight.takes_off(1, now));
    }
}

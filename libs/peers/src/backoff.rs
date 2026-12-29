//! When to try again.

use std::hash::{BuildHasher, Hasher};
use std::time::{Duration, Instant};

/// Seconds before each try
const PAUSES: [u64; 6] = [0, 1, 2, 5, 15, 60];

/// What has lasted for less than that doesn't count as success.
const LASTING: Duration = Duration::from_secs(10);

/// How long to wait before trying again, longer each time, and not at the same time as everyone else.
///
/// ```
/// # use byo_peers::Backoff;
/// let mut backoff = Backoff::new();
/// assert!(backoff.next_pause().is_zero());
/// assert!(!backoff.next_pause().is_zero());
/// ```
#[derive(Debug, Clone, Default)]
pub struct Backoff {
    tries: usize,
    connected: Option<Instant>,
}

impl Backoff {
    pub fn new() -> Self {
        Self::default()
    }

    /// Call it after each failure, and after each connection that has ended.
    pub fn next_pause(&mut self) -> Duration {
        if self
            .connected
            .take()
            .is_some_and(|c| c.elapsed() >= LASTING)
        {
            self.tries = 0;
        }
        let pause = PAUSES[self.tries.min(PAUSES.len() - 1)];
        self.tries += 1;
        // Between three quarters and five quarters of it
        let part = std::hash::RandomState::new().build_hasher().finish() % 512;
        Duration::from_millis(pause * (768 + part) * 1000 / 1024)
    }

    /// It works. If that lasts, the next pause is a short one again.
    pub fn connected(&mut self) {
        self.connected = Some(Instant::now());
    }

    /// Something is new, such as the device being online, so try at once.
    pub fn reset(&mut self) {
        self.tries = 0;
        self.connected = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_become_longer() {
        let mut backoff = Backoff::new();
        for pause in [0, 1, 2, 5, 15, 60, 60, 60] {
            let next = backoff.next_pause().as_secs_f64();
            assert!((pause as f64 * 0.74..=pause as f64 * 1.26).contains(&next));
        }
        // One that ends at once is no success.
        backoff.connected();
        assert!(backoff.next_pause().as_secs() > 40);
        backoff.connected = Instant::now().checked_sub(LASTING);
        if backoff.connected.is_some() {
            assert!(backoff.next_pause().is_zero());
        }
        backoff.reset();
        assert!(backoff.next_pause().is_zero());
    }
}

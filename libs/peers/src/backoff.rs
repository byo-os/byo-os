//! When to try again.

use std::hash::{BuildHasher, Hasher};
use std::time::Duration;

/// Seconds before each try
const PAUSES: [u64; 6] = [0, 1, 2, 5, 15, 60];

/// What has lasted for less than that doesn't count as success.
const LASTING: Duration = Duration::from_secs(10);

/// How long to wait before trying again, longer each time, and not at the same time as everyone else.
///
/// ```
/// # use std::time::Duration;
/// # use byo_peers::Backoff;
/// let mut backoff = Backoff::new();
/// assert!(backoff.ended(Duration::ZERO).is_zero());
/// assert!(!backoff.ended(Duration::ZERO).is_zero());
/// // It has worked for a while, so the next pause is a short one again.
/// assert!(backoff.ended(Duration::from_secs(60)).is_zero());
/// ```
#[derive(Debug, Clone)]
pub struct Backoff {
    pauses: &'static [u64],
    tries: usize,
    is_exact: bool,
}

impl Default for Backoff {
    fn default() -> Self {
        Self::with(&PAUSES)
    }
}

impl Backoff {
    pub fn new() -> Self {
        Self::default()
    }

    /// With other pauses, in seconds. The last one stays.
    pub fn with(pauses: &'static [u64]) -> Self {
        Self {
            pauses,
            tries: 0,
            is_exact: false,
        }
    }

    /// For tests: exactly these pauses, without chance
    pub fn exact(mut self) -> Self {
        self.is_exact = true;
        self
    }

    /// Call it after each try, whether it has failed or worked for a while and ended then. `lasted` is for how long there was a
    /// connection, so nothing if there was none. Returns how long to wait before the next try.
    pub fn ended(&mut self, lasted: Duration) -> Duration {
        if lasted >= LASTING {
            self.tries = 0;
        }
        let last = self.pauses.len().saturating_sub(1);
        let pause = self.pauses.get(self.tries.min(last)).copied();
        let pause = pause.unwrap_or_default();
        self.tries = self.tries.saturating_add(1);
        if self.is_exact {
            return Duration::from_secs(pause);
        }
        // Between three quarters and five quarters of it
        let part = std::hash::RandomState::new().build_hasher().finish() % 512;
        Duration::from_millis(pause * (768 + part) * 1000 / 1024)
    }

    /// Something is new, such as the device being online, so the next pause is the shortest one.
    pub fn reset(&mut self) {
        self.tries = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_become_longer() {
        let (mut backoff, mut exact) = (Backoff::new(), Backoff::new().exact());
        for pause in [0, 1, 2, 5, 15, 60, 60, 60] {
            let next = backoff.ended(Duration::ZERO).as_secs_f64();
            assert!((pause as f64 * 0.74..=pause as f64 * 1.26).contains(&next));
            assert_eq!(exact.ended(Duration::ZERO), Duration::from_secs(pause));
        }
        // One that ends at once is no success.
        assert!(backoff.ended(LASTING / 2).as_secs() > 40);
        assert!(backoff.ended(LASTING).is_zero());
        assert!(!backoff.ended(Duration::ZERO).is_zero());
        backoff.reset();
        assert!(backoff.ended(Duration::ZERO).is_zero());
    }

    #[test]
    fn not_all_at_the_same_time() {
        let pause = || {
            let mut backoff = Backoff::with(&[1000]);
            backoff.ended(Duration::ZERO)
        };
        let first = pause();
        assert!((0..100).any(|_| pause() != first));
    }

    #[test]
    fn other_pauses() {
        let mut backoff = Backoff::with(&[1, 30]).exact();
        let pauses = [0, 0, 0, 20].map(|s| backoff.ended(Duration::from_secs(s)).as_secs());
        assert_eq!(pauses, [1, 30, 30, 1]);
        assert!(Backoff::with(&[]).ended(Duration::ZERO).is_zero());
    }
}

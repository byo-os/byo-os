//! How much of a file is asked for or sent before anything of it has been answered. Over a long way, that decides how fast it
//! is: with 1 MiB and 100 ms, there can't be more than 10 MiB in a second. Too much only makes everything else wait.

use std::time::Duration;

/// How much is read or written with one request
pub const PART: usize = 32 * 1024;

/// It gets to 1 MiB at once, which is enough in most networks.
const USUAL: usize = 32;

/// 8 MiB, and only as long as each step has made it faster
const MOST: usize = 256;

/// A step has to bring at least that much more, or it is taken back.
const WORTH: f64 = 1.15;

/// If the speed is so different, the network is another one, so it is tried again.
const OTHER: f64 = 1.6;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    /// How fast it is with this size
    Measuring,
    /// It has just become larger, and we see whether that has helped.
    Growing,
    Settled,
}

#[derive(Debug)]
pub struct Window {
    size: usize,
    phase: Phase,
    /// When this round began, and what has been answered in it. A round is as long as the window.
    since: Option<Duration>,
    parts: usize,
    /// Parts per second with the size that was best
    best: f64,
}

impl Default for Window {
    fn default() -> Self {
        Self {
            size: 2,
            phase: Phase::Measuring,
            since: None,
            parts: 0,
            best: 0.0,
        }
    }
}

impl Window {
    /// How many parts can be on their way
    pub fn size(&self) -> usize {
        self.size
    }

    /// One part was answered. `now` is any clock that only goes forward.
    pub fn answered(&mut self, now: Duration) {
        if self.size < USUAL {
            // Most files are small, so it doesn't begin with all of that.
            self.size = (self.size * 2).min(USUAL);
            return;
        }
        let Some(since) = self.since else {
            self.since = Some(now);
            return;
        };
        self.parts += 1;
        if self.parts < self.size {
            return;
        }
        let time = now.saturating_sub(since).as_secs_f64().max(1e-6);
        let rate = self.parts as f64 / time;
        (self.since, self.parts) = (Some(now), 0);
        self.measured(rate);
    }

    fn measured(&mut self, rate: f64) {
        match self.phase {
            Phase::Growing if rate <= self.best * WORTH => {
                self.size /= 2;
                self.phase = Phase::Settled;
            }
            Phase::Measuring | Phase::Growing => {
                self.best = rate;
                self.phase = match self.size < MOST {
                    true => Phase::Growing,
                    false => Phase::Settled,
                };
                self.size = (self.size * 2).min(MOST);
            }
            Phase::Settled if rate > self.best * OTHER => self.phase = Phase::Measuring,
            Phase::Settled if rate < self.best / OTHER => {
                self.size = USUAL;
                self.phase = Phase::Measuring;
            }
            Phase::Settled => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A way with this latency, and room for so many parts in a second. Returns the largest and the last size.
    fn over(window: &mut Window, latency: f64, room: f64, rounds: usize) -> (usize, usize) {
        let mut now = 100.0;
        let mut largest = 0;
        for _ in 0..rounds {
            // What one round takes is either the way or how much there is.
            let count = window.size();
            let each = (latency / count as f64).max(1.0 / room);
            for _ in 0..count {
                now += each;
                window.answered(Duration::from_secs_f64(now));
            }
            largest = largest.max(window.size());
            assert!((2..=MOST).contains(&window.size()));
        }
        (largest, window.size())
    }

    #[test]
    fn a_long_and_fast_way_needs_much() {
        let (_, last) = over(&mut Window::default(), 0.2, 100_000.0, 40);
        assert_eq!(last * PART, 8 * 1024 * 1024);
    }

    #[test]
    fn a_slow_one_does_not() {
        // 1.5 MiB in a second
        let (largest, last) = over(&mut Window::default(), 0.02, 50.0, 40);
        assert!(largest <= 2 * USUAL && last == USUAL, "{largest} {last}");
    }

    #[test]
    fn it_notices_another_network() {
        let mut window = Window::default();
        assert_eq!(over(&mut window, 0.02, 50.0, 40).1, USUAL);
        assert_eq!(over(&mut window, 0.2, 100_000.0, 60).1, MOST);
    }

    #[test]
    fn a_clock_that_stands_still() {
        let mut window = Window::default();
        for _ in 0..10_000 {
            window.answered(Duration::ZERO);
            assert!(window.size() <= MOST);
        }
    }
}

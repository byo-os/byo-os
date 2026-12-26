//! What was measured in the last minutes.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How often it is measured
pub const STEP: Duration = Duration::from_secs(1);

/// An average over more than this says nothing about now.
const BREAK: Duration = Duration::from_secs(10);

/// The last values, always the same number of them. Those that nobody has measured are `None`.
#[derive(Debug, Clone)]
pub struct History {
    values: VecDeque<Option<f64>>,
    /// How many there were ever, so that each has a number
    end: u64,
}

impl History {
    pub fn new(count: usize) -> Self {
        Self {
            values: vec![None; count].into(),
            end: count as u64,
        }
    }

    pub fn push(&mut self, value: Option<f64>) {
        self.values.pop_front();
        self.values.push_back(value.filter(|v| v.is_finite()));
        self.end += 1;
    }

    /// Nothing was measured that many times.
    pub fn skip(&mut self, count: usize) {
        for _ in 0..count.min(self.values.len()) {
            self.push(None);
        }
    }

    pub fn last(&self) -> Option<f64> {
        self.values.back().copied().flatten()
    }

    /// The number of the next one
    pub fn end(&self) -> u64 {
        self.end
    }

    pub fn most(&self) -> f64 {
        self.values.iter().flatten().copied().fold(0.0, f64::max)
    }

    /// The last ones, with their numbers
    pub fn tail(&self, count: usize) -> Vec<(u64, Option<f64>)> {
        let count = count.min(self.values.len());
        let first = self.end - count as u64;
        let last = self.values.iter().skip(self.values.len() - count);
        (first..).zip(last.copied()).collect()
    }
}

/// Something that only ever counts up, such as the bytes that were received
#[derive(Debug, Default)]
pub struct Counter(Option<(Instant, u64)>);

impl Counter {
    /// How much there was per second since the last time. `None` if it can't be known.
    pub fn rate(&mut self, now: Instant, total: u64) -> Option<f64> {
        let (then, before) = self.0.replace((now, total))?;
        let time = now.saturating_duration_since(then);
        // It has less if a network or disk is gone.
        let count = total.checked_sub(before)?;
        (time > Duration::ZERO && time <= BREAK).then_some(count as f64 / time.as_secs_f64())
    }
}

/// How often nothing was measured between two samples
pub fn missed(time: Duration) -> usize {
    let steps = (time.as_secs_f64() / STEP.as_secs_f64()).round() as usize;
    steps.saturating_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values() {
        let mut history = History::new(3);
        assert_eq!(history.tail(9), [(0, None), (1, None), (2, None)]);
        history.push(Some(1.0));
        history.push(Some(4.0));
        assert_eq!(history.tail(2), [(3, Some(1.0)), (4, Some(4.0))]);
        assert_eq!((history.last(), history.most()), (Some(4.0), 4.0));
        history.push(Some(f64::NAN));
        assert_eq!(history.last(), None);
        history.skip(100);
        assert_eq!(history.tail(3), [(6, None), (7, None), (8, None)]);
    }

    #[test]
    fn rates() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut counter = Counter::default();
        assert_eq!(counter.rate(at(0), 1000), None);
        assert_eq!(counter.rate(at(2), 5000), Some(2000.0));
        assert_eq!(counter.rate(at(4), 4000), None, "one is gone");
        assert_eq!(counter.rate(at(6), 4000), Some(0.0));
        assert_eq!(counter.rate(at(60), 90000), None, "too long ago");
        assert_eq!(counter.rate(at(60), 90000), None, "no time went by");
        assert_eq!(missed(Duration::from_millis(1100)), 0);
        assert_eq!(missed(Duration::from_millis(200)), 0);
        assert_eq!(missed(Duration::from_secs(20)), 19);
    }
}

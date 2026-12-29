//! How fast a `task` is, and how long it still takes. Whoever shows them has a [`Pace`] for each.

use std::time::{Duration, Instant};

use crate::objects::{Object, share, text};

/// Rates over less than this are only noise.
const STEP: Duration = Duration::from_millis(500);
/// Before this, nobody knows how long it takes.
const SOON: Duration = Duration::from_secs(2);
/// If nothing has happened for so long, it isn't as fast as before.
const STILL: Duration = Duration::from_secs(8);
/// How much the last seconds count
const SMOOTH: f64 = 6.0;

/// Whether something goes on
pub fn runs(task: &Object) -> bool {
    !matches!(
        text(task, "state"),
        "paused" | "waiting" | "failed" | "done"
    )
}

/// Learns how fast something is.
#[derive(Debug, Default)]
pub struct Pace {
    started: Option<Instant>,
    /// When it was how far, as a share of all and in units
    last: Option<(Instant, f64, f64)>,
    /// Per second, both
    rate: Option<(f64, f64)>,
    /// When it got further
    moved: Option<Instant>,
    now: Option<Instant>,
}

impl Pace {
    /// It is this far now.
    pub fn learn(&mut self, task: &Object, now: Instant) {
        self.now = Some(now);
        let done = text(task, "done").parse::<f64>();
        let done = done.ok().filter(|n| n.is_finite()).unwrap_or(0.0);
        let new = (now, share(task).unwrap_or(0.0), done);
        // What was before a break says nothing about after it.
        if !runs(task) {
            self.last = None;
            return;
        }
        self.started.get_or_insert(now);
        let Some((then, share, count)) = self.last else {
            self.last = Some(new);
            self.moved = Some(now);
            return;
        };
        if new.1 != share || new.2 != count {
            self.moved = Some(now);
        }
        let time = now - then;
        if new.1 < share || new.2 < count {
            // It begins with something else.
            *self = Self {
                started: Some(now),
                last: Some(new),
                moved: Some(now),
                now: Some(now),
                rate: None,
            };
        } else if time >= STEP {
            let seconds = time.as_secs_f64();
            let rate = ((new.1 - share) / seconds, (new.2 - count) / seconds);
            let weight = 1.0 - (-seconds / SMOOTH).exp();
            let mix = |old: f64, new: f64| old + (new - old) * weight;
            self.rate = Some(match self.rate {
                Some(old) => (mix(old.0, rate.0), mix(old.1, rate.1)),
                None => rate,
            });
            self.last = Some(new);
        }
    }

    /// Nobody has said anything new, but time goes on.
    pub fn look(&mut self, now: Instant) {
        self.now = Some(now);
    }

    /// When to look again, as it is still then if nobody says anything
    pub fn next_change(&self) -> Option<Instant> {
        let _ = (self.last?, self.rate?);
        Some(self.moved? + STILL).filter(|_| !self.is_still())
    }

    fn is_still(&self) -> bool {
        matches!((self.moved, self.now), (Some(moved), Some(now)) if now >= moved + STILL)
    }

    /// How many of its units there are per second
    pub fn rate(&self) -> Option<f64> {
        Some(self.rate?.1).filter(|_| !self.is_still())
    }

    /// How many seconds it still takes
    pub fn left(&self, task: &Object) -> Option<f64> {
        let eta = text(task, "eta").parse::<f64>().ok();
        if let Some(seconds) = eta.filter(|s| s.is_finite()) {
            return Some(seconds);
        }
        let known = self.now? - self.started? >= SOON && !self.is_still();
        let rate = self.rate?.0;
        (known && rate > 1e-7).then_some((1.0 - share(task)?) / rate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;
    use byo::tree::ObjectTree;

    #[test]
    fn how_fast() {
        let task = |props: &str| {
            let mut tree = ObjectTree::new();
            let commands = parse(&format!("+task a:t {props}")).unwrap();
            tree.apply(&commands, str::to_owned, |_, _| ());
            tree.get(&"a:t".to_owned()).unwrap().clone()
        };
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut pace = Pace::default();
        pace.learn(&task("done=0 total=100"), at(0));
        assert_eq!((pace.rate(), pace.next_change()), (None, None));
        let now = task("done=40 total=100");
        pace.learn(&now, at(4));
        assert_eq!(pace.rate(), Some(10.0));
        assert_eq!(pace.left(&now).map(f64::round), Some(6.0));
        // Nothing has arrived for a while, although it says that it runs.
        assert_eq!(pace.next_change(), Some(at(12)));
        pace.look(at(12));
        assert_eq!((pace.rate(), pace.left(&now)), (None, None));
        assert_eq!(pace.next_change(), None);
        pace.learn(&task("done=41 total=100"), at(20));
        assert!(pace.rate().is_some());
        // It starts again.
        pace.learn(&task("done=5 total=100"), at(21));
        assert_eq!(pace.rate(), None);
        assert_eq!(pace.left(&task("done=5 total=100 eta=90")), Some(90.0));
    }
}

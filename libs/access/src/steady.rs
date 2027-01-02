//! A steady pointer for hands that shake, and for everything that is measured with a camera. Slow movements are smoothed
//! a lot, and fast ones hardly, so that it doesn't lag behind: this is the “1 € filter” of Casiez, Roussel and Vogel.

use std::f64::consts::TAU;
use std::time::{Duration, Instant};

pub type Point = [f64; 2];

/// After a pause, it begins anew.
const PAUSE: Duration = Duration::from_millis(250);

#[derive(Debug, Clone)]
pub struct Steady {
    /// Below this frequency, all gets through even if nothing else does.
    least: f64,
    /// How much more gets through the faster it is
    speed: f64,
    last: Option<Last>,
}

#[derive(Debug, Clone, Copy)]
struct Last {
    at: Instant,
    raw: Point,
    shown: Point,
    /// Pixels per second, smoothed
    way: Point,
}

fn share(frequency: f64, dt: f64) -> f64 {
    let t = TAU * frequency * dt;
    t / (t + 1.0)
}

impl Steady {
    /// For a pointer in pixels. `strength` is from 0 to 1.
    pub fn new(strength: f64) -> Self {
        let strength = strength.clamp(0.0, 1.0);
        Self::with(
            8.0 * (0.06_f64).powf(strength),
            0.02 * (0.15_f64).powf(strength),
        )
    }

    pub fn with(least: f64, speed: f64) -> Self {
        Self {
            least,
            speed,
            last: None,
        }
    }

    pub fn reset(&mut self) {
        self.last = None;
    }

    /// Where the pointer is if `raw` is what was measured
    pub fn update(&mut self, raw: Point, now: Instant) -> Point {
        let last = self
            .last
            .filter(|l| now.saturating_duration_since(l.at) < PAUSE);
        let Some(last) = last else {
            let way = [0.0; 2];
            self.last = Some(Last {
                at: now,
                raw,
                shown: raw,
                way,
            });
            return raw;
        };
        let dt = now
            .saturating_duration_since(last.at)
            .as_secs_f64()
            .max(1e-3);
        let smooth = share(1.0, dt);
        let way: Point = std::array::from_fn(|i| {
            let new = (raw[i] - last.raw[i]) / dt;
            last.way[i] + (new - last.way[i]) * smooth
        });
        // Both directions together, or lines would become crooked.
        let part = share(self.least + self.speed * way[0].hypot(way[1]), dt);
        let shown = std::array::from_fn(|i| last.shown[i] + (raw[i] - last.shown[i]) * part);
        self.last = Some(Last {
            at: now,
            raw,
            shown,
            way,
        });
        shown
    }
}

/// Keeps the pointer where a button was pressed until it goes further than that, so that a click isn't a drag.
#[derive(Debug, Clone, Default)]
pub struct Hold {
    pressed: Option<Point>,
    is_free: bool,
}

impl Hold {
    pub fn press(&mut self, at: Point) {
        self.pressed = Some(at);
        self.is_free = false;
    }

    pub fn release(&mut self) {
        self.pressed = None;
    }

    pub fn place(&mut self, at: Point, radius: f64) -> Point {
        let Some(pressed) = self.pressed.filter(|_| !self.is_free) else {
            return at;
        };
        if (at[0] - pressed[0]).hypot(at[1] - pressed[1]) <= radius {
            return pressed;
        }
        self.is_free = true;
        at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trembling_is_less_but_it_gets_there() {
        let start = Instant::now();
        let at = |i: u32| start + Duration::from_millis(u64::from(i) * 8);
        let mut steady = Steady::new(0.7);
        // 8 Hz, as with an essential tremor
        let shake = |i: u32| (f64::from(i) * 0.008 * TAU * 8.0).sin() * 10.0;
        let shown: Vec<f64> = (0..250)
            .map(|i| steady.update([shake(i), 0.0], at(i))[0])
            .collect();
        let most = shown[100..].iter().fold(0.0_f64, |m, x| m.max(x.abs()));
        assert!(most < 4.0, "{most}");
        // A fast movement to the other side of the screen
        for i in 250..300 {
            steady.update([f64::from(i - 250) * 30.0, 0.0], at(i));
        }
        let end = (300..400)
            .map(|i| steady.update([1470.0, 0.0], at(i))[0])
            .last();
        assert!((end.unwrap() - 1470.0).abs() < 3.0, "{end:?}");
    }

    #[test]
    fn a_click_stays_where_it_was() {
        let mut hold = Hold::default();
        assert_eq!(hold.place([3.0, 4.0], 8.0), [3.0, 4.0]);
        hold.press([10.0, 10.0]);
        assert_eq!(hold.place([14.0, 13.0], 8.0), [10.0, 10.0]);
        assert_eq!(hold.place([30.0, 10.0], 8.0), [30.0, 10.0]);
        // It is a drag now, also back to where it began.
        assert_eq!(hold.place([12.0, 10.0], 8.0), [12.0, 10.0]);
        hold.release();
        assert_eq!(hold.place([11.0, 10.0], 8.0), [11.0, 10.0]);
    }
}

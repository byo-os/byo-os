//! How things move: springs that go on with the speed that they have, fingers, and rubber bands.

use std::time::{Duration, Instant};

/// How far a finger moves until it is clear where it goes
pub const STARTS: f64 = 8.0;
/// For how long a finger would have gone on, in seconds
const AHEAD: f64 = 0.2;
/// How far to the side it has to go for the next page or space: a part of the width, but not more than that
const FAR: f64 = 0.3;
const FAR_ENOUGH: f64 = 200.0;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// A spring that gets something somewhere at once, without going too far
pub const FIRM: Spring = Spring {
    stiffness: 500.0,
    damping: 44.0,
};

/// A softer one, for what someone has thrown
pub const SOFT: Spring = Spring {
    stiffness: 300.0,
    damping: 32.0,
};

/// Only what a finger did last says how fast it is.
const RECENT: Duration = Duration::from_millis(100);
/// One that hasn't moved for this long stands still.
const STOPPED: Duration = Duration::from_millis(80);
/// Less time than this says nothing about the speed.
const SHORTEST: f64 = 0.01;

/// As in `physics-spring` of the compositor
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    pub stiffness: f64,
    pub damping: f64,
}

impl Spring {
    pub fn name(self) -> String {
        format!("physics-spring({},{})", self.stiffness, self.damping)
    }

    /// How far something is from its target after some time, if it was `offset` from it and had
    /// this speed. We have to know that to go on from there if someone grabs it.
    pub fn after(self, offset: f64, speed: f64, time: Duration) -> f64 {
        const STEP: f64 = 0.002;
        // It is there long before that.
        let steps = (time.as_secs_f64().min(3.0) / STEP).round() as u32;
        let (mut offset, mut speed) = (offset, speed);
        for _ in 0..steps {
            speed -= (self.stiffness * offset + self.damping * speed) * STEP;
            offset += speed * STEP;
        }
        offset
    }
}

/// Go on a bit beyond where something ends, less and less, and never further than `most`.
pub fn rubber(distance: f64, most: f64) -> f64 {
    let far = distance.abs();
    let far = (1.0 - 1.0 / (far * 0.55 / most.max(1.0) + 1.0)) * most;
    far.copysign(distance)
}

/// How far something gets that was moved this far, and let go with a speed
pub fn lands(distance: f64, speed: f64) -> f64 {
    distance + speed * AHEAD
}

/// Whether that is far enough to go on to what is next, if it is as wide as `width`
pub fn is_far(distance: f64, width: f64) -> bool {
    distance.abs() >= (width * FAR).min(FAR_ENOUGH)
}

/// Where a finger has been a moment ago
#[derive(Debug, Default)]
pub struct Track(Vec<(Instant, Point)>);

impl Track {
    pub fn add(&mut self, now: Instant, at: Point) {
        self.0
            .retain(|(then, _)| now.duration_since(*then) <= RECENT);
        self.0.push((now, at));
    }

    /// In pixels per second. It is nothing if the finger has stopped.
    pub fn speed(&self, now: Instant) -> Point {
        let (Some((first, from)), Some((last, to))) = (self.0.first(), self.0.last()) else {
            return Point::default();
        };
        let time = last.duration_since(*first).as_secs_f64();
        if time < SHORTEST || now.saturating_duration_since(*last) > STOPPED {
            return Point::default();
        }
        Point {
            x: (to.x - from.x) / time,
            y: (to.y - from.y) / time,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn springs_come_to_rest() {
        for spring in [FIRM, SOFT] {
            let after = |ms| spring.after(100.0, 0.0, Duration::from_millis(ms));
            assert_eq!(after(0), 100.0);
            assert!(after(50) < 90.0 && after(50) > 20.0);
            assert!(after(800).abs() < 0.5);
            // Whatever is thrown goes further first.
            let thrown = spring.after(100.0, 2000.0, Duration::from_millis(20));
            assert!(thrown > 100.0, "{thrown}");
        }
    }

    #[test]
    fn rubber_bands_have_an_end() {
        assert!(rubber(10.0, 100.0) < 10.0);
        assert!(rubber(10_000.0, 100.0) < 100.0);
        assert_eq!(rubber(-50.0, 100.0), -rubber(50.0, 100.0));
        assert_eq!(rubber(0.0, 100.0), 0.0);
    }

    #[test]
    fn the_speed_of_a_finger() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut track = Track::default();
        for i in 0..10 {
            let x = f64::from(i) * 10.0;
            track.add(at(i as u64 * 10), Point { x, y: 0.0 });
        }
        let speed = track.speed(at(95));
        assert!(
            (speed.x - 1000.0).abs() < 1.0 && speed.y == 0.0,
            "{speed:?}"
        );
        assert_eq!(track.speed(at(300)), Point::default());
        // All at once says nothing.
        let mut track = Track::default();
        track.add(start, Point::default());
        track.add(start, Point { x: 90.0, y: 0.0 });
        assert_eq!(track.speed(start), Point::default());
    }
}

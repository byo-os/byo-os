//! What `!scroll` says to those that move something with it, as a finger on the screen does, instead of only scrolling. See
//! “Scrolling” in `INPUT.md`.

use std::time::{Duration, Instant};

use byo::Prop;

use crate::motion::Point;
use crate::props::{get, number};

/// If nobody has scrolled for so long, it is something new.
const PAUSE: Duration = Duration::from_millis(200);
/// How far one has to go on without a pause for another step, which are six of a wheel
const MORE: f64 = 120.0;

/// What someone does on a touchpad, or with a wheel
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scroll {
    /// Fingers are there, and have moved so far. They may only rest.
    Move(Point),
    /// They are gone.
    End,
    /// The system goes on by itself. Whoever has springs of their own does that better.
    Momentum,
    /// A wheel, or a touchpad that doesn't say when fingers are gone
    Turn(Point),
}

impl Scroll {
    pub fn of(props: &[Prop]) -> Self {
        let by = |name| number(props, name).unwrap_or(0.0);
        let by = Point {
            x: by("delta-x"),
            y: by("delta-y"),
        };
        match get(props, "phase") {
            Some("move") => Self::Move(by),
            Some("momentum") => Self::Momentum,
            Some(_) => Self::End,
            None => Self::Turn(by),
        }
    }
}

/// Goes from one page to the next with a wheel.
#[derive(Debug, Default)]
pub struct Wheel {
    /// How far it was turned since the last step
    far: f64,
    last: Option<Instant>,
}

impl Wheel {
    /// Returns 1 for the next page, -1 for the one before, or 0. The first turn is enough, whichever way is longer.
    pub fn turn(&mut self, by: Point, now: Instant) -> isize {
        let by = if by.x.abs() > by.y.abs() { by.x } else { by.y };
        if by == 0.0 {
            return 0;
        }
        let last = self.last.replace(now);
        let is_new = last.is_none_or(|last| now.saturating_duration_since(last) > PAUSE);
        let turns_back = self.far * by < 0.0;
        self.far = if is_new || turns_back {
            0.0
        } else {
            self.far + by
        };
        if !is_new && !turns_back && self.far.abs() < MORE {
            return 0;
        }
        // The content goes to the left, or up, for what comes next. It isn't quite 0, so that one can turn back.
        self.far = by.signum() * f64::EPSILON;
        if by < 0.0 { 1 } else { -1 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::out::val;

    #[test]
    fn what_someone_does() {
        let of = |phase: Option<&'static str>| {
            let mut props = vec![val("delta-x", "-7.5"), val("delta-y", "2")];
            props.extend(phase.map(|phase| val("phase", phase)));
            Scroll::of(&props)
        };
        let by = Point { x: -7.5, y: 2.0 };
        assert_eq!(of(None), Scroll::Turn(by));
        assert_eq!(of(Some("move")), Scroll::Move(by));
        assert_eq!(of(Some("momentum")), Scroll::Momentum);
        assert_eq!(of(Some("end")), Scroll::End);
        let rests = Scroll::of(&[val("phase", "move")]);
        assert_eq!(rests, Scroll::Move(Point::default()));
    }

    #[test]
    fn wheels_go_step_by_step() {
        let start = Instant::now();
        let mut wheel = Wheel::default();
        let mut turn =
            |x: f64, y: f64, ms: u64| wheel.turn(Point { x, y }, start + Duration::from_millis(ms));
        assert_eq!(turn(0.0, -20.0, 0), 1);
        // All of it at once is one step, but one can go on.
        let more: isize = (1..=5).map(|i| turn(0.0, -20.0, i * 20)).sum();
        assert_eq!(more, 0);
        assert_eq!(turn(0.0, -20.0, 120), 1);
        // Back at once
        assert_eq!(turn(0.0, 20.0, 140), -1);
        // Slowly, each turn counts.
        assert_eq!(turn(0.0, -20.0, 500), 1);
        assert_eq!(turn(-20.0, 1.0, 900), 1);
        assert_eq!(turn(0.0, 0.0, 2000), 0);
    }
}

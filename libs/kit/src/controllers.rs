//! For games that are played with a controller, see `services/controllers/CONTROLLERS.md`: what they say about what they want, and
//! what they get.

use std::time::{Duration, Instant};

use byo::Prop;

use crate::out::val;
use crate::page::Page;
use crate::props::get;

/// How long a direction is held until it counts again, and how often then
const AGAIN: Duration = Duration::from_millis(350);
const EACH: Duration = Duration::from_millis(90);
/// From here on, a stick is meant to point somewhere.
const FAR: f32 = 0.5;

/// A `game-controls` with what is on it: what the game calls it, where it is on a controller, and what is written on it if that isn't
/// up to the controller
pub fn put<I>(id: &str, props: &[Prop], controls: &[(&str, &str, &str)], page: &mut Page<I>) {
    page.put_with("game-controls", id, props, |page| {
        for (name, on, label) in controls {
            let mut props = vec![val("on", *on)];
            props.extend((!label.is_empty()).then(|| val("label", *label)));
            page.put("game-control", name, &props);
        }
    });
}

/// What is different now, of a `!game-input`: the name of each control, and its numbers. Buttons have one, and sticks two.
pub fn values(props: &[Prop]) -> impl Iterator<Item = (&str, [f32; 3])> {
    let all = get(props, "values").unwrap_or_default().split(' ');
    all.filter_map(|one| {
        let (name, text) = one.split_once('=')?;
        let mut values = [0.0; 3];
        for (value, text) in values.iter_mut().zip(text.split(',')) {
            *value = text.parse().ok().filter(|v: &f32| v.is_finite())?;
        }
        Some((name, values))
    })
}

/// A stick or a cross that goes from one thing to the next, again and again while it is held
#[derive(Debug, Default)]
pub struct Steps {
    way: (i32, i32),
    next: Option<Instant>,
}

impl Steps {
    /// It is held like this now. Returns the step to take, to the right and down.
    pub fn hold(&mut self, [x, y, _]: [f32; 3], now: Instant) -> Option<(i32, i32)> {
        let is_far = x.hypot(y) >= FAR;
        // Up is more for a stick, and less on a screen.
        let way = match x.abs() > y.abs() {
            _ if !is_far => (0, 0),
            true => (x.signum() as i32, 0),
            false => (0, -y.signum() as i32),
        };
        if way == self.way {
            return None;
        }
        self.way = way;
        self.next = is_far.then(|| now + AGAIN);
        is_far.then_some(way)
    }

    /// When to call [`Steps::tick`]
    pub fn next(&self) -> Option<Instant> {
        self.next
    }

    pub fn tick(&mut self, now: Instant) -> Option<(i32, i32)> {
        self.next.filter(|next| *next <= now)?;
        self.next = Some(now + EACH);
        Some(self.way)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_pressed() {
        let props = [val("values", "jump=1 move=0.5,-1 bad=x tilt=0,0,9.8")];
        let all: Vec<_> = values(&props).collect();
        let wanted = [
            ("jump", [1.0, 0.0, 0.0]),
            ("move", [0.5, -1.0, 0.0]),
            ("tilt", [0.0, 0.0, 9.8]),
        ];
        assert_eq!(all, wanted);
    }

    #[test]
    fn steps_while_it_is_held() {
        let (mut steps, now) = (Steps::default(), Instant::now());
        assert_eq!(steps.hold([0.0, 1.0, 0.0], now), Some((0, -1)));
        assert_eq!(steps.hold([0.1, 0.9, 0.0], now), None);
        assert_eq!(steps.tick(now), None);
        assert_eq!(steps.tick(now + AGAIN), Some((0, -1)));
        assert_eq!(steps.hold([0.0, 0.0, 0.0], now + AGAIN), None);
        assert_eq!(steps.next(), None);
    }
}

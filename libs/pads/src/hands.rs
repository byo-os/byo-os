//! What fingers do on a controller that is on a screen.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use crate::layout::{Layout, Rect};
use crate::names::{Button, Input};
use crate::state::{State, in_directions, length};
use crate::wants::{Shape, Wants};

/// How far next to something a finger can be to still mean it
const REACH: f64 = 26.0;
/// Two buttons that a thumb is between are both pressed.
const BOTH: f64 = 9.0;
/// Where a stick that one touches begins to move: its middle comes to the finger, if that isn't too far away.
const FOLLOWS: f64 = 0.55;
/// Two taps of a stick press it.
const TWICE: Duration = Duration::from_millis(300);
/// How a ball goes on rolling: until it has a third of its speed, and when it stops, in pixels per second
const ROLLS: f64 = 0.35;
const STOPS: f64 = 20.0;

#[derive(Debug, Clone)]
struct Finger {
    /// What it has touched first. It can slide from one button to another, but not to a stick.
    control: usize,
    at: (f64, f64),
    /// Where the middle of a stick is for it
    from: (f64, f64),
    /// It has pressed the stick.
    is_twice: bool,
    seen: Instant,
}

#[derive(Debug, Default)]
pub struct Hands {
    fingers: BTreeMap<String, Finger>,
    /// Which sticks were tapped, and when
    tapped: Option<(usize, Instant)>,
    z: [f32; 2],
    ball: (f64, f64),
    speed: (f64, f64),
    rolled: Option<Instant>,
}

impl Hands {
    /// Whether the finger is on anything of it
    pub fn touch(
        &mut self,
        id: &str,
        at: (f64, f64),
        layout: &Layout,
        wants: &Wants,
        now: Instant,
    ) -> bool {
        let all = layout.spots.iter().map(|s| (s, s.at.distance(at)));
        let Some((spot, far)) = all.min_by(|a, b| a.1.total_cmp(&b.1)) else {
            return false;
        };
        if far > REACH {
            return false;
        }
        let (control, middle) = (spot.control, spot.at.middle());
        let shape = wants.controls[control].shape;
        let away = (at.0 - middle.0).hypot(at.1 - middle.1) / (spot.at.w / 2.0);
        let from = match shape {
            Shape::Stick if away < FOLLOWS => at,
            _ => middle,
        };
        let is_twice = shape == Shape::Stick && { self.tapped }
            .is_some_and(|(c, t)| c == control && now - t < TWICE);
        self.tapped = (shape == Shape::Stick).then_some((control, now));
        if shape == Shape::Ball {
            self.speed = (0.0, 0.0);
        }
        let finger = Finger {
            control,
            at,
            from,
            is_twice,
            seen: now,
        };
        self.fingers.insert(id.to_owned(), finger);
        self.put(id, layout, wants);
        true
    }

    pub fn slide(
        &mut self,
        id: &str,
        at: (f64, f64),
        layout: &Layout,
        wants: &Wants,
        now: Instant,
    ) {
        let Some(finger) = self.fingers.get_mut(id) else {
            return;
        };
        let by = (at.0 - finger.at.0, at.1 - finger.at.1);
        let time = (now - finger.seen).as_secs_f64().clamp(0.001, 0.1);
        (finger.at, finger.seen) = (at, now);
        let shape = wants.controls.get(finger.control).map(|c| c.shape);
        if shape == Some(Shape::Ball) {
            self.ball = (self.ball.0 + by.0, self.ball.1 - by.1);
            // A bit of what it was, as single movements say little.
            let mix = |old: f64, new: f64| old * 0.4 + new / time * 0.6;
            self.speed = (mix(self.speed.0, by.0), mix(self.speed.1, -by.1));
        }
        self.put(id, layout, wants);
    }

    pub fn lift(&mut self, id: &str, now: Instant) {
        let Some(finger) = self.fingers.remove(id) else {
            return;
        };
        // A ball that was held still first stays there.
        if now - finger.seen > Duration::from_millis(80) {
            self.speed = (0.0, 0.0);
        }
        self.rolled = (length([self.speed.0 as f32, self.speed.1 as f32]) > 0.0).then_some(now);
    }

    pub fn lift_all(&mut self) {
        self.fingers.clear();
        (self.speed, self.rolled) = ((0.0, 0.0), None);
    }

    pub fn is_used(&self) -> bool {
        !self.fingers.is_empty()
    }

    /// Whether something goes on moving by itself, which [`roll`](Self::roll) does
    pub fn is_rolling(&self) -> bool {
        self.rolled.is_some()
    }

    pub fn roll(&mut self, now: Instant) {
        let Some(last) = self.rolled else {
            return;
        };
        let time = (now - last).as_secs_f64();
        let rest = (-time / ROLLS).exp();
        let far = |speed: f64| speed * ROLLS * (1.0 - rest);
        self.ball = (
            self.ball.0 + far(self.speed.0),
            self.ball.1 + far(self.speed.1),
        );
        self.speed = (self.speed.0 * rest, self.speed.1 * rest);
        let goes_on = self.speed.0.hypot(self.speed.1) > STOPS;
        self.rolled = goes_on.then_some(now);
    }

    /// Move what stays where one leaves it.
    fn put(&mut self, id: &str, layout: &Layout, wants: &Wants) {
        let Some(finger) = self.fingers.get(id) else {
            return;
        };
        let spot = layout.spots.iter().find(|s| s.control == finger.control);
        let input = wants
            .controls
            .get(finger.control)
            .and_then(|c| c.on.first());
        let index = match input {
            Some(Input::LeftZ) => 0,
            Some(Input::RightZ) => 1,
            _ => return,
        };
        if let Some(spot) = spot {
            let part = along(&spot.at, finger.at) * 2.0 - 1.0;
            // It is easy to have it in the middle again.
            self.z[index] = if part.abs() < 0.08 { 0.0 } else { part };
        }
    }

    /// Which controls look as if they are pressed, and where the knob of a stick is, from -1 to 1 to the right and down
    pub fn look(&self, control: usize, layout: &Layout, wants: &Wants) -> (bool, (f64, f64)) {
        let Some(spot) = layout.spots.iter().find(|s| s.control == control) else {
            return (false, (0.0, 0.0));
        };
        let one = &wants.controls[control];
        let mut fingers = self.fingers.values().filter(|f| f.control == control);
        match (one.shape, one.on.first()) {
            (Shape::Slider, Some(Input::LeftZ)) => (false, (0.0, -f64::from(self.z[0]))),
            (Shape::Slider, Some(Input::RightZ)) => (false, (f64::from(self.z[1]), 0.0)),
            (Shape::Button | Shape::Slider, _) => {
                let is_on =
                    { self.fingers.values() }.any(|f| pressed(f, layout, wants).contains(&control));
                (is_on, (0.0, 0.0))
            }
            (Shape::Ball, _) => {
                let round = |v: f64| v.rem_euclid(spot.at.w / 2.0) / (spot.at.w / 2.0);
                let is_on = fingers.next().is_some();
                (is_on, (round(self.ball.0), round(-self.ball.1)))
            }
            _ => match fingers.next() {
                Some(finger) => {
                    let [x, y] = moved(finger, &spot.at, one.ways);
                    (true, (f64::from(x), -f64::from(y)))
                }
                None => (false, (0.0, 0.0)),
            },
        }
    }

    /// The same as from a real one
    pub fn state(&self, layout: &Layout, wants: &Wants) -> State {
        let mut state = State {
            z: self.z,
            ball: [self.ball.0 as f32, self.ball.1 as f32],
            ..State::default()
        };
        for finger in self.fingers.values() {
            let Some(control) = wants.controls.get(finger.control) else {
                continue;
            };
            let spot = layout.spots.iter().find(|s| s.control == finger.control);
            let (Some(spot), Some(input)) = (spot, control.on.first()) else {
                continue;
            };
            match input {
                Input::Button(button) if control.shape == Shape::Slider => {
                    state.set(*button, along(&spot.at, finger.at));
                }
                Input::Button(_) => {
                    for control in pressed(finger, layout, wants) {
                        if let Some(Input::Button(button)) = wants.controls[control].on.first() {
                            state.set(*button, 1.0);
                        }
                    }
                }
                Input::LeftStick | Input::RightStick | Input::Dpad => {
                    let stick = moved(finger, &spot.at, control.ways);
                    let (place, thumb) = match input {
                        Input::LeftStick => (Some(&mut state.left), Button::LeftThumb),
                        Input::RightStick => (Some(&mut state.right), Button::RightThumb),
                        _ => (None, Button::LeftThumb),
                    };
                    match place {
                        Some(place) => *place = stick,
                        None => state.set_dpad(stick),
                    }
                    if finger.is_twice {
                        state.set(thumb, 1.0);
                    }
                }
                _ => {}
            }
        }
        state
    }
}

/// How far up or to the right in something, from 0 to 1
fn along(spot: &Rect, at: (f64, f64)) -> f32 {
    let part = match spot.w > spot.h {
        true => (at.0 - spot.x - spot.h / 2.0) / (spot.w - spot.h),
        false => 1.0 - (at.1 - spot.y - spot.w / 2.0) / (spot.h - spot.w),
    };
    part.clamp(0.0, 1.0) as f32
}

/// Where a finger has a stick, to the right and up
fn moved(finger: &Finger, spot: &Rect, ways: Option<u8>) -> [f32; 2] {
    // The edge is where the knob gets to, not that of the whole thing.
    let far = spot.w / 2.0 * 0.72;
    let (x, y) = (finger.at.0 - finger.from.0, finger.from.1 - finger.at.1);
    let stick = [(x / far) as f32, (y / far) as f32];
    let much = length(stick).max(1.0);
    let stick = stick.map(|v| v / much);
    match ways {
        // A cross is pressed at once, and only its middle isn't.
        Some(ways) if length(stick) > 0.25 => {
            let much = length(stick);
            in_directions(stick.map(|v| v / much), ways)
        }
        Some(_) => [0.0, 0.0],
        None => stick,
    }
}

/// The buttons below a finger, which can be two
fn pressed(finger: &Finger, layout: &Layout, wants: &Wants) -> Vec<usize> {
    let is_button = |control: usize| {
        let one = wants.controls.get(control);
        one.is_some_and(|c| c.shape == Shape::Button && !c.is_disabled)
    };
    if !is_button(finger.control) {
        return Vec::new();
    }
    let all = layout.spots.iter().filter(|s| is_button(s.control));
    let mut near: Vec<(usize, f64)> = all
        .map(|s| (s.control, s.at.distance(finger.at)))
        .filter(|(_, far)| *far <= REACH)
        .collect();
    near.sort_by(|a, b| a.1.total_cmp(&b.1));
    let is_between = near.len() > 1 && near[0].1 > -BOTH && near[1].1 < BOTH;
    near.truncate(if is_between { 2 } else { 1 });
    near.into_iter().map(|(control, _)| control).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{Edges, Place, Space, lay_out};
    use crate::wants::Kind;

    fn pad(kind: Kind) -> (Wants, Layout) {
        let wants = Wants::new(kind);
        let space = Space {
            width: 390.0,
            height: 844.0,
            safe: Edges::default(),
        };
        let layout = lay_out(&wants, Place::Docked, &space, 1.0);
        (wants, layout)
    }

    fn middle(input: Input, wants: &Wants, layout: &Layout) -> (f64, f64) {
        let mut all = layout.spots.iter();
        let spot = all.find(|s| wants.controls[s.control].on[0] == input);
        spot.expect("it is there").at.middle()
    }

    #[test]
    fn two_thumbs() {
        let (wants, layout) = pad(Kind::Gamepad);
        let (mut hands, now) = (Hands::default(), Instant::now());
        let (x, y) = middle(Input::LeftStick, &wants, &layout);
        assert!(hands.touch("1", (x, y), &layout, &wants, now));
        hands.slide("1", (x + 200.0, y), &layout, &wants, now);
        let south = middle(Input::Button(Button::South), &wants, &layout);
        assert!(hands.touch("2", south, &layout, &wants, now));
        let state = hands.state(&layout, &wants);
        assert_eq!(state.left, [1.0, 0.0]);
        assert!(state.is_pressed(Button::South) && !state.is_pressed(Button::East));
        // Between two buttons, both are pressed.
        let east = middle(Input::Button(Button::East), &wants, &layout);
        let between = ((south.0 + east.0) / 2.0, (south.1 + east.1) / 2.0);
        hands.slide("2", between, &layout, &wants, now);
        let state = hands.state(&layout, &wants);
        assert!(state.is_pressed(Button::South) && state.is_pressed(Button::East));
        hands.slide("2", east, &layout, &wants, now);
        assert!(!hands.state(&layout, &wants).is_pressed(Button::South));
        hands.lift("1", now);
        hands.lift("2", now);
        assert!(hands.state(&layout, &wants).is_at_rest());
        assert!(!hands.touch("1", (195.0, 20.0), &layout, &wants, now));
    }

    #[test]
    fn a_cross_has_eight_directions() {
        let (wants, layout) = pad(Kind::TwoButtons);
        let (mut hands, now) = (Hands::default(), Instant::now());
        let (x, y) = middle(Input::Dpad, &wants, &layout);
        hands.touch("1", (x + 40.0, y - 38.0), &layout, &wants, now);
        assert_eq!(hands.state(&layout, &wants).dpad(), [1.0, 1.0]);
        hands.slide("1", (x - 40.0, y - 5.0), &layout, &wants, now);
        assert_eq!(hands.state(&layout, &wants).dpad(), [-1.0, 0.0]);
        hands.slide("1", (x - 4.0, y - 5.0), &layout, &wants, now);
        assert_eq!(hands.state(&layout, &wants).dpad(), [0.0, 0.0]);
    }

    #[test]
    fn two_taps_press_a_stick() {
        let (wants, layout) = pad(Kind::Gamepad);
        let (mut hands, now) = (Hands::default(), Instant::now());
        let at = middle(Input::RightStick, &wants, &layout);
        for ms in [0, 200] {
            let now = now + Duration::from_millis(ms);
            hands.touch("1", at, &layout, &wants, now);
            let is_pressed = hands.state(&layout, &wants).is_pressed(Button::RightThumb);
            assert_eq!(is_pressed, ms > 0);
            hands.lift("1", now);
        }
    }

    #[test]
    fn a_ball_goes_on_rolling() {
        let (wants, layout) = pad(Kind::Trackball);
        let (mut hands, mut now) = (Hands::default(), Instant::now());
        let (x, y) = middle(Input::Ball, &wants, &layout);
        hands.touch("1", (x, y), &layout, &wants, now);
        for i in 1..=5 {
            now += Duration::from_millis(16);
            hands.slide("1", (x + f64::from(i) * 8.0, y), &layout, &wants, now);
        }
        assert_eq!(hands.state(&layout, &wants).ball, [40.0, 0.0]);
        hands.lift("1", now);
        let mut steps = 0;
        while hands.is_rolling() {
            now += Duration::from_millis(16);
            hands.roll(now);
            steps += 1;
        }
        let far = hands.state(&layout, &wants).ball[0];
        assert!(far > 120.0 && steps > 20 && steps < 200, "{far} {steps}");
    }

    #[test]
    fn a_throttle_stays() {
        let (wants, layout) = pad(Kind::Flight);
        let (mut hands, now) = (Hands::default(), Instant::now());
        let (x, y) = middle(Input::LeftZ, &wants, &layout);
        hands.touch("1", (x, y - 200.0), &layout, &wants, now);
        assert!(!hands.is_used());
        hands.touch("1", (x, y), &layout, &wants, now);
        hands.slide("1", (x, y - 200.0), &layout, &wants, now);
        hands.lift("1", now);
        assert_eq!(hands.state(&layout, &wants).z, [1.0, 0.0]);
    }
}

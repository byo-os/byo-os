//! How a controller is held and pressed right now.

use crate::names::Button;

/// A stick from -1 to 1, to the right and up
pub type Stick = [f32; 2];

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct State {
    /// From 0 to 1. See [`Button::index`].
    pub buttons: [f32; Button::COUNT],
    pub left: Stick,
    pub right: Stick,
    /// Further axes, from -1 to 1
    pub z: Stick,
    /// How far something was rolled since it is there, in pixels to the right and up. Only how it changes means something.
    pub ball: [f32; 2],
    /// Degrees per second around the axes to the right, up and towards the person
    pub gyro: Option<[f32; 3]>,
    /// In g, along the same axes. At rest and flat on a table, it is `[0, 1, 0]`.
    pub accelerometer: Option<[f32; 3]>,
}

impl State {
    pub fn get(&self, button: Button) -> f32 {
        self.buttons[button.index()]
    }

    pub fn set(&mut self, button: Button, value: f32) {
        self.buttons[button.index()] = value.clamp(0.0, 1.0);
    }

    pub fn is_pressed(&self, button: Button) -> bool {
        self.get(button) >= 0.5
    }

    /// Nothing is pressed or moved, but for what stays where it is.
    pub fn is_at_rest(&self) -> bool {
        let is_still = |stick: Stick| stick.iter().all(|v| v.abs() < 0.2);
        self.buttons.iter().all(|b| *b < 0.2) && is_still(self.left) && is_still(self.right)
    }

    pub fn dpad(&self) -> Stick {
        let of = |more, less| self.get(more) - self.get(less);
        [
            of(Button::DPadRight, Button::DPadLeft),
            of(Button::DPadUp, Button::DPadDown),
        ]
    }

    pub fn set_dpad(&mut self, [x, y]: Stick) {
        self.set(Button::DPadRight, x);
        self.set(Button::DPadLeft, -x);
        self.set(Button::DPadUp, y);
        self.set(Button::DPadDown, -y);
    }

    /// A short text for another device: what isn't at rest, such as `south=1 left-stick=0.5,-1`
    pub fn text(&self) -> String {
        let mut all = Vec::new();
        for button in Button::ALL {
            let value = self.get(*button);
            if value > 0.0 {
                all.push(format!("{button}={value:.2}"));
            }
        }
        let mut add = |name: &str, values: &[f32]| {
            if values.iter().any(|v| *v != 0.0) {
                let values: Vec<String> = values.iter().map(|v| format!("{v:.3}")).collect();
                all.push(format!("{name}={}", values.join(",")));
            }
        };
        add("left-stick", &self.left);
        add("right-stick", &self.right);
        add("z", &self.z);
        add("trackball", &self.ball);
        add("gyro", &self.gyro.unwrap_or_default());
        add("accelerometer", &self.accelerometer.unwrap_or_default());
        all.join(" ")
    }

    /// Nothing that someone else says can be more than all the way.
    pub fn parse(text: &str) -> Option<Self> {
        fn all<const N: usize>(text: &str, most: f32) -> Option<[f32; N]> {
            let all = text.split(',').map(|v| v.parse::<f32>().ok());
            let all = all.map(|v| v.filter(|v| v.is_finite()).map(|v| v.clamp(-most, most)));
            all.collect::<Option<Vec<f32>>>()?.try_into().ok()
        }
        let mut state = Self::default();
        for word in text.split_whitespace() {
            let (name, value) = word.split_once('=')?;
            match name {
                "left-stick" => state.left = all(value, 1.0)?,
                "right-stick" => state.right = all(value, 1.0)?,
                "z" => state.z = all(value, 1.0)?,
                "trackball" => state.ball = all(value, 1e7)?,
                "gyro" => state.gyro = Some(all(value, 4000.0)?),
                "accelerometer" => state.accelerometer = Some(all(value, 32.0)?),
                name => state.set(Button::parse(name)?, all::<1>(value, 1.0)?[0]),
            }
        }
        Some(state)
    }

    /// Two that are used for the same player: what is pressed or moved more on either counts.
    pub fn with(mut self, other: &Self) -> Self {
        for (mine, theirs) in self.buttons.iter_mut().zip(other.buttons) {
            *mine = mine.max(theirs);
        }
        let further = |a: Stick, b: Stick| match length(b) > length(a) {
            true => b,
            false => a,
        };
        self.left = further(self.left, other.left);
        self.right = further(self.right, other.right);
        for i in 0..2 {
            if other.z[i].abs() > self.z[i].abs() {
                self.z[i] = other.z[i];
            }
            self.ball[i] += other.ball[i];
        }
        self.gyro = self.gyro.or(other.gyro);
        self.accelerometer = self.accelerometer.or(other.accelerometer);
        self
    }

    /// How it is held, as a stick: 45 degrees are all the way.
    pub fn tilt(&self) -> Stick {
        let Some([x, y, z]) = self.accelerometer else {
            return [0.0, 0.0];
        };
        let angle = |side: f32, rest: f32| side.atan2(rest).to_degrees() / 45.0;
        // To the right, that side is lower, and is pulled less from above.
        let across = angle(-x, y.hypot(z));
        let along = angle(-z, y.hypot(x));
        [across.clamp(-1.0, 1.0), along.clamp(-1.0, 1.0)]
    }
}

pub fn length([x, y]: Stick) -> f32 {
    x.hypot(y)
}

/// Leave out what a stick says while nobody touches it, without a jump where it begins, and let it get to the edge.
pub fn without_rest(stick: Stick, rest: f32) -> Stick {
    const EDGE: f32 = 0.97;
    let far = length(stick);
    if far <= rest || far == 0.0 {
        return [0.0, 0.0];
    }
    let new = ((far - rest) / (EDGE - rest)).min(1.0);
    stick.map(|v| v / far * new)
}

/// As if it only had `ways` directions, 4 or 8
pub fn in_directions(stick: Stick, ways: u8) -> Stick {
    if length(stick) < 0.45 {
        return [0.0, 0.0];
    }
    let [x, y] = stick;
    if ways == 4 {
        return match x.abs() > y.abs() {
            true => [x.signum(), 0.0],
            false => [0.0, y.signum()],
        };
    }
    // A direction is an eighth of a turn.
    let part = |v: f32| match v.abs() / length(stick) > 0.3827 {
        true => v.signum(),
        false => 0.0,
    };
    [part(x), part(y)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sticks_rest_and_reach_the_edge() {
        assert_eq!(without_rest([0.1, 0.05], 0.15), [0.0, 0.0]);
        assert!(without_rest([0.16, 0.0], 0.15)[0] < 0.02);
        assert_eq!(without_rest([-0.98, 0.0], 0.15), [-1.0, 0.0]);
        let both = without_rest([0.7, 0.7], 0.15);
        assert!((length(both) - 1.0).abs() < 1e-5 && both[0] == both[1]);
    }

    #[test]
    fn directions() {
        assert_eq!(in_directions([0.2, 0.2], 8), [0.0, 0.0]);
        assert_eq!(in_directions([0.9, 0.2], 8), [1.0, 0.0]);
        assert_eq!(in_directions([0.6, -0.6], 8), [1.0, -1.0]);
        assert_eq!(in_directions([0.6, -0.65], 4), [0.0, -1.0]);
    }

    #[test]
    fn held_to_the_side() {
        let mut state = State::default();
        assert_eq!(state.tilt(), [0.0, 0.0]);
        state.accelerometer = Some([0.0, 1.0, 0.0]);
        assert_eq!(state.tilt(), [0.0, 0.0]);
        let half = std::f32::consts::FRAC_PI_8;
        state.accelerometer = Some([-half.sin(), half.cos(), 0.0]);
        assert!((state.tilt()[0] - 0.5).abs() < 1e-3);
    }

    #[test]
    fn two_for_one_player() {
        let (mut a, mut b) = (State::default(), State::default());
        a.set(Button::South, 1.0);
        a.left = [0.1, 0.0];
        b.left = [0.0, -0.9];
        b.set_dpad([-1.0, 0.0]);
        let both = a.with(&b);
        assert!(both.is_pressed(Button::South) && both.is_pressed(Button::DPadLeft));
        assert_eq!((both.left, both.dpad()), ([0.0, -0.9], [-1.0, 0.0]));
    }
}

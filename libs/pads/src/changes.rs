//! Having something on a controller do what something else does.

use crate::names::{Button, Input};
use crate::state::{State, Stick, length};

/// One line, such as `045e-028e app=notes south=east left-stick=dpad flip="left-y"`: first what is pressed, then what that does
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Changes {
    /// Which controllers, by the numbers of who made them and what they are. All without it, which is `*`.
    pub kind: Option<String>,
    pub app: Option<String>,
    /// What is on the left does what is on the right, or nothing. All else stays as it is.
    pub all: Vec<(Input, Option<Input>)>,
    /// Axes that are upside down: `left-x`, `left-y`, `right-x` and `right-y`
    pub flipped: [bool; 4],
    pub rest: Option<f32>,
}

const AXES: [&str; 4] = ["left-x", "left-y", "right-x", "right-y"];

impl Changes {
    pub fn parse(line: &str) -> Option<Self> {
        let mut words = line.split_whitespace();
        let name = |w: &str| (w != "*").then(|| w.to_owned());
        let mut new = Self {
            kind: name(words.next()?),
            ..Self::default()
        };
        for word in words {
            let Some((left, right)) = word.split_once('=') else {
                continue;
            };
            match left {
                "app" => new.app = name(right),
                "rest" => new.rest = right.parse().ok().filter(|r| (0.0..0.9).contains(r)),
                "flip" => {
                    for (is_it, axis) in new.flipped.iter_mut().zip(AXES) {
                        *is_it = right.split(',').any(|a| a == axis);
                    }
                }
                _ => {
                    let to = Input::parse(right);
                    if let Some(from) =
                        Input::parse(left).filter(|_| to.is_some() || right == "none")
                    {
                        new.all.retain(|(f, _)| *f != from);
                        new.all.push((from, to));
                    }
                }
            }
        }
        Some(new)
    }

    pub fn apply(&self, old: &State) -> State {
        let mut new = State {
            ball: old.ball,
            gyro: old.gyro,
            accelerometer: old.accelerometer,
            ..State::default()
        };
        let all = Button::ALL.iter().map(|b| Input::Button(*b));
        let others = [
            Input::LeftStick,
            Input::RightStick,
            Input::LeftZ,
            Input::RightZ,
        ];
        for from in all.chain(others) {
            let direct = self.all.iter().find(|(f, _)| *f == from);
            // The cross as a whole
            let whole = || {
                let is_part = matches!(from, Input::Button(b) if Button::DPAD.contains(&b));
                let cross = self.all.iter().find(|(f, _)| *f == Input::Dpad);
                cross.filter(|_| is_part)
            };
            match direct.or_else(whole) {
                None => give(&mut new, from, read(old, from)),
                Some((Input::Dpad, to)) => {
                    let Input::Button(part) = from else {
                        continue;
                    };
                    let mut cross = State::default();
                    cross.set(part, old.get(part));
                    if let Some(to) = to {
                        give(&mut new, *to, cross.dpad());
                    }
                }
                Some((_, Some(to))) => give(&mut new, *to, read(old, from)),
                Some((_, None)) => {}
            }
        }
        let flip = |v: &mut f32, is_flipped: bool| {
            if is_flipped {
                *v = -*v;
            }
        };
        let [lx, ly, rx, ry] = self.flipped;
        flip(&mut new.left[0], lx);
        flip(&mut new.left[1], ly);
        flip(&mut new.right[0], rx);
        flip(&mut new.right[1], ry);
        new
    }

    /// As a line again
    pub fn text(&self) -> String {
        let any = |name: &Option<String>| name.clone().unwrap_or_else(|| "*".to_owned());
        let mut text = any(&self.kind);
        if let Some(app) = &self.app {
            text += &format!(" app={app}");
        }
        for (from, to) in &self.all {
            text += &format!(" {}={}", from.name(), to.map_or("none", Input::name));
        }
        let flipped = AXES.iter().zip(self.flipped).filter(|(_, is_it)| *is_it);
        let flipped: Vec<&str> = flipped.map(|(a, _)| *a).collect();
        if !flipped.is_empty() {
            text += &format!(" flip={}", flipped.join(","));
        }
        if let Some(rest) = self.rest {
            text += &format!(" rest={rest}");
        }
        text
    }
}

/// Something as a direction. One button is upwards.
fn read(state: &State, from: Input) -> Stick {
    match from {
        Input::Button(button) => [0.0, state.get(button)],
        Input::LeftStick => state.left,
        Input::RightStick => state.right,
        Input::Dpad => state.dpad(),
        Input::LeftZ => [0.0, state.z[0]],
        Input::RightZ => [0.0, state.z[1]],
        _ => [0.0, 0.0],
    }
}

/// Several can do the same.
fn give(state: &mut State, to: Input, value: Stick) {
    let more = |old: Stick| match length(value) > length(old) {
        true => value,
        false => old,
    };
    match to {
        Input::Button(button) => {
            let value = length(value).max(state.get(button));
            state.set(button, value);
        }
        Input::LeftStick => state.left = more(state.left),
        Input::RightStick => state.right = more(state.right),
        Input::Dpad => {
            let [x, y] = value;
            let parts = [
                (Button::DPadRight, x),
                (Button::DPadLeft, -x),
                (Button::DPadUp, y),
                (Button::DPadDown, -y),
            ];
            for (button, value) in parts {
                state.set(button, value.max(state.get(button)));
            }
        }
        Input::LeftZ => state.z[0] = more([0.0, state.z[0]])[1],
        Input::RightZ => state.z[1] = more([0.0, state.z[1]])[1],
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sticks_and_the_cross() {
        let changes = Changes::parse("* left-stick=dpad dpad=left-stick flip=right-y").unwrap();
        let mut state = State::default();
        state.set(Button::DPadLeft, 1.0);
        state.right = [0.5, 0.5];
        let new = changes.apply(&state);
        assert_eq!((new.left, new.right), ([-1.0, 0.0], [0.5, -0.5]));
        assert_eq!(new.dpad(), [0.0, 0.0]);
        let state = State {
            left: [0.0, 1.0],
            ..State::default()
        };
        assert_eq!(changes.apply(&state).dpad(), [0.0, 1.0]);
    }
}

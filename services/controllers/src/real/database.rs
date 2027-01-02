//! Controllers that don't say right what their buttons are, from the database that SDL uses.

use std::collections::HashMap;

use byo_pads::names::Button;
use byo_pads::state::State;

const ALL: &str = include_str!("../../data/controllers.txt");

/// Where something is from
#[derive(Debug, Clone, Copy, PartialEq)]
enum From {
    Button(usize),
    /// Which axis, whether it is upside down, and which half of it
    Axis(usize, bool, Half),
    /// Which hat, and a bit for the direction
    Hat(usize, u8),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Half {
    Both,
    More,
    Less,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum To {
    Button(Button),
    /// Which of four axes, and which half of it
    Axis(usize, Half),
}

/// Which number means what
#[derive(Debug, Clone, PartialEq)]
pub struct Mapping {
    pub name: String,
    all: Vec<(To, From)>,
}

/// What a controller says, by numbers: buttons, axes from -1 to 1, and hats
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Numbers {
    pub buttons: Vec<bool>,
    pub axes: Vec<f32>,
    pub hats: Vec<[i8; 2]>,
}

/// The name that SDL has for a kind of controller
pub fn guid(bus: u16, vendor: u16, product: u16, version: u16) -> String {
    let all = [bus, 0, vendor, 0, product, 0, version, 0];
    let bytes = all.iter().flat_map(|n| n.to_le_bytes());
    bytes.map(|b| format!("{b:02x}")).collect()
}

fn half(text: &str) -> (Half, &str) {
    match text.as_bytes().first() {
        Some(b'+') => (Half::More, &text[1..]),
        Some(b'-') => (Half::Less, &text[1..]),
        _ => (Half::Both, text),
    }
}

fn to(text: &str) -> Option<To> {
    let (part, name) = half(text);
    let button = match name {
        "a" => Button::South,
        "b" => Button::East,
        "x" => Button::West,
        "y" => Button::North,
        "back" => Button::Select,
        "start" => Button::Start,
        "guide" => Button::Mode,
        "leftshoulder" => Button::LeftTrigger,
        "rightshoulder" => Button::RightTrigger,
        "lefttrigger" => Button::LeftTrigger2,
        "righttrigger" => Button::RightTrigger2,
        "leftstick" => Button::LeftThumb,
        "rightstick" => Button::RightThumb,
        "dpup" => Button::DPadUp,
        "dpdown" => Button::DPadDown,
        "dpleft" => Button::DPadLeft,
        "dpright" => Button::DPadRight,
        "misc1" => Button::Share,
        "touchpad" => Button::Touchpad,
        "paddle1" => Button::Paddle1,
        "paddle2" => Button::Paddle2,
        "paddle3" => Button::Paddle3,
        "paddle4" => Button::Paddle4,
        "leftx" => return Some(To::Axis(0, part)),
        "lefty" => return Some(To::Axis(1, part)),
        "rightx" => return Some(To::Axis(2, part)),
        "righty" => return Some(To::Axis(3, part)),
        _ => return None,
    };
    Some(To::Button(button))
}

fn from(text: &str) -> Option<From> {
    let (part, name) = half(text);
    let (name, is_turned) = match name.strip_suffix('~') {
        Some(name) => (name, true),
        None => (name, false),
    };
    let number = |text: &str| text.parse().ok();
    match name.split_at_checked(1)? {
        ("b", n) => number(n).map(From::Button),
        ("a", n) => number(n).map(|n| From::Axis(n, is_turned, part)),
        ("h", n) => {
            let (hat, way) = n.split_once('.')?;
            Some(From::Hat(hat.parse().ok()?, way.parse().ok()?))
        }
        _ => None,
    }
}

fn parse(line: &str) -> Option<(&str, Mapping)> {
    let mut parts = line.split(',');
    let (guid, name) = (parts.next()?, parts.next()?);
    let all = parts.filter_map(|part| {
        let (left, right) = part.split_once(':')?;
        Some((to(left)?, from(right)?))
    });
    let all: Vec<_> = all.collect();
    let name = name.to_owned();
    (guid.len() == 32 && !all.is_empty()).then_some((guid, Mapping { name, all }))
}

/// The version of a controller often isn't in the list, but it works like the others then.
pub fn find(guid: &str) -> Option<Mapping> {
    let lines: HashMap<&str, &str> = ALL
        .lines()
        .filter_map(|l| Some((l.get(..32)?, l)))
        .collect();
    let exact = lines.get(guid).copied();
    let start = guid.get(..20)?;
    let same = || ALL.lines().find(|l| l.starts_with(start));
    // Without a maker, it could be anything.
    let has_maker = guid.get(8..12) != Some("0000");
    let line = exact.or_else(|| same().filter(|_| has_maker))?;
    parse(line).map(|(_, mapping)| mapping)
}

impl Mapping {
    /// What something is at, from -1 to 1 for both halves of an axis, and from 0 to 1 otherwise
    fn read(&self, from: From, is_trigger: bool, numbers: &Numbers) -> f32 {
        match from {
            From::Button(n) => f32::from(numbers.buttons.get(n).copied().unwrap_or(false)),
            From::Axis(n, is_turned, part) => {
                let value = numbers.axes.get(n).copied().unwrap_or(0.0);
                let value = if is_turned { -value } else { value };
                match part {
                    Half::More => value.max(0.0),
                    Half::Less => (-value).max(0.0),
                    // At rest, a trigger is at the lower end.
                    Half::Both if is_trigger => (value + 1.0) / 2.0,
                    Half::Both => value,
                }
            }
            From::Hat(n, way) => {
                let [x, y] = numbers.hats.get(n).copied().unwrap_or_default();
                let is_on = match way {
                    1 => y < 0,
                    2 => x > 0,
                    4 => y > 0,
                    _ => x < 0,
                };
                f32::from(is_on)
            }
        }
    }

    pub fn state(&self, numbers: &Numbers) -> State {
        let mut state = State::default();
        let mut axes = [0.0_f32; 4];
        for (to, from) in &self.all {
            match to {
                To::Button(button) => {
                    let value = self.read(*from, true, numbers);
                    state.set(*button, value.max(state.get(*button)));
                }
                To::Axis(axis, Half::Both) => axes[*axis] += self.read(*from, false, numbers),
                To::Axis(axis, part) => {
                    let value = self.read(*from, true, numbers);
                    axes[*axis] += if *part == Half::Less { -value } else { value };
                }
            }
        }
        let [x, y, rx, ry] = axes.map(|v| v.clamp(-1.0, 1.0));
        // Theirs go down.
        (state.left, state.right) = ([x, -y], [rx, -ry]);
        state
    }

    pub fn buttons(&self) -> Vec<Button> {
        let all = self.all.iter().filter_map(|(to, _)| match to {
            To::Button(button) => Some(*button),
            To::Axis(..) => None,
        });
        all.collect()
    }

    pub fn has_right_stick(&self) -> bool {
        self.all.iter().any(|(to, _)| matches!(to, To::Axis(2, _)))
    }

    pub fn has_left_stick(&self) -> bool {
        self.all.iter().any(|(to, _)| matches!(to, To::Axis(0, _)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_of_the_list_can_be_read() {
        // The last is for controllers that have no numbers.
        let lines = ALL
            .lines()
            .filter(|l| !l.starts_with('#') && !l.starts_with("xinput,"));
        let (mut count, mut bad) = (0, Vec::new());
        for line in lines {
            count += 1;
            match parse(line) {
                Some((_, mapping)) if !mapping.buttons().is_empty() => {}
                _ => bad.push(line),
            }
        }
        assert!(count > 600 && bad.is_empty(), "{bad:?}");
    }

    #[test]
    fn what_numbers_mean() {
        assert_eq!(
            guid(3, 0x2dc8, 0x3019, 0x0111),
            "03000000c82d00001930000011010000"
        );
        let mapping = find(&guid(3, 0x2dc8, 0x3019, 0x0111)).expect("it is in the list");
        assert_eq!(mapping.name, "8BitDo 64");
        // A version that isn't
        assert!(find(&guid(3, 0x2dc8, 0x3019, 0x0999)).is_some());
        assert!(find(&guid(3, 0, 0, 1)).is_none());
        let mut numbers = Numbers {
            buttons: vec![false; 14],
            axes: vec![0.5, 1.0, 0.0, 0.0],
            hats: vec![[1, -1]],
        };
        numbers.buttons[1] = true;
        let state = mapping.state(&numbers);
        assert!(state.is_pressed(Button::East) && !state.is_pressed(Button::South));
        assert_eq!((state.left, state.dpad()), ([0.5, -1.0], [1.0, 1.0]));
    }

    #[test]
    fn halves_of_axes() {
        let line = format!(
            "{},Odd,lefttrigger:+a2,righttrigger:-a2,a:b0,dpup:-a1~,",
            "0".repeat(32)
        );
        let (_, mapping) = parse(&line).unwrap();
        let numbers = Numbers {
            axes: vec![0.0, 1.0, -0.6],
            ..Numbers::default()
        };
        let state = mapping.state(&numbers);
        assert_eq!(state.get(Button::LeftTrigger2), 0.0);
        assert_eq!(state.get(Button::RightTrigger2), 0.6);
        assert!(state.is_pressed(Button::DPadUp));
    }
}

//! What a game wants to be told: which kind of controller suits it, and what it calls what is on it.

use byo::Prop;
use byo_kit::plain;
use byo_kit::props::{get, has};

use crate::names::{Button, Input, names};
use crate::state::{State, Stick, in_directions, length};

/// More than that isn't a controller.
pub const MOST_CONTROLS: usize = 40;
const MOST_PLAYERS: usize = 8;
const MOST_LABEL: usize = 16;

names! {
    /// Kinds of controllers, by what was usual with the consoles that had them
    Kind {
        /// Two sticks, a cross, four buttons and four triggers
        Gamepad = "gamepad",
        /// A digital stick and one button
        OneButton = "one-button",
        /// A cross and two buttons
        TwoButtons = "two-buttons",
        /// A cross and three buttons in a row
        ThreeButtons = "three-buttons",
        /// A cross, four buttons and two triggers
        FourButtons = "four-buttons",
        /// A cross and two rows of three buttons: A B C and X Y Z
        SixButtons = "six-buttons",
        /// A stick, two large buttons and four small ones for the camera
        CButtons = "c-buttons",
        /// A stick and two rows of three buttons, as on a cabinet
        Arcade = "arcade",
        /// A ball that one rolls, and three buttons
        Trackball = "trackball",
        /// A stick with a trigger, a throttle and a rudder
        Flight = "flight",
        /// Only what the game lists
        Custom = "custom",
    }
}

names! {
    /// How something looks and works on the screen, if that isn't what it is on a controller
    Shape {
        Button = "button",
        Stick = "stick",
        /// A cross
        Dpad = "dpad",
        /// Four buttons, one for each direction
        Buttons = "buttons",
        Ball = "trackball",
        /// It stays where one leaves it.
        Slider = "slider",
        /// Nothing to touch
        Motion = "motion",
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Control {
    /// What the game calls it
    pub id: String,
    /// Where it is on a controller. Any of them will do, and the first says where it is on the screen.
    pub on: Vec<Input>,
    pub shape: Shape,
    pub label: Option<String>,
    pub icon: Option<String>,
    /// How far it is pressed matters.
    pub is_analog: bool,
    /// A stick that only knows so many directions
    pub ways: Option<u8>,
    /// There is no use for it right now, so it isn't on the screen.
    pub is_hidden: bool,
    /// It is on the screen, but can't be pressed.
    pub is_disabled: bool,
    /// How large it is on the screen, compared with what is usual
    pub scale: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    One(f32),
    Two(Stick),
    Three([f32; 3]),
}

impl Control {
    pub fn new(on: Input) -> Self {
        let shape = match on {
            Input::Button(_) => Shape::Button,
            Input::LeftStick | Input::RightStick => Shape::Stick,
            Input::Dpad => Shape::Dpad,
            Input::LeftZ | Input::RightZ => Shape::Slider,
            Input::Ball => Shape::Ball,
            Input::Tilt | Input::Gyro | Input::Accelerometer => Shape::Motion,
        };
        Self {
            id: on.name().to_owned(),
            on: vec![on],
            shape,
            label: None,
            icon: None,
            is_analog: matches!(
                on,
                Input::Button(Button::LeftTrigger2 | Button::RightTrigger2)
                    | Input::LeftZ
                    | Input::RightZ
            ),
            ways: (on == Input::Dpad).then_some(8),
            is_hidden: false,
            is_disabled: false,
            scale: 1.0,
        }
    }

    fn labelled(button: Button, label: &str) -> Self {
        let label = Some(label.to_owned());
        Self {
            label,
            is_analog: false,
            ..Self::new(Input::Button(button))
        }
    }

    /// A `game-control` of a game. What isn't on any controller can't be used.
    pub fn parse(id: &str, props: &[Prop]) -> Option<Self> {
        let on = get(props, "on").unwrap_or(id);
        let shape = get(props, "kind").and_then(Shape::parse);
        let on: Vec<Input> = on
            .split([' ', ','])
            .filter_map(Input::parse)
            // That is for the system.
            .filter(|input| *input != Input::Button(Button::Mode))
            .map(|input| match shape {
                Some(Shape::Ball) => Input::Ball,
                _ => input,
            })
            .collect();
        let mut new = Self::new(*on.first()?);
        new.on = on;
        new.id = id.to_owned();
        if let Some(shape) = shape.filter(|s| new.can_be(*s)) {
            new.shape = shape;
        }
        let words = |name| {
            let text = get(props, name).map(|text| plain::line(text, MOST_LABEL));
            text.filter(|text| !text.is_empty())
        };
        new.label = words("label");
        new.icon = get(props, "icon").map(str::to_owned);
        new.is_analog = new.shape == Shape::Slider || has(props, "analog");
        if new.shape == Shape::Buttons {
            new.ways = Some(8);
        }
        if has(props, "digital") || get(props, "digital").is_some() {
            new.ways = Some(match get(props, "digital") {
                Some("4") => 4,
                _ => 8,
            });
        }
        new.is_hidden = has(props, "hidden");
        new.is_disabled = has(props, "disabled");
        new.scale = match get(props, "size") {
            Some("small") => 0.8,
            Some("large") => 1.25,
            _ => 1.0,
        };
        Some(new)
    }

    fn can_be(&self, shape: Shape) -> bool {
        match self.on.first() {
            Some(Input::Button(_)) => matches!(shape, Shape::Button | Shape::Slider),
            Some(Input::LeftStick | Input::RightStick | Input::Dpad) => {
                matches!(shape, Shape::Stick | Shape::Dpad | Shape::Buttons)
            }
            _ => false,
        }
    }

    pub fn is_on(&self, input: Input) -> bool {
        self.on.contains(&input)
    }

    /// Whether it is a stick or so, with two numbers
    pub fn has_two(&self) -> bool {
        let first = self.on.first();
        first.is_some_and(|on| {
            matches!(
                on,
                Input::LeftStick | Input::RightStick | Input::Dpad | Input::Ball | Input::Tilt
            )
        })
    }
}

/// A `game-controls`, with what is in it
#[derive(Debug, Clone, PartialEq)]
pub struct Wants {
    pub kind: Kind,
    pub controls: Vec<Control>,
    pub players: usize,
}

impl Wants {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            controls: usual(kind),
            players: 1,
        }
    }

    /// `controls` are the `game-control` in it, in their order. Each takes the place of whatever the kind has there.
    pub fn parse<'a>(
        props: &[Prop],
        controls: impl IntoIterator<Item = (&'a str, &'a [Prop])>,
    ) -> Self {
        let kind = get(props, "kind").and_then(Kind::parse);
        let mut new = Self::new(kind.unwrap_or(Kind::Gamepad));
        let named = controls.into_iter().take(MOST_CONTROLS);
        let named: Vec<Control> = named
            .filter_map(|(id, props)| Control::parse(id, props))
            .collect();
        let (stick, cross) = (Input::LeftStick, Input::Dpad);
        // With only one of them, they are the same.
        let is_one = !(new.has(stick) && new.has(cross));
        let is_taken = |on: &Input| {
            let is_mover = |on: &Input| [stick, cross].contains(on);
            let is_same = |other: &Input| on == other || is_one && is_mover(on) && is_mover(other);
            named.iter().flat_map(|c| &c.on).any(is_same)
        };
        new.controls.retain(|c| !c.on.iter().any(is_taken));
        new.controls.extend(named);
        let players = get(props, "players").and_then(|p| p.parse().ok());
        new.players = players.unwrap_or(1).clamp(1, MOST_PLAYERS);
        new
    }

    /// All of it as text, for a device somewhere else: a line for the kind, and one for each control, with tabs in between
    pub fn text(&self) -> String {
        let mut lines = vec![self.kind.name().to_owned()];
        let plain = |text: &str| text.replace(char::is_control, " ");
        for control in &self.controls {
            let on: Vec<&str> = control.on.iter().map(|on| on.name()).collect();
            let mut line = vec![
                plain(&control.id),
                format!("on={}", on.join(" ")),
                format!("kind={}", control.shape.name()),
            ];
            let words = [("label", &control.label), ("icon", &control.icon)];
            let words = words
                .into_iter()
                .filter_map(|(k, v)| Some((k, v.as_ref()?)));
            line.extend(words.map(|(name, text)| format!("{name}={}", plain(text))));
            line.extend(control.ways.map(|ways| format!("digital={ways}")));
            line.extend(match control.scale {
                scale if scale < 1.0 => Some("size=small".to_owned()),
                scale if scale > 1.0 => Some("size=large".to_owned()),
                _ => None,
            });
            let flags = [
                ("analog", control.is_analog),
                ("hidden", control.is_hidden),
                ("disabled", control.is_disabled),
            ];
            let flags = flags.into_iter().filter(|(_, is_on)| *is_on);
            line.extend(flags.map(|(name, _)| name.to_owned()));
            lines.push(line.join("\t"));
        }
        lines.join("\n")
    }

    /// The other way around. Whatever is wrong in it is left out.
    pub fn parse_text(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let kind = Kind::parse(lines.next()?)?;
        let one = |line: &str| {
            let (id, props) = line.split_once('\t')?;
            let props = props.split('\t').map(|prop| match prop.split_once('=') {
                Some((name, value)) => Prop::val(name.to_owned(), value.to_owned()),
                None => Prop::flag(prop.to_owned()),
            });
            Control::parse(id, &props.collect::<Vec<_>>())
        };
        let controls = lines.take(MOST_CONTROLS).filter_map(one).collect();
        Some(Self {
            kind,
            controls,
            players: 1,
        })
    }

    pub fn has(&self, input: Input) -> bool {
        self.controls.iter().any(|c| c.is_on(input))
    }

    pub fn has_motion(&self) -> bool {
        let mut all = self.controls.iter().flat_map(|c| &c.on);
        all.any(|on| on.is_motion())
    }

    /// What all of it is now, by the names that the game has for it
    pub fn read(&self, state: &State) -> Vec<Value> {
        self.controls.iter().map(|c| self.value(c, state)).collect()
    }

    fn value(&self, control: &Control, state: &State) -> Value {
        let Some(first) = control.on.first() else {
            return Value::One(0.0);
        };
        match first {
            _ if control.is_disabled && control.has_two() => Value::Two([0.0, 0.0]),
            _ if control.is_disabled => Value::One(0.0),
            Input::Gyro => Value::Three(state.gyro.unwrap_or_default()),
            Input::Accelerometer => Value::Three(state.accelerometer.unwrap_or_default()),
            Input::Ball => Value::Two(state.ball),
            _ if control.has_two() => Value::Two(self.stick(control, state)),
            _ => {
                let all = control.on.iter().map(|on| match on {
                    Input::Button(button) => state.get(*button),
                    Input::LeftZ => state.z[0],
                    Input::RightZ => state.z[1],
                    _ => 0.0,
                });
                let most = all.fold(0.0_f32, |a, b| if b.abs() > a.abs() { b } else { a });
                Value::One(match control.is_analog || control.shape == Shape::Slider {
                    true => most,
                    false => f32::from(most >= 0.5),
                })
            }
        }
    }

    fn stick(&self, control: &Control, state: &State) -> Stick {
        let one = |on: &Input| match on {
            Input::LeftStick => state.left,
            Input::RightStick => state.right,
            Input::Dpad => state.dpad(),
            Input::Tilt => state.tilt(),
            _ => [0.0, 0.0],
        };
        let mut all: Vec<Stick> = control.on.iter().map(one).collect();
        // The cross and the left stick are the same if a game only knows one of them.
        if control.is_on(Input::LeftStick) && !self.has_dpad() {
            all.push(state.dpad());
        } else if control.is_on(Input::Dpad) && !self.has(Input::LeftStick) {
            all.push(state.left);
        }
        let further = |a: Stick, b: Stick| if length(b) > length(a) { b } else { a };
        let most = all.into_iter().fold([0.0, 0.0], further);
        match control.ways {
            Some(ways) => in_directions(most, ways),
            None => {
                // Two directions of a cross are further than a stick goes.
                let far = length(most).max(1.0);
                most.map(|v| v / far)
            }
        }
    }

    fn has_dpad(&self) -> bool {
        let is_dpad = |b: &Button| self.has(Input::Button(*b));
        self.has(Input::Dpad) || Button::DPAD.iter().any(is_dpad)
    }
}

/// What is on controllers of a kind, and what is written on it if that isn't up to who has made it
fn usual(kind: Kind) -> Vec<Control> {
    use Button as B;
    use Input as I;
    let all = |inputs: &[Input]| -> Vec<Control> {
        inputs.iter().map(|input| Control::new(*input)).collect()
    };
    let named = |names: &[(Button, &str)]| -> Vec<Control> {
        let one = |(button, name): &(Button, &str)| Control::labelled(*button, name);
        names.iter().map(one).collect()
    };
    let cross = || all(&[I::Dpad]);
    let start = || named(&[(B::Select, "Select"), (B::Start, "Start")]);
    let digital = || Control {
        ways: Some(8),
        ..Control::new(I::LeftStick)
    };
    match kind {
        Kind::Gamepad => {
            let mut new = all(&[I::LeftStick, I::Dpad, I::RightStick]);
            let others = [B::C, B::Z, B::Mode, B::Share, B::Touchpad];
            let others = [
                &others[..],
                &B::DPAD,
                &[B::Paddle1, B::Paddle2, B::Paddle3, B::Paddle4],
            ]
            .concat();
            let buttons = B::ALL.iter().filter(|b| !others.contains(b));
            new.extend(buttons.map(|b| Control::new(I::Button(*b))));
            new
        }
        Kind::OneButton => [vec![digital()], named(&[(B::South, "Fire")])].concat(),
        Kind::TwoButtons => [cross(), named(&[(B::South, "B"), (B::East, "A")]), start()].concat(),
        Kind::ThreeButtons => [
            cross(),
            named(&[
                (B::West, "A"),
                (B::South, "B"),
                (B::East, "C"),
                (B::Start, "Start"),
            ]),
        ]
        .concat(),
        Kind::FourButtons => [
            cross(),
            named(&[
                (B::South, "B"),
                (B::East, "A"),
                (B::West, "Y"),
                (B::North, "X"),
                (B::LeftTrigger, "L"),
                (B::RightTrigger, "R"),
            ]),
            start(),
        ]
        .concat(),
        Kind::SixButtons => [
            cross(),
            named(&[
                (B::West, "A"),
                (B::South, "B"),
                (B::East, "C"),
                (B::LeftTrigger, "X"),
                (B::North, "Y"),
                (B::RightTrigger, "Z"),
                (B::Select, "Mode"),
                (B::Start, "Start"),
            ]),
        ]
        .concat(),
        Kind::CButtons => {
            let camera = Control {
                shape: Shape::Buttons,
                label: Some("C".into()),
                ways: Some(8),
                ..Control::new(I::RightStick)
            };
            [
                all(&[I::LeftStick, I::Dpad]),
                vec![camera],
                named(&[
                    (B::South, "A"),
                    (B::West, "B"),
                    (B::LeftTrigger2, "Z"),
                    (B::LeftTrigger, "L"),
                    (B::RightTrigger, "R"),
                    (B::Start, "Start"),
                ]),
            ]
            .concat()
        }
        Kind::Arcade => [
            vec![digital()],
            named(&[
                (B::West, "1"),
                (B::North, "2"),
                (B::RightTrigger, "3"),
                (B::South, "4"),
                (B::East, "5"),
                (B::RightTrigger2, "6"),
                (B::Select, "Coin"),
                (B::Start, "Start"),
            ]),
        ]
        .concat(),
        Kind::Trackball => [
            all(&[I::Ball]),
            named(&[
                (B::West, "1"),
                (B::South, "2"),
                (B::East, "3"),
                (B::Start, "Start"),
            ]),
        ]
        .concat(),
        Kind::Flight => [
            all(&[I::LeftZ, I::RightStick, I::RightZ]),
            named(&[
                (B::RightTrigger2, "Fire"),
                (B::South, "1"),
                (B::East, "2"),
                (B::West, "3"),
                (B::North, "4"),
                (B::Start, "Start"),
            ]),
        ]
        .concat(),
        Kind::Custom => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use byo_kit::out::{flag, val};

    use super::*;

    fn wants(controls: &[(&str, Vec<Prop>)]) -> Wants {
        Wants::parse(
            &[val("kind", "custom")],
            controls.iter().map(|(id, props)| (*id, &props[..])),
        )
    }

    #[test]
    fn as_text() {
        for kind in Kind::ALL {
            let wants = Wants::new(*kind);
            assert_eq!(Wants::parse_text(&wants.text()), Some(wants), "{kind:?}");
        }
        let more = wants(&[
            (
                "go",
                vec![val("on", "left-stick dpad"), val("digital", "4")],
            ),
            (
                "fire",
                vec![val("on", "east"), val("label", "A=\tB"), flag("hidden")],
            ),
        ]);
        let back = Wants::parse_text(&more.text()).unwrap();
        assert_eq!(back.controls[0], more.controls[0]);
        assert_eq!(back.controls.len(), 2);
        assert_eq!(Wants::parse_text("nonsense\n"), None);
    }

    #[test]
    fn names_of_the_game() {
        let wants = wants(&[
            ("move", vec![val("on", "left-stick")]),
            ("jump", vec![val("on", "south west"), val("label", "Jump")]),
            ("brake", vec![val("on", "left-trigger2"), flag("analog")]),
            ("home", vec![val("on", "mode")]),
            ("nonsense", vec![]),
        ]);
        assert_eq!(wants.controls.len(), 3);
        let mut state = State::default();
        state.set(Button::West, 1.0);
        state.set(Button::LeftTrigger2, 0.3);
        // There is nothing else that the cross would be for.
        state.set_dpad([1.0, 1.0]);
        let values = wants.read(&state);
        let part = 0.5_f32.sqrt();
        let Value::Two([x, y]) = values[0] else {
            panic!("{values:?}")
        };
        assert!((x - part).abs() < 1e-5 && (y - part).abs() < 1e-5);
        assert_eq!(values[1..], [Value::One(1.0), Value::One(0.3)]);
    }

    #[test]
    fn digital_sticks() {
        let wants = wants(&[("go", vec![val("on", "left-stick"), val("digital", "4")])]);
        let state = State {
            left: [0.5, -0.7],
            ..State::default()
        };
        assert_eq!(wants.read(&state), [Value::Two([0.0, -1.0])]);
    }

    #[test]
    fn kinds_have_what_they_had() {
        let count = |kind| Wants::new(kind).controls.len();
        assert_eq!(count(Kind::Gamepad), 3 + 12);
        assert_eq!((count(Kind::OneButton), count(Kind::SixButtons)), (2, 9));
        let six = Wants::new(Kind::SixButtons);
        let label = |b| {
            let mut all = six.controls.iter();
            all.find(|c| c.is_on(Input::Button(b)))?.label.clone()
        };
        assert_eq!(label(Button::West).as_deref(), Some("A"));
        assert_eq!(label(Button::North).as_deref(), Some("Y"));
        // Each control is there once.
        for kind in Kind::ALL {
            let mut ids: Vec<_> = Wants::new(*kind).controls;
            ids.sort_by(|a, b| a.id.cmp(&b.id));
            let all = ids.len();
            ids.dedup_by(|a, b| a.id == b.id);
            assert_eq!(ids.len(), all, "{kind}");
        }
    }

    #[test]
    fn what_is_disabled_does_nothing() {
        let wants = wants(&[("fire", vec![val("on", "south"), flag("disabled")])]);
        let mut state = State::default();
        state.set(Button::South, 1.0);
        assert_eq!(wants.read(&state), [Value::One(0.0)]);
    }

    #[test]
    fn a_kind_with_names_of_the_game() {
        let prop = |k: &str, v: &str| Prop::val(k.to_owned(), v.to_owned());
        let kind = [prop("kind", "two-buttons")];
        let (jump, go) = ([prop("on", "south")], [prop("on", "dpad")]);
        let all: [(&str, &[Prop]); 2] = [("jump", &jump), ("go", &go)];
        let wants = Wants::parse(&kind, all);
        let has = |id: &str| wants.controls.iter().any(|c| c.id == id);
        assert!(has("jump") && has("go") && has("start"));
        assert_eq!(
            wants.controls.len(),
            Wants::new(Kind::TwoButtons).controls.len()
        );
        let fits = |on: Input| wants.controls.iter().filter(|c| c.is_on(on)).count();
        assert_eq!(fits(Input::Button(Button::South)), 1);
        assert_eq!(fits(Input::LeftStick) + fits(Input::Dpad), 1);
    }
}

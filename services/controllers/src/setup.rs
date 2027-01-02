//! What people have chosen: when the controller on the screen is there, and what buttons do.

use byo_pads::changes::Changes;
use byo_pads::layout::Place;
use byo_pads::names::{Lettering, names};
use byo_pads::state::{State, without_rest};

names! {
    /// When the controller on the screen is there
    Show {
        /// While a game wants one, and nobody has a real one
        Auto = "auto",
        /// Also without a game, to go through everything else
        Always = "always",
        Never = "never",
    }
}

names! {
    /// What apps of Wayland and X11 get
    Others {
        /// A controller if they look for one, or else keys
        Auto = "auto",
        Controller = "controller",
        /// Keys and a mouse, for games that only know those
        Keys = "keys",
        /// Only what they can read themselves
        Nothing = "off",
    }
}

names! {
    /// What the left stick does outside of games
    StickUse {
        /// The pointer, but the focus on a phone, which has none
        Auto = "auto",
        Pointer = "pointer",
        /// The same as the cross
        Focus = "focus",
    }
}

/// What the domain `controllers` has, and what it is without anyone saying so
pub const SETTINGS: [(&str, &str); 15] = [
    ("show", "auto"),
    ("place", "auto"),
    ("moved", ""),
    ("size", "1"),
    ("opacity", "1"),
    ("labels", "auto"),
    ("rest", "0.12"),
    ("swap-confirm", "false"),
    ("navigate", "true"),
    ("left-stick", "auto"),
    ("rumble", "1"),
    ("speed", "1"),
    ("pointer-speed", "1"),
    ("others", "auto"),
    ("changes", ""),
];

#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub show: Show,
    /// `None` is what a game wants.
    pub place: Option<Place>,
    /// Where the floating one is
    pub moved: Option<(f64, f64)>,
    pub size: f64,
    pub opacity: f64,
    /// What is written on buttons. `None` is what the controller that someone has says.
    pub labels: Option<Lettering>,
    /// How far a stick has to be moved before it counts
    pub rest: f32,
    /// The button that means yes is the other one.
    pub is_swapped: bool,
    /// Controllers also work outside of games.
    pub navigates: bool,
    pub stick: StickUse,
    /// How strong it rumbles
    pub rumble: f32,
    /// How fast sticks scroll
    pub speed: f64,
    /// How fast the left one moves the pointer
    pub pointer_speed: f64,
    pub others: Others,
    pub changes: Vec<Changes>,
}

impl Default for Options {
    fn default() -> Self {
        let mut options = Self {
            show: Show::Auto,
            place: None,
            moved: None,
            size: 1.0,
            opacity: 1.0,
            labels: None,
            rest: 0.12,
            is_swapped: false,
            navigates: true,
            stick: StickUse::Auto,
            rumble: 1.0,
            speed: 1.0,
            pointer_speed: 1.0,
            others: Others::Auto,
            changes: Vec::new(),
        };
        for (key, value) in SETTINGS {
            options.set(key, value);
        }
        options
    }
}

impl Options {
    /// Whether something is different now
    pub fn set(&mut self, key: &str, value: &str) -> bool {
        let old = self.clone();
        let number = |from: f64, to: f64, usual: f64| {
            let number = value.parse().ok().filter(|v: &f64| v.is_finite());
            number.map_or(usual, |v| v.clamp(from, to))
        };
        match key {
            "show" => self.show = Show::parse(value).unwrap_or(Show::Auto),
            "place" => self.place = Place::parse(value),
            "moved" => {
                let all: Vec<f64> = value.split(' ').filter_map(|v| v.parse().ok()).collect();
                self.moved = match all[..] {
                    [x, y] if x.is_finite() && y.is_finite() => Some((x, y)),
                    _ => None,
                };
            }
            "size" => self.size = number(0.6, 1.6, 1.0),
            "opacity" => self.opacity = number(0.2, 1.0, 1.0),
            "labels" => self.labels = Lettering::parse(value),
            "rest" => self.rest = number(0.0, 0.6, 0.12) as f32,
            "swap-confirm" => self.is_swapped = value == "true",
            "navigate" => self.navigates = value != "false",
            "left-stick" => self.stick = StickUse::parse(value).unwrap_or(StickUse::Auto),
            "rumble" => self.rumble = number(0.0, 1.0, 1.0) as f32,
            "speed" => self.speed = number(0.2, 3.0, 1.0),
            "pointer-speed" => self.pointer_speed = number(0.2, 3.0, 1.0),
            "others" => self.others = Others::parse(value).unwrap_or(Others::Auto),
            "changes" => self.changes = value.lines().filter_map(Changes::parse).collect(),
            _ => {}
        }
        *self != old
    }

    /// What something on a controller does in an app. What is said for a controller and an app comes before what is for only one of
    /// them, and that before what is for all. Only one of them counts, so it is always clear which.
    pub fn changes_of(&self, kind: &str, app: &str) -> Option<&Changes> {
        let fits = |c: &&Changes| {
            c.kind.as_deref().is_none_or(|k| k == kind) && c.app.as_deref().is_none_or(|a| a == app)
        };
        let rank = |c: &&Changes| (c.app.is_some(), c.kind.is_some());
        self.changes.iter().filter(fits).max_by_key(rank)
    }

    pub fn apply(&self, state: &State, kind: &str, app: &str) -> State {
        let changes = self.changes_of(kind, app);
        let rest = changes.and_then(|c| c.rest).unwrap_or(self.rest);
        let mut state = changes.map_or(*state, |c| c.apply(state));
        state.left = without_rest(state.left, rest);
        state.right = without_rest(state.right, rest);
        state
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_pads::names::Button;

    fn held(all: &[Button]) -> State {
        let mut state = State::default();
        all.iter().for_each(|b| state.set(*b, 1.0));
        state
    }

    #[test]
    fn buttons_can_be_swapped() {
        let mut options = Options::default();
        let text = "* south=east east=south start=none\n* app=chess south=west\n045e-028e north=left-trigger";
        assert!(options.set("changes", text));
        let now = |kind: &str, app: &str, all: &[Button]| {
            let state = options.apply(&held(all), kind, app);
            let all = Button::ALL.iter().copied();
            all.filter(|b| state.is_pressed(*b)).collect::<Vec<_>>()
        };
        use Button as B;
        assert_eq!(now("x", "notes", &[B::South]), [B::East]);
        assert_eq!(now("x", "notes", &[B::South, B::Start]), [B::East]);
        assert_eq!(now("x", "chess", &[B::South]), [B::West]);
        assert_eq!(now("045e-028e", "notes", &[B::South]), [B::South]);
        assert_eq!(now("045e-028e", "notes", &[B::North]), [B::LeftTrigger]);
        let lines: Vec<String> = options.changes.iter().map(Changes::text).collect();
        assert_eq!(lines.join("\n"), text);
    }

    #[test]
    fn a_stick_that_isnt_quite_in_the_middle() {
        let options = Options::default();
        let state = State {
            left: [0.1, 0.0],
            right: [1.0, 0.0],
            ..State::default()
        };
        let state = options.apply(&state, "", "");
        assert_eq!((state.left, state.right), ([0.0, 0.0], [1.0, 0.0]));
    }
}

//! What fingers do with a page. On a phone, the mouse is one, too.
//!
//! The engine has no fingers, only a mouse that they have to be made into. The compositor finds out whether one scrolls, and
//! says that with `!scroll`, so what is left are presses. The page only hears of one once it is over, or it would select
//! text with every finger that moves a bit. Holding something is what the right button does. With that, the engine selects the
//! word there, and whoever moves the finger on selects more.

use byo::Prop;
use byo_kit::props::{get, number};

use crate::keys;
use crate::platform::HAS_MOMENTUM;
use crate::wire::Value;

/// How far a finger moves by accident
const STILL: f64 = 8.0;

/// Something for the engine: what a mouse would do, with how many presses in a row that is, if it isn't for us to count
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub kind: &'static str,
    pub props: Vec<Prop>,
    pub count: Option<i32>,
}

impl Step {
    /// Fingers have no buttons, so nobody else says that one is held.
    fn new(kind: &'static str, props: &[Prop], button: u8, count: Option<i32>) -> Self {
        let held = match (kind, button) {
            ("pointerup", _) => 0,
            (_, 2) => 2,
            _ => 1,
        };
        let is_kept = |prop: &&Prop| !matches!(prop.key(), "button" | "buttons");
        let mut props: Vec<Prop> = props.iter().filter(is_kept).cloned().collect();
        props.push(Prop::val("buttons", held.to_string()));
        if kind != "pointermove" {
            props.push(Prop::val("button", button.to_string()));
        }
        Self { kind, props, count }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    /// It may still become anything.
    Pressed,
    /// It was held, and the page has heard of the right button.
    Held,
    /// It selects more text.
    Selects,
}

#[derive(Debug)]
struct Finger {
    state: State,
    /// What it was put down with
    down: Vec<Prop>,
}

/// What the one finger does that isn't scrolling, and what goes on after one that is
#[derive(Debug, Default)]
pub struct Fingers {
    /// The page is on a phone. There, the mouse is a finger, too, so that one can try things out.
    pub is_phone: bool,
    finger: Option<Finger>,
    /// Where one was held that is gone already, as the page may take a moment to want a menu
    was_held: Option<(f64, f64)>,
    /// A menu that the page wants is about text that can still become more.
    has_menu: bool,
    /// We hear of momentum that the engine does by itself.
    is_ahead: bool,
}

/// What comes of an event
#[derive(Debug, Default, PartialEq)]
pub struct Outcome {
    pub steps: Vec<Step>,
    /// The menu that had to wait can be shown now.
    pub shows_menu: bool,
    /// The finger selects text from now on, also outside.
    pub captures: bool,
}

fn place(props: &[Prop]) -> (f64, f64) {
    let side = |name| number(props, name).unwrap_or(0.0);
    (side("x"), side("y"))
}

fn distance(a: &[Prop], b: &[Prop]) -> f64 {
    let side = |props, name| number(props, name).unwrap_or(0.0);
    let by = |name| side(a, name) - side(b, name);
    by("x").hypot(by("y"))
}

impl Fingers {
    /// What an event of a pointer is for the page, or nothing if it is an ordinary one of a mouse
    pub fn follow(&mut self, kind: &str, props: &[Prop]) -> Option<Outcome> {
        let mut outcome = Outcome::default();
        let is_right = number(props, "button") == Some(2.0);
        let is_primary = number(props, "button").unwrap_or(0.0) == 0.0;
        if kind == "pointerdown" {
            self.was_held = None;
        }
        if kind == "pointerdown" && is_primary {
            if !self.is_phone && get(props, "pointer-type") != Some("touch") {
                return None;
            }
            // If the last one is still there, nobody has said that it is gone.
            outcome.steps = self.cancel(props);
            self.finger = Some(Finger {
                state: State::Pressed,
                down: props.to_vec(),
            });
            return Some(outcome);
        }
        let finger = self.finger.as_mut()?;
        match (kind, finger.state) {
            ("pointerdown", State::Pressed) if is_right => {
                finger.state = State::Held;
                outcome.steps = right(props);
            }
            // This is a mouse, and nobody has said that the finger is gone.
            ("pointerdown", _) => {
                self.finger = None;
                return None;
            }
            // The release of the right button comes at once.
            ("pointerup", _) if is_right => {}
            ("pointermove", State::Held)
                if self.has_menu && distance(props, &finger.down) > STILL =>
            {
                finger.state = State::Selects;
                self.has_menu = false;
                outcome.captures = true;
                // Whole words, as after a double click
                outcome.steps = vec![
                    Step::new("pointerdown", &finger.down, 0, Some(2)),
                    Step::new("pointermove", props, 0, None),
                ];
            }
            ("pointermove", State::Selects) => {
                outcome.steps = vec![Step::new("pointermove", props, 0, None)];
            }
            ("pointermove", _) => {}
            ("pointerup", state) => {
                outcome.steps = match state {
                    State::Pressed => vec![
                        Step::new("pointerdown", &finger.down, 0, None),
                        // A bit away from there, it would be somewhere else.
                        Step::new("pointerup", &finger.down, 0, None),
                    ],
                    State::Held => Vec::new(),
                    // The menu is about all that is selected now.
                    State::Selects => {
                        let mut steps = vec![Step::new("pointerup", props, 0, Some(2))];
                        steps.extend(right(props));
                        steps
                    }
                };
                self.was_held = (state == State::Held).then(|| place(&finger.down));
                self.finger = None;
                outcome.shows_menu = std::mem::take(&mut self.has_menu);
            }
            ("pointercancel", _) => {
                outcome.shows_menu = std::mem::take(&mut self.has_menu);
                outcome.steps = self.cancel(props);
            }
            _ => return None,
        }
        Some(outcome)
    }

    /// Where one is that may still do anything
    pub fn start(&self) -> Option<(f64, f64)> {
        let finger = self.finger.as_ref()?;
        (finger.state == State::Pressed).then(|| place(&finger.down))
    }

    /// Where one is held that nothing has come of yet, and whether it is still there
    pub fn held(&self) -> Option<((f64, f64), bool)> {
        let finger = self.finger.as_ref().filter(|f| f.state == State::Held);
        let here = finger.map(|f| (place(&f.down), true));
        here.or(self.was_held.map(|at| (at, false)))
    }

    /// Something else knows what it is for.
    pub fn forget(&mut self) {
        self.finger = None;
        self.was_held = None;
        self.has_menu = false;
    }

    fn cancel(&mut self, props: &[Prop]) -> Vec<Step> {
        self.has_menu = false;
        let finger = self.finger.take();
        let selects = finger.is_some_and(|f| f.state == State::Selects);
        let up = || Step::new("pointerup", &keys::cancelled(props), 0, Some(1));
        selects.then(up).into_iter().collect()
    }

    /// The page wants a menu. Returns whether that has to wait until the finger is gone, as it could still select more text.
    pub fn delays(&mut self, request: &Value) -> bool {
        let has = |name: &str| request.get(name).exists();
        let is_thing = ["link_navigation", "navigation", "media"]
            .into_iter()
            .any(has);
        self.waits(!is_thing && !request.get("selected_text").text().trim().is_empty())
    }

    fn waits(&mut self, is_text: bool) -> bool {
        let state = self.finger.as_ref().map(|f| f.state);
        self.has_menu = is_text && state == Some(State::Held);
        self.has_menu
    }

    /// Whether the engine has to hear of a `!scroll`. Where it goes on by itself after fingers, it doesn't need what the
    /// compositor says about that.
    pub fn is_news(&mut self, props: &[Prop], is_elastic: bool) -> bool {
        match get(props, "phase") {
            Some("momentum") if is_elastic && !HAS_MOMENTUM => {
                self.is_ahead = true;
                false
            }
            Some("end") => !std::mem::take(&mut self.is_ahead),
            _ => {
                self.is_ahead = false;
                true
            }
        }
    }
}

/// A press of the left button
pub fn press(props: &[Prop]) -> Vec<Step> {
    ["pointerdown", "pointerup"]
        .map(|kind| Step::new(kind, props, 0, None))
        .into()
}

/// A press of the right button
pub fn right(props: &[Prop]) -> Vec<Step> {
    ["pointerdown", "pointerup"]
        .map(|kind| Step::new(kind, props, 2, Some(1)))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_kit::out::val;

    fn at(x: &'static str, button: &'static str) -> [Prop; 4] {
        [
            val("x", x),
            val("y", "5"),
            val("button", button),
            val("pointer-type", "touch"),
        ]
    }

    /// The kind, the button and where it is, for each step
    fn steps(outcome: Option<Outcome>) -> Vec<String> {
        let steps = outcome.expect("it is a finger").steps;
        let show = |step: &Step| {
            let prop = |name| get(&step.props, name).unwrap_or_default().to_owned();
            format!("{} {} {}", step.kind, prop("button"), prop("x"))
        };
        let steps = steps.iter().map(show);
        steps.map(|s| s.replace("  ", " ")).collect()
    }

    #[test]
    fn a_press_is_told_once_it_is_over() {
        let mut fingers = Fingers::default();
        // A mouse on a computer
        let mouse = [val("x", "5"), val("button", "0")];
        assert!(fingers.follow("pointerdown", &mouse).is_none());
        assert!(fingers.follow("pointermove", &mouse).is_none());
        assert!(fingers.follow("pointerup", &mouse).is_none());

        assert!(steps(fingers.follow("pointerdown", &at("5", "0"))).is_empty());
        assert!(steps(fingers.follow("pointermove", &at("8", "0"))).is_empty());
        let all = steps(fingers.follow("pointerup", &at("8", "0")));
        assert_eq!(all, ["pointerdown 0 5", "pointerup 0 5"]);

        // It scrolls.
        fingers.follow("pointerdown", &at("5", "0"));
        assert!(steps(fingers.follow("pointercancel", &at("5", "0"))).is_empty());
        assert!(fingers.follow("pointerup", &at("5", "0")).is_none());

        // On a phone, a mouse does the same.
        fingers.is_phone = true;
        assert!(steps(fingers.follow("pointerdown", &mouse)).is_empty());
        assert_eq!(steps(fingers.follow("pointerup", &mouse)).len(), 2);
        // It still has a right button.
        let right = [val("x", "5"), val("button", "2")];
        assert!(fingers.follow("pointerdown", &right).is_none());
    }

    #[test]
    fn holding_selects() {
        let mut fingers = Fingers::default();
        fingers.follow("pointerdown", &at("5", "0"));
        let all = steps(fingers.follow("pointerdown", &at("5", "2")));
        assert_eq!(all, ["pointerdown 2 5", "pointerup 2 5"]);
        assert!(steps(fingers.follow("pointerup", &at("5", "2"))).is_empty());
        assert!(fingers.waits(true));
        assert!(steps(fingers.follow("pointermove", &at("9", "0"))).is_empty());
        let more = fingers.follow("pointermove", &at("40", "0"));
        assert!(more.as_ref().is_some_and(|o| o.captures && !o.shows_menu));
        assert_eq!(steps(more), ["pointerdown 0 5", "pointermove 40"]);
        let all = steps(fingers.follow("pointerup", &at("60", "0")));
        assert_eq!(
            all,
            ["pointerup 0 60", "pointerdown 2 60", "pointerup 2 60"]
        );
        // That menu is shown at once.
        assert!(!fingers.waits(true));

        // Without moving, it is shown once the finger is gone.
        fingers.follow("pointerdown", &at("5", "0"));
        fingers.follow("pointerdown", &at("5", "2"));
        assert!(fingers.waits(true));
        let end = fingers.follow("pointerup", &at("5", "0")).unwrap();
        assert!(end.shows_menu && end.steps.is_empty());

        // One for a link doesn't wait.
        fingers.follow("pointerdown", &at("5", "0"));
        fingers.follow("pointerdown", &at("5", "2"));
        assert!(!fingers.waits(false));
        assert!(steps(fingers.follow("pointermove", &at("40", "0"))).is_empty());
        let end = fingers.follow("pointerup", &at("40", "0")).unwrap();
        assert_eq!(end, Outcome::default());
    }

    #[test]
    fn momentum() {
        let mut fingers = Fingers::default();
        let mut hears = |phase: &'static str, is_elastic| {
            let props = [val("phase", phase), val("delta-y", "-5")];
            fingers.is_news(&props, is_elastic)
        };
        assert!(hears("move", true) && hears("end", true));
        assert_eq!(hears("momentum", true), HAS_MOMENTUM);
        assert_eq!(hears("end", true), HAS_MOMENTUM);
        assert!(hears("move", true) && hears("end", true));
        // It stops at the ends, and doesn't know that these were fingers.
        assert!(hears("momentum", false) && hears("end", false));
    }
}

//! Going through everything that isn't a game with a controller, as on consoles: the cross goes to what is next to something, the left
//! stick moves the pointer, the right one scrolls. While someone types, the buttons are for the keyboard on the screen.

use std::time::{Duration, Instant};

use byo_pads::names::{Button, Lettering};
use byo_pads::state::{State, Stick, length};

/// How long a direction is held before it goes on by itself, and how long it takes from then on, which becomes shorter
const FIRST: Duration = Duration::from_millis(380);
const NEXT: [Duration; 2] = [Duration::from_millis(130), Duration::from_millis(55)];
/// After so many, it is as fast as it gets.
const SPEEDS_UP: u32 = 12;
/// How far a stick has to be moved to be a direction, and how far it goes back before it isn't
const ON: f32 = 0.55;
const OFF: f32 = 0.35;
/// Pixels per second if a stick is moved all the way
const SCROLLS: f64 = 1600.0;
const FRAME: Duration = Duration::from_millis(16);
/// The same for the pointer
const MOVES: f64 = 1500.0;
/// How long one can still go on to another app after the last time
const CHOOSES: Duration = Duration::from_millis(900);

#[derive(Debug, Clone, PartialEq)]
pub enum Do {
    /// A key is down, and whether it was already
    Down(Key, bool),
    Up(Key),
    Scroll(f64, f64),
    /// The pointer goes that far.
    Move(f64, f64),
    /// The stick was let go, so the pointer goes to what is close.
    Snap,
    /// Nobody uses the pointer any more.
    Hide,
    /// A button of the mouse is pressed or released.
    Click(&'static str, bool),
    /// To the next or previous app, and then to the one that was chosen, or to none
    Switch(bool),
    Switched,
    Stay,
    /// The home screen of a phone, or all windows
    Home,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Key {
    pub key: &'static str,
    pub code: &'static str,
    pub has_ctrl: bool,
    pub has_shift: bool,
}

const fn key(key: &'static str) -> Key {
    Key {
        key,
        code: key,
        has_ctrl: false,
        has_shift: false,
    }
}

const TAB: Key = Key {
    has_ctrl: true,
    ..key("Tab")
};

/// How buttons are called for whoever gives them something to do: the keyboard, the menu with all apps and the menu bar
const fn named(button: Button) -> Key {
    key(match button {
        Button::West => "GamepadWest",
        Button::North => "GamepadNorth",
        Button::Start => "GamepadStart",
        Button::LeftTrigger => "GamepadLeftTrigger",
        Button::RightTrigger => "GamepadRightTrigger",
        Button::LeftTrigger2 => "GamepadLeftTrigger2",
        _ => "GamepadRightTrigger2",
    })
}

/// What a button does as long as it is held
#[derive(Debug, Clone, Copy, PartialEq)]
enum Held {
    Key(Key),
    Click(&'static str),
    Nothing,
}

impl Held {
    fn end(self) -> Option<Do> {
        match self {
            Self::Key(key) => Some(Do::Up(key)),
            Self::Click(button) => Some(Do::Click(button, false)),
            Self::Nothing => None,
        }
    }
}

/// What is the case besides what is pressed
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Around {
    pub lettering: Lettering,
    /// The button that means yes is the other one.
    pub is_swapped: bool,
    /// Someone goes through the keys of the keyboard on the screen.
    pub types: bool,
    /// The left stick moves the pointer, not the focus.
    pub has_pointer: bool,
}

const WAYS: [&str; 4] = ["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"];

#[derive(Default)]
pub struct Navigation {
    old: State,
    /// Which direction is held, since when it goes on, and how often it has
    way: Option<(&'static str, Instant, u32)>,
    held: Vec<(Button, Held)>,
    /// A button that does something again and again while someone types
    again: Option<(Button, Instant, u32)>,
    scrolls: Stick,
    scrolled_at: Option<Instant>,
    moves: Stick,
    moved_at: Option<Instant>,
    /// The pointer was used last, not the cross, so buttons are those of a mouse.
    points: bool,
    /// Someone goes through the apps until then.
    switches: Option<Instant>,
}

/// When a direction or a button comes again, after it has `count` times
fn pause(count: u32) -> Duration {
    let part = f64::from(count).min(f64::from(SPEEDS_UP)) / f64::from(SPEEDS_UP);
    let [slow, fast] = NEXT.map(|t| t.as_secs_f64());
    Duration::from_secs_f64(slow + (fast - slow) * part)
}

/// The direction that a stick or the cross says most
fn direction([x, y]: Stick, old: Option<&'static str>) -> Option<&'static str> {
    let least = if old.is_some() { OFF } else { ON };
    if length([x, y]) < least {
        return None;
    }
    let [up, down, left, right] = WAYS;
    // It stays what it is near the diagonal.
    let was_across = old.map(|o| o == left || o == right);
    let more = match was_across {
        Some(true) => 1.3,
        Some(false) => 0.77,
        None => 1.0,
    };
    Some(match x.abs() * more > y.abs() {
        true if x > 0.0 => right,
        true => left,
        false if y > 0.0 => up,
        false => down,
    })
}

impl Navigation {
    /// What is done as a controller is held like this now
    pub fn update(&mut self, new: &State, around: Around, now: Instant) -> Vec<Do> {
        let mut all = Vec::new();
        let old = std::mem::replace(&mut self.old, *new);
        // What was pressed is released, also if it would mean something else now.
        self.held.retain(|(button, held)| {
            let is_held = new.is_pressed(*button);
            if !is_held {
                all.extend(held.end());
            }
            is_held
        });
        self.again.take_if(|(b, ..)| !new.is_pressed(*b));
        self.move_or_go(new, around, now, &mut all);
        for button in Button::ALL.iter().copied() {
            if new.is_pressed(button) && !old.is_pressed(button) {
                let held = self.press(button, around, now, &mut all);
                self.held.push((button, held));
            }
        }
        self.scrolls = new.right;
        if length(self.scrolls) < 0.05 {
            self.scrolled_at = None;
        } else if self.scrolled_at.is_none() {
            self.scrolled_at = Some(now);
        }
        all
    }

    fn press(&mut self, button: Button, around: Around, now: Instant, all: &mut Vec<Do>) -> Held {
        let (yes, no) = match (around.lettering.yes_and_no(), around.is_swapped) {
            ((yes, no), false) => (yes, no),
            ((yes, no), true) => (no, yes),
        };
        let mut down = |key: Key| {
            all.push(Do::Down(key, false));
            Held::Key(key)
        };
        // It chooses an app, or none, and nothing else.
        if (button == yes || button == no) && self.switches.take().is_some() {
            all.push(if button == yes {
                Do::Switched
            } else {
                Do::Stay
            });
            return Held::Nothing;
        }
        match button {
            _ if button == no => down(key("Escape")),
            _ if button == yes || button == Button::West && !around.types => {
                let (mouse, other) = match button == yes {
                    true => ("left", "Enter"),
                    false => ("right", "ContextMenu"),
                };
                if !self.points || around.types {
                    return down(key(other));
                }
                all.push(Do::Click(mouse, true));
                Held::Click(mouse)
            }
            Button::Mode | Button::Select => {
                all.push(Do::Home);
                Held::Nothing
            }
            Button::LeftTrigger2 | Button::RightTrigger2 if !around.types => {
                self.switches = Some(now + CHOOSES);
                all.push(Do::Switch(button == Button::RightTrigger2));
                Held::Nothing
            }
            Button::LeftTrigger | Button::RightTrigger if !around.types => down(Key {
                has_shift: button == Button::LeftTrigger,
                ..TAB
            }),
            Button::West | Button::LeftTrigger | Button::RightTrigger => {
                self.again = Some((button, now + FIRST, 0));
                down(named(button))
            }
            Button::North | Button::Start | Button::LeftTrigger2 | Button::RightTrigger2 => {
                down(named(button))
            }
            _ => Held::Nothing,
        }
    }

    /// What the cross and the left stick do
    fn move_or_go(&mut self, new: &State, around: Around, now: Instant, all: &mut Vec<Do>) {
        let has_pointer = around.has_pointer && !around.types;
        let held = self.way.map(|(way, ..)| way);
        let cross = new.dpad();
        let way = match length(cross) > 0.5 {
            true => direction(cross, held),
            false if has_pointer => None,
            false => direction(new.left, held),
        };
        if way.is_some() && std::mem::take(&mut self.points) {
            all.push(Do::Hide);
        }
        if way != held {
            all.extend(held.map(|way| Do::Up(key(way))));
            all.extend(way.map(|way| Do::Down(key(way), false)));
            self.way = way.map(|way| (way, now + FIRST, 0));
        }
        self.moves = if has_pointer { new.left } else { [0.0; 2] };
        if length(self.moves) >= 0.05 {
            self.points = true;
            self.moved_at.get_or_insert(now);
        } else if self.moved_at.take().is_some() && has_pointer {
            // What is dragged stays where it is.
            let drags = self.held.iter().any(|(_, h)| matches!(h, Held::Click(_)));
            all.extend((!drags).then_some(Do::Snap));
        }
        if around.types {
            self.points = false;
        }
    }

    /// Something else is in front now, so nothing is held any more.
    pub fn leave(&mut self) -> Vec<Do> {
        let way = self.way.take().map(|(way, ..)| key(way));
        let held = self.held.drain(..).filter_map(|(_, held)| held.end());
        let switched = self.switches.take().map(|_| Do::Stay);
        let hides = std::mem::take(&mut self.points).then_some(Do::Hide);
        (self.scrolled_at, self.moved_at, self.again) = (None, None, None);
        let keys = held.chain(way.map(Do::Up));
        keys.chain(switched).chain(hides).collect()
    }

    /// Whoever holds something while this begins doesn't mean it.
    pub fn begin(&mut self, state: &State) {
        self.old = *state;
    }

    pub fn next(&self) -> Option<Instant> {
        let frames = [self.scrolled_at, self.moved_at].map(|at| Some(at? + FRAME));
        let way = self.way.map(|(_, at, _)| at);
        let again = self.again.map(|(_, at, _)| at);
        let all = frames.into_iter().chain([way, again, self.switches]);
        all.flatten().min()
    }

    /// What goes on while something is held, and how fast it scrolls and the pointer moves
    pub fn wait(&mut self, (scrolls, moves): (f64, f64), now: Instant) -> Vec<Do> {
        let mut all = Vec::new();
        if let Some((way, at, count)) = &mut self.way
            && *at <= now
        {
            all.push(Do::Down(key(way), true));
            *count += 1;
            *at = now + pause(*count);
        }
        if let Some((button, at, count)) = &mut self.again
            && *at <= now
        {
            all.push(Do::Down(named(*button), true));
            *count += 1;
            *at = now + pause(*count);
        }
        if self.switches.is_some_and(|at| at <= now) {
            let triggers = [Button::LeftTrigger2, Button::RightTrigger2];
            let is_held = triggers.iter().any(|b| self.old.is_pressed(*b));
            self.switches = is_held.then(|| now + CHOOSES);
            all.extend((!is_held).then_some(Do::Switched));
        }
        if let Some(last) = self.moved_at
            && now >= last + FRAME
        {
            let time = (now - last).as_secs_f64().min(0.1);
            let [x, y] = self.moves.map(f64::from);
            // A bit of it is for small things, and all of it gets across the screen.
            let far = x.hypot(y).powf(1.4) * MOVES * moves * time;
            all.push(Do::Move(x * far, -y * far));
            self.moved_at = Some(now);
        }
        if let Some(last) = self.scrolled_at
            && now >= last + FRAME
        {
            let time = (now - last).as_secs_f64().min(0.1);
            // Slower in the middle, so one can also read while it scrolls.
            let [x, y] = self.scrolls.map(f64::from);
            let far = x.hypot(y) * SCROLLS * scrolls * time;
            all.push(Do::Scroll(x * far, -y * far));
            self.scrolled_at = Some(now);
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(all: &[Button]) -> State {
        let mut state = State::default();
        all.iter().for_each(|b| state.set(*b, 1.0));
        state
    }

    fn around(lettering: Lettering) -> Around {
        Around {
            lettering,
            is_swapped: false,
            types: false,
            has_pointer: false,
        }
    }

    #[test]
    fn a_direction_goes_on() {
        let (mut nav, now) = (Navigation::default(), Instant::now());
        let lettering = around(Lettering::Generic);
        let down = nav.update(&held(&[Button::DPadDown]), lettering, now);
        assert_eq!(down, [Do::Down(key("ArrowDown"), false)]);
        assert_eq!(nav.next(), Some(now + FIRST));
        assert!(nav.wait((1.0, 1.0), now).is_empty());
        let more = nav.wait((1.0, 1.0), now + FIRST);
        assert_eq!(more, [Do::Down(key("ArrowDown"), true)]);
        let up = nav.update(&State::default(), lettering, now + FIRST);
        assert_eq!(up, [Do::Up(key("ArrowDown"))]);
        assert_eq!(nav.next(), None);
    }

    #[test]
    fn yes_is_somewhere_else_on_some() {
        let now = Instant::now();
        let press = |lettering, is_swapped| {
            let mut nav = Navigation::default();
            nav.update(
                &held(&[Button::South]),
                Around {
                    is_swapped,
                    ..around(lettering)
                },
                now,
            )
        };
        let (yes, no) = (key("Enter"), key("Escape"));
        assert_eq!(press(Lettering::Redmond, false), [Do::Down(yes, false)]);
        assert_eq!(press(Lettering::Kyoto, false), [Do::Down(no, false)]);
        assert_eq!(press(Lettering::Kyoto, true), [Do::Down(yes, false)]);
    }

    #[test]
    fn a_stick_near_the_diagonal() {
        assert_eq!(direction([0.4, 0.0], None), None);
        assert_eq!(
            direction([0.4, 0.0], Some("ArrowRight")),
            Some("ArrowRight")
        );
        assert_eq!(direction([0.68, 0.7], None), Some("ArrowUp"));
        assert_eq!(
            direction([0.68, 0.7], Some("ArrowRight")),
            Some("ArrowRight")
        );
    }

    #[test]
    fn scrolling() {
        let (mut nav, now) = (Navigation::default(), Instant::now());
        let state = State {
            right: [0.0, -1.0],
            ..State::default()
        };
        nav.update(&state, around(Lettering::Generic), now);
        let all = nav.wait((1.0, 1.0), now + Duration::from_millis(20));
        assert!(matches!(all[..], [Do::Scroll(x, y)] if x == 0.0 && (y - 32.0).abs() < 0.1));
    }

    #[test]
    fn what_is_held_is_released() {
        let (mut nav, now) = (Navigation::default(), Instant::now());
        nav.update(
            &held(&[Button::South, Button::DPadUp]),
            around(Lettering::Redmond),
            now,
        );
        assert_eq!(nav.leave(), [Do::Up(key("Enter")), Do::Up(key("ArrowUp"))]);
        nav.begin(&held(&[Button::South]));
        let all = nav.update(&held(&[Button::South]), around(Lettering::Redmond), now);
        assert!(all.is_empty());
    }

    #[test]
    fn the_left_stick_is_a_mouse() {
        let (mut nav, now) = (Navigation::default(), Instant::now());
        let has_pointer = Around {
            has_pointer: true,
            ..around(Lettering::Redmond)
        };
        let moved = State {
            left: [1.0, 0.0],
            ..State::default()
        };
        assert!(nav.update(&moved, has_pointer, now).is_empty());
        let all = nav.wait((1.0, 1.0), now + Duration::from_millis(20));
        assert!(matches!(all[..], [Do::Move(x, _)] if (x - 30.0).abs() < 0.1));
        let all = nav.update(&State::default(), has_pointer, now);
        assert_eq!(all, [Do::Snap]);
        let all = nav.update(&held(&[Button::South]), has_pointer, now);
        assert_eq!(all, [Do::Click("left", true)]);
        // The cross is about the focus again.
        let all = nav.update(&held(&[Button::DPadUp]), has_pointer, now);
        let up = Do::Down(key("ArrowUp"), false);
        assert_eq!(all, [Do::Click("left", false), Do::Hide, up]);
        let all = nav.update(&held(&[Button::South]), has_pointer, now);
        assert!(all.contains(&Do::Down(key("Enter"), false)));
    }

    #[test]
    fn typing() {
        let (mut nav, now) = (Navigation::default(), Instant::now());
        let types = Around {
            types: true,
            has_pointer: true,
            ..around(Lettering::Redmond)
        };
        let all = nav.update(&held(&[Button::West]), types, now);
        assert_eq!(all, [Do::Down(key("GamepadWest"), false)]);
        let all = nav.wait((1.0, 1.0), now + FIRST);
        assert_eq!(all, [Do::Down(key("GamepadWest"), true)]);
        let moved = State {
            left: [1.0, 0.0],
            ..State::default()
        };
        let all = nav.update(&moved, types, now);
        assert!(all.contains(&Do::Down(key("ArrowRight"), false)));
    }

    #[test]
    fn going_through_apps() {
        let (mut nav, now) = (Navigation::default(), Instant::now());
        let usual = around(Lettering::Redmond);
        let all = nav.update(&held(&[Button::RightTrigger2]), usual, now);
        assert_eq!(all, [Do::Switch(true)]);
        nav.update(&State::default(), usual, now);
        assert_eq!(nav.wait((1.0, 1.0), now + CHOOSES), [Do::Switched]);
        nav.update(&held(&[Button::LeftTrigger2]), usual, now);
        let all = nav.update(&held(&[Button::South]), usual, now);
        assert_eq!(all, [Do::Switched]);
        assert_eq!(nav.next(), None);
    }
}

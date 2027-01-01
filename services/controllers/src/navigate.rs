//! Going through everything that isn't a game with a controller, as on consoles: the cross and the left stick go to what is next to
//! something, the right one scrolls.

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

#[derive(Debug, Clone, PartialEq)]
pub enum Do {
    /// A key is down, and whether it was already
    Down(Key, bool),
    Up(Key),
    Scroll(f64, f64),
    /// The menus of the app
    Menu,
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

const WAYS: [&str; 4] = ["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"];

#[derive(Default)]
pub struct Navigation {
    old: State,
    /// Which direction is held, since when it goes on, and how often it has
    way: Option<(&'static str, Instant, u32)>,
    held: Vec<(Button, Key)>,
    scrolls: Stick,
    scrolled_at: Option<Instant>,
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
    pub fn update(
        &mut self,
        new: &State,
        lettering: Lettering,
        is_swapped: bool,
        now: Instant,
    ) -> Vec<Do> {
        let mut all = Vec::new();
        let old = std::mem::replace(&mut self.old, *new);
        let (yes, no) = match (lettering.yes_and_no(), is_swapped) {
            ((yes, no), false) => (yes, no),
            ((yes, no), true) => (no, yes),
        };
        let back = Key {
            has_shift: true,
            ..TAB
        };
        let keys = [
            (yes, key("Enter")),
            (no, key("Escape")),
            (Button::West, key("ContextMenu")),
            (Button::LeftTrigger, back),
            (Button::RightTrigger, TAB),
            (Button::LeftTrigger2, key("PageUp")),
            (Button::RightTrigger2, key("PageDown")),
        ];
        // What was pressed is released, also if it would mean something else now.
        self.held.retain(|(button, key)| {
            let is_held = new.is_pressed(*button);
            if !is_held {
                all.push(Do::Up(*key));
            }
            is_held
        });
        let is_new = |b: Button| new.is_pressed(b) && !old.is_pressed(b);
        for (button, key) in keys.into_iter().filter(|(b, _)| is_new(*b)) {
            self.held.push((button, key));
            all.push(Do::Down(key, false));
        }
        if is_new(Button::Start) {
            all.push(Do::Menu);
        }
        if is_new(Button::Mode) || is_new(Button::Select) {
            all.push(Do::Home);
        }
        let held = self.way.map(|(way, ..)| way);
        let cross = new.dpad();
        let way = match length(cross) > 0.5 {
            true => direction(cross, held),
            false => direction(new.left, held),
        };
        if way != held {
            all.extend(held.map(|way| Do::Up(key(way))));
            all.extend(way.map(|way| Do::Down(key(way), false)));
            self.way = way.map(|way| (way, now + FIRST, 0));
        }
        self.scrolls = new.right;
        if length(self.scrolls) < 0.05 {
            self.scrolled_at = None;
        } else if self.scrolled_at.is_none() {
            self.scrolled_at = Some(now);
        }
        all
    }

    /// Something else is in front now, so nothing is held any more.
    pub fn leave(&mut self) -> Vec<Do> {
        let way = self.way.take().map(|(way, ..)| key(way));
        let held = self.held.drain(..).map(|(_, key)| key);
        self.scrolled_at = None;
        held.chain(way).map(Do::Up).collect()
    }

    /// Whoever holds something while this begins doesn't mean it.
    pub fn begin(&mut self, state: &State) {
        self.old = *state;
    }

    pub fn next(&self) -> Option<Instant> {
        let scroll = self.scrolled_at.map(|at| at + FRAME);
        self.way
            .map(|(_, at, _)| at)
            .into_iter()
            .chain(scroll)
            .min()
    }

    /// What goes on while something is held
    pub fn wait(&mut self, speed: f64, now: Instant) -> Vec<Do> {
        let mut all = Vec::new();
        if let Some((way, at, count)) = &mut self.way
            && *at <= now
        {
            all.push(Do::Down(key(way), true));
            *count += 1;
            let part = f64::from(*count).min(f64::from(SPEEDS_UP)) / f64::from(SPEEDS_UP);
            let [slow, fast] = NEXT.map(|t| t.as_secs_f64());
            *at = now + Duration::from_secs_f64(slow + (fast - slow) * part);
        }
        if let Some(last) = self.scrolled_at
            && now >= last + FRAME
        {
            let time = (now - last).as_secs_f64().min(0.1);
            // Slower in the middle, so one can also read while it scrolls.
            let [x, y] = self.scrolls.map(f64::from);
            let far = x.hypot(y) * SCROLLS * speed * time;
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

    #[test]
    fn a_direction_goes_on() {
        let (mut nav, now) = (Navigation::default(), Instant::now());
        let lettering = Lettering::Generic;
        let down = nav.update(&held(&[Button::DPadDown]), lettering, false, now);
        assert_eq!(down, [Do::Down(key("ArrowDown"), false)]);
        assert_eq!(nav.next(), Some(now + FIRST));
        assert!(nav.wait(1.0, now).is_empty());
        let more = nav.wait(1.0, now + FIRST);
        assert_eq!(more, [Do::Down(key("ArrowDown"), true)]);
        let up = nav.update(&State::default(), lettering, false, now + FIRST);
        assert_eq!(up, [Do::Up(key("ArrowDown"))]);
        assert_eq!(nav.next(), None);
    }

    #[test]
    fn yes_is_somewhere_else_on_some() {
        let now = Instant::now();
        let press = |lettering, is_swapped| {
            let mut nav = Navigation::default();
            nav.update(&held(&[Button::South]), lettering, is_swapped, now)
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
        nav.update(&state, Lettering::Generic, false, now);
        let all = nav.wait(1.0, now + Duration::from_millis(20));
        assert!(matches!(all[..], [Do::Scroll(x, y)] if x == 0.0 && (y - 32.0).abs() < 0.1));
    }

    #[test]
    fn what_is_held_is_released() {
        let (mut nav, now) = (Navigation::default(), Instant::now());
        nav.update(
            &held(&[Button::South, Button::DPadUp]),
            Lettering::Redmond,
            false,
            now,
        );
        assert_eq!(nav.leave(), [Do::Up(key("Enter")), Do::Up(key("ArrowUp"))]);
        nav.begin(&held(&[Button::South]));
        let all = nav.update(&held(&[Button::South]), Lettering::Redmond, false, now);
        assert!(all.is_empty());
    }
}

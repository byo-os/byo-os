//! Screens that are turned, such as a phone that someone holds sideways. See “Orientation” in `SCREENS.md`.
//!
//! The display itself stays as it is, and so does what is on the [`Plane`](super::Plane), where the screen only has another
//! size. Its part of the plane is turned when it is put into the window, and what fingers do is turned back. So nothing else
//! has to know about this.
//!
//! When it changes, the last picture stays until programs have laid themselves out again. Then it turns inside of the
//! display, gets the new shape on the way, and fades into the new one. `turn.wgsl` draws that.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::window::RequestRedraw;
use byo::FromProps;
use byo::screens::{Place, orientation, orientation_of, quarters};

use crate::io::ByoBatch;
use crate::locked::Locked;
use crate::render::skip::NeedsFrame;
use crate::style::theme;

/// So many updates after everything has begun to be drawn into a picture, there is one.
const PREPARES: u8 = 4;
/// If nothing has come for that long, programs are done.
const QUIET: Duration = Duration::from_millis(60);
/// Those that draw something all the time never are.
const LONGEST: Duration = Duration::from_millis(350);
const TURNS: Duration = Duration::from_millis(350);
/// If things shouldn't move, it only fades.
const FADES: Duration = Duration::from_millis(200);

/// Where up is (`orientation-sensor`), or how something wants a screen to be (`screen-orientation`)
#[derive(Component, Debug, Default, Clone, FromProps)]
pub struct OrientationProps {
    /// Which one. Without it, the main one is meant.
    pub screen: Option<String>,
    /// `landscape` or `portrait`
    pub to: Option<String>,
    /// The side of the device that is up: `top`, `right`, `bottom` or `left`
    pub up: Option<String>,
}

impl OrientationProps {
    /// What a sensor says: by how many quarters what one sees has to be turned
    pub fn side(&self) -> Option<u8> {
        let sides = ["top", "right", "bottom", "left"];
        let at = sides.iter().position(|s| self.up.as_deref() == Some(s))?;
        Some(at as u8)
    }
}

/// All that decides how a screen is turned
#[derive(Clone, Copy, Debug, Default)]
pub struct Wants<'a> {
    pub is_phone: bool,
    /// What people have chosen
    pub chosen: Option<&'a str>,
    /// What the app in front wants
    pub asked: Option<&'a str>,
    /// Whether there is a sensor, and what it says
    pub sensor: Option<Option<u8>>,
}

impl Wants<'_> {
    /// By how many quarters to turn a display that was built wide or high, and is turned by `now`
    fn quarters(&self, is_wide: bool, now: u8) -> u8 {
        let is_sideways = |n: u8| (n % 2 == 1) != is_wide;
        let sensor = self.sensor.filter(|_| self.is_phone);
        // Nobody wants that by accident.
        let side = sensor.flatten();
        let side = side.filter(|n| orientation_of(*n, is_wide) != "upside-down");
        let chosen = self.chosen.and_then(orientation);
        let asked = self.asked.and_then(orientation).filter(|_| self.is_phone);
        let exact = |name: &str| quarters(name, is_wide);
        // A certain one that was chosen also is what an app wants, if it fits.
        let fits = |name: &&str| {
            let is_fit = exact(name).map(is_sideways) == Some(asked == Some("landscape"));
            asked.is_none() || is_fit
        };
        match chosen.filter(fits).or(asked) {
            Some("landscape") => {
                let all = [side, Some(now), exact("landscape-left")];
                let mut all = all.into_iter().flatten();
                all.find(|n| is_sideways(*n)).unwrap_or(now)
            }
            Some(name) => exact(name).unwrap_or(now),
            None if sensor.is_some() => side.unwrap_or(now),
            None => 0,
        }
    }
}

/// What a screen looked like before
#[derive(Clone, Debug, PartialEq)]
pub struct Old {
    pub image: Handle<Image>,
    /// Where it is in there, in its pixels
    pub rect: Rect,
    /// By how many quarters it was turned
    pub turn: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    /// There has to be a picture first.
    Prepares(u8),
    /// Programs lay themselves out again.
    Waits {
        since: Instant,
        last: Instant,
    },
    Goes(Instant),
}

struct Turn {
    now: u8,
    /// How it was built
    is_wide: bool,
    phase: Option<Phase>,
    old: Option<Old>,
}

/// How to put a screen into its window
#[derive(Clone, Debug, PartialEq)]
pub struct Turned {
    pub turn: u8,
    pub going: Option<Going>,
}

/// It is on its way there.
#[derive(Clone, Debug, PartialEq)]
pub struct Going {
    pub old: Old,
    /// How far it is, from 0 to 1
    pub part: f32,
    /// It only fades.
    pub is_calm: bool,
}

/// What to do now
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Next {
    /// By how many quarters what is in the window is turned
    pub turn: u8,
    /// The same for the device, which is something else only if windows are turned
    pub held: u8,
    /// Only if it isn't as it was built
    pub orientation: Option<&'static str>,
    /// The old picture has to stay as it is, so there has to be another one.
    pub is_new: bool,
    /// The window should be as high as it was wide.
    pub turns_window: bool,
}

/// How screens are turned, by their IDs
#[derive(Resource, Default)]
pub struct Turns {
    screens: HashMap<String, Turn>,
    /// Turn the windows on another desktop, and not what is in them
    turns_windows: bool,
    was_locked: bool,
}

impl Turns {
    /// As if the windows themselves were what someone has in their hands
    pub fn of_windows() -> Self {
        Self {
            turns_windows: true,
            ..default()
        }
    }

    /// See how a screen of this size should be now. `old` is what it looks like, if there is a picture of it.
    pub fn next(&mut self, id: &str, size: UVec2, wants: &Wants, old: Option<Old>) -> Next {
        let is_wide = size.x > size.y;
        let is_first = !self.screens.contains_key(id);
        let turn = self.screens.entry(id.to_owned()).or_insert(Turn {
            now: 0,
            is_wide,
            phase: None,
            old: None,
        });
        let turns_windows = self.turns_windows;
        if !turns_windows {
            turn.is_wide = is_wide;
        }
        let before = turn.now;
        let wanted = wants.quarters(turn.is_wide, before);
        let mut is_new = false;
        if is_first || turns_windows {
            turn.now = wanted;
        } else {
            match turn.phase {
                None if wanted != before => {
                    let updates = if old.is_some() { 1 } else { PREPARES };
                    turn.phase = Some(Phase::Prepares(updates));
                }
                Some(Phase::Prepares(0)) => {
                    let now = Instant::now();
                    turn.old = old.filter(|_| wanted != before);
                    turn.phase = turn.old.as_ref().map(|_| Phase::Waits {
                        since: now,
                        last: now,
                    });
                    is_new = turn.old.is_some();
                    turn.now = wanted;
                }
                _ => {}
            }
        }
        Next {
            turn: if turns_windows { 0 } else { turn.now },
            held: turn.now,
            orientation: (turn.now != 0).then(|| orientation_of(turn.now, turn.is_wide)),
            is_new,
            turns_window: turns_windows && (before + turn.now) % 2 == 1,
        }
    }

    /// Forget those that are gone.
    pub fn keep(&mut self, is_there: impl Fn(&str) -> bool) {
        self.screens.retain(|id, _| is_there(id));
    }

    /// Whether everything has to be drawn into a picture first
    pub fn needs_picture(&self) -> bool {
        let is_turned = |t: &Turn| t.now != 0 && !self.turns_windows;
        let mut all = self.screens.values();
        all.any(|t| t.phase.is_some() || is_turned(t))
    }

    /// How to draw a screen, if that isn't as always
    pub fn shown(&self, id: &str) -> Option<Turned> {
        let turn = self.screens.get(id).filter(|_| !self.turns_windows)?;
        let is_calm = theme::current().has_reduced_motion;
        let part = match turn.phase {
            Some(Phase::Goes(since)) => {
                let takes = if is_calm { FADES } else { TURNS };
                let part = since.elapsed().as_secs_f32() / takes.as_secs_f32();
                let part = part.clamp(0.0, 1.0);
                part * part * (3.0 - 2.0 * part)
            }
            _ => 0.0,
        };
        let going = turn.old.clone().map(|old| Going { old, part, is_calm });
        (turn.now != 0 || going.is_some()).then_some(Turned {
            turn: turn.now,
            going,
        })
    }

    /// Time goes on. Says whether something is on its way. `is_busy` if a program has said something just now.
    fn step(&mut self, now: Instant, is_busy: bool, is_calm: bool) -> bool {
        let mut is_going = false;
        for turn in self.screens.values_mut() {
            let Some(phase) = &mut turn.phase else {
                continue;
            };
            is_going = true;
            match phase {
                Phase::Prepares(updates) => *updates = updates.saturating_sub(1),
                Phase::Waits { since, last } => {
                    if is_busy {
                        *last = now;
                    }
                    if now - *last >= QUIET || now - *since >= LONGEST {
                        *phase = Phase::Goes(now);
                    }
                }
                Phase::Goes(since) => {
                    let takes = if is_calm { FADES } else { TURNS };
                    if now - *since >= takes {
                        turn.phase = None;
                        turn.old = None;
                    }
                }
            }
        }
        is_going
    }
}

/// PostUpdate system: go on with what is turning.
pub fn step(
    mut turns: ResMut<Turns>,
    locked: Option<Res<Locked>>,
    batches: Option<Res<Messages<ByoBatch>>>,
    needs_frame: Option<Res<NeedsFrame>>,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    let is_locked = locked.is_some();
    let was_locked = std::mem::replace(&mut turns.was_locked, is_locked);
    if is_locked && !was_locked {
        // What there was before isn't for everyone.
        for turn in turns.screens.values_mut() {
            turn.phase = None;
            turn.old = None;
        }
    }
    let is_busy = batches.is_some_and(|b| b.iter_current_update_messages().next().is_some());
    let is_calm = theme::current().has_reduced_motion;
    if turns.step(Instant::now(), is_busy, is_calm) || is_locked != was_locked {
        // Also once it is there, so that nothing of the old picture stays
        if let Some(needs_frame) = needs_frame {
            needs_frame.set();
        }
        redraw.write(RequestRedraw);
    }
}

/// The size of something that is turned by so many quarters
pub fn turned_size(size: Vec2, turn: u8) -> Vec2 {
    match turn % 2 {
        0 => size,
        _ => size.yx(),
    }
}

/// From a place on a display of this size to what it shows there
pub fn to_content(at: Vec2, size: Vec2, turn: u8) -> Vec2 {
    match turn % 4 {
        0 => at,
        1 => Vec2::new(at.y, size.x - at.x),
        2 => size - at,
        _ => Vec2::new(size.y - at.y, at.x),
    }
}

/// The same for a way that something has gone
pub fn way_to_content(by: Vec2, turn: u8) -> Vec2 {
    to_content(by, Vec2::ZERO, turn)
}

/// Where a camera is in what is shown, if it is there in the display itself
pub fn turned_place(place: Place, size: Vec2, turn: u8) -> Place {
    if turn % 4 == 0 {
        return place;
    }
    let corner = |x: f64, y: f64| to_content(Vec2::new(x as f32, y as f32), size, turn);
    let (a, b) = (
        corner(place.x, place.y),
        corner(place.right(), place.bottom()),
    );
    let (min, size) = (a.min(b), (a - b).abs());
    let [x, y, width, height] = [min.x, min.y, size.x, size.y].map(f64::from);
    Place::new(x, y, width, height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_decides() {
        let phone = Wants {
            is_phone: true,
            ..default()
        };
        assert_eq!(phone.quarters(false, 1), 0, "without a sensor");
        let held = |up: Option<u8>| Wants {
            sensor: Some(up),
            ..phone
        };
        assert_eq!(held(Some(1)).quarters(false, 0), 1);
        assert_eq!(held(Some(3)).quarters(false, 0), 3);
        assert_eq!(held(Some(2)).quarters(false, 1), 1, "upside down");
        assert_eq!(held(None).quarters(false, 3), 3, "flat on a table");
        let monitor = Wants {
            is_phone: false,
            asked: Some("portrait"),
            ..held(Some(1))
        };
        assert_eq!(monitor.quarters(true, 0), 0);
        // It is locked.
        let locked = Wants {
            chosen: Some("portrait"),
            ..held(Some(1))
        };
        assert_eq!(locked.quarters(false, 1), 0);
        let upside = Wants {
            chosen: Some("upside-down"),
            ..phone
        };
        assert_eq!(upside.quarters(false, 0), 2);
        // An app with a video, which is on the side that is up
        let video = Wants {
            asked: Some("landscape"),
            ..locked
        };
        assert_eq!(video.quarters(false, 0), 1);
        let other = Wants {
            sensor: Some(Some(3)),
            ..video
        };
        assert_eq!(other.quarters(false, 0), 3);
        let chosen = Wants {
            chosen: Some("landscape-right"),
            ..video
        };
        assert_eq!(chosen.quarters(false, 0), 3);
        // One that was built wide is right already.
        assert_eq!(
            Wants {
                sensor: None,
                ..video
            }
            .quarters(true, 0),
            0
        );
    }

    #[test]
    fn places() {
        let size = Vec2::new(390.0, 844.0);
        let at = Vec2::new(10.0, 20.0);
        assert_eq!(to_content(at, size, 0), at);
        // The top of the display is at the left of what it shows.
        assert_eq!(to_content(at, size, 1), Vec2::new(20.0, 380.0));
        assert_eq!(to_content(at, size, 2), Vec2::new(380.0, 824.0));
        assert_eq!(to_content(at, size, 3), Vec2::new(824.0, 10.0));
        assert_eq!(way_to_content(at, 1), Vec2::new(20.0, -10.0));
        let camera = Place::new(130.0, 0.0, 130.0, 40.0);
        let left = turned_place(camera, size, 1);
        assert_eq!(left, Place::new(0.0, 130.0, 40.0, 130.0));
        let right = turned_place(camera, size, 3);
        assert_eq!(right, Place::new(804.0, 130.0, 40.0, 130.0));
        assert_eq!(turned_place(camera, size, 0), camera);
    }

    #[test]
    fn one_step_after_the_other() {
        let size = UVec2::new(390, 844);
        let old = || {
            Some(Old {
                image: Handle::default(),
                rect: Rect::new(0.0, 0.0, 390.0, 844.0),
                turn: 0,
            })
        };
        let to = |name: &'static str| Wants {
            is_phone: true,
            chosen: Some(name),
            ..default()
        };
        let mut turns = Turns::default();
        // It was that way when we came.
        assert_eq!(turns.next("a", size, &to("landscape-right"), None).turn, 3);
        assert!(turns.needs_picture());
        turns.keep(|_| false);

        assert_eq!(turns.next("a", size, &to("portrait"), None).turn, 0);
        assert!(!turns.needs_picture() && turns.shown("a").is_none());
        let start = Instant::now();
        assert_eq!(turns.next("a", size, &to("landscape"), None).turn, 0);
        assert!(turns.needs_picture());
        for _ in 0..PREPARES {
            assert!(turns.step(start, false, false));
        }
        let next = turns.next("a", size, &to("landscape"), old());
        assert_eq!((next.turn, next.is_new), (1, true));
        assert_eq!(next.orientation, Some("landscape-left"));
        // Whoever changes their mind has to wait.
        let next = turns.next("a", size, &to("portrait"), old());
        assert_eq!((next.turn, next.is_new), (1, false));
        let shown = turns.shown("a").unwrap();
        assert_eq!((shown.turn, shown.going.unwrap().part), (1, 0.0));
        turns.step(start + LONGEST * 2, true, false);
        assert!(matches!(turns.screens["a"].phase, Some(Phase::Goes(_))));
        turns.step(start + LONGEST * 2 + TURNS, true, false);
        assert_eq!(turns.shown("a").unwrap().going, None);
        assert!(!turns.step(start + LONGEST * 3, false, false));
    }

    #[test]
    fn a_window_that_is_turned() {
        let mut turns = Turns::of_windows();
        let to = |name: &'static str| Wants {
            chosen: Some(name),
            ..default()
        };
        let high = UVec2::new(390, 844);
        turns.next("a", high, &to("portrait"), None);
        let next = turns.next("a", high, &to("landscape"), None);
        assert_eq!((next.turn, next.turns_window), (0, true));
        assert_eq!(next.orientation, Some("landscape-left"));
        // The window has done it.
        let next = turns.next("a", high.yx(), &to("landscape"), None);
        assert!(!next.turns_window && !turns.needs_picture());
        let next = turns.next("a", high.yx(), &to("portrait"), None);
        assert!(next.turns_window && next.orientation.is_none());
    }
}

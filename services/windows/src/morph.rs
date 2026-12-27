//! Windows that get larger or smaller at once, such as when they are maximized. The app has to draw
//! the new size first, which takes as long as it takes. Until then, the window stays what it was.
//!
//! Then the compositor moves the edges of the frame to where they belong, with springs, and lays out what is
//! in it again for every step, as the content is always as large as its frame. If there is another place
//! before that is over, it goes on from where it is, with the speed that it has.
//!
//! A window that someone drags out of the place that it filled is moved by the pointer meanwhile, so only its size
//! goes on by itself. How far away it was from where the pointer has it is a transform, which goes to nothing
//! in the same time.
//!
//! That doesn't work for pictures that other programs draw, such as those of Wayland. What is new starts as
//! large as the old one was, stretched, and grows to its own size. Only transforms change then.

use std::io;
use std::time::{Duration, Instant};

use byo_kit::motion::{FIRM, Spring};

use crate::Daemon;
use crate::views::{FRAME, MOVES, Shift};
use crate::window::{Area, Mode, Point, Size, Window};

/// How long apps get to draw a new size
const WAITS: Duration = Duration::from_millis(250);
/// How long springs may go on after that, while one hardly sees it any more
const SETTLES: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Morph {
    /// The app hasn't drawn it yet, and what there is has this size.
    Waits {
        from: Area,
        drawn: Size,
        until: Instant,
    },
    /// It has, and this picture has to be on the screen once, where the old one was.
    Starts { from: Area, until: Instant },
    /// It is on its way.
    Moves { from: Area, since: Instant },
    /// It is there, but for a part of a pixel or so.
    Settles { until: Instant },
}

impl Morph {
    pub fn next(&self) -> Instant {
        match self {
            Self::Waits { until, .. } | Self::Starts { until, .. } | Self::Settles { until } => {
                *until
            }
            Self::Moves { since, .. } => *since + MOVES,
        }
    }

    /// What comes after this, once its time is over. With `starts`, there is something that has to be on the
    /// screen once first.
    fn after(self, now: Instant, is_picture: bool, starts: bool) -> Option<Self> {
        match self {
            _ if self.next() > now => Some(self),
            Self::Waits { from, .. } => Some(Self::starts(from, now, starts)),
            Self::Starts { from, .. } => Some(Self::Moves { from, since: now }),
            Self::Moves { .. } if !is_picture => Some(Self::Settles {
                until: now + SETTLES,
            }),
            Self::Moves { .. } | Self::Settles { .. } => None,
        }
    }

    /// The new size is drawn. Only what a transform moves has to be where it was first.
    fn starts(from: Area, now: Instant, starts: bool) -> Self {
        match starts {
            true => Self::Starts {
                from,
                until: now + FRAME,
            },
            false => Self::Moves { from, since: now },
        }
    }
}

impl Window {
    /// A transform moves it, and not only its edges.
    fn is_transformed(&self) -> bool {
        self.is_picture || self.is_torn
    }

    /// A pointer has moved it. Where it comes from goes along.
    pub fn drag_to(&mut self, at: Point) {
        let by = (at.x - self.at.x, at.y - self.at.y);
        self.at = at;
        if let Some(
            Morph::Waits { from, .. } | Morph::Starts { from, .. } | Morph::Moves { from, .. },
        ) = &mut self.morph
            && self.is_torn
        {
            (from.at.x, from.at.y) = (from.at.x + by.0, from.at.y + by.1);
        }
    }

    /// The edges of its frame go where they belong by themselves.
    pub fn glides(&self) -> bool {
        self.morph.is_some() && !self.is_picture
    }

    /// Where its frame is drawn, which is still the old place until the app has drawn the new size. The
    /// frame may be on its way there.
    pub fn drawn_at(&self) -> Point {
        match self.morph {
            Some(Morph::Waits { .. }) if !self.is_transformed() => self.shown_at,
            _ => self.at,
        }
    }

    /// `transition` with these properties, too, if a window with its sheets gets somewhere else
    pub fn gliding(&self, transition: &str, properties: &[&str]) -> String {
        let mut all = transition.to_owned();
        if self.is_torn {
            // The rest follows the pointer. A `physics-spring` can't wait until that was on the screen.
            let (Spring { stiffness, damping }, delay) = (FIRM, FRAME.as_millis());
            for name in properties
                .iter()
                .filter(|p| ["width", "height"].contains(p))
            {
                all += &format!(", {name} spring({stiffness},{damping}) {delay}ms");
            }
        } else if self.glides() || self.follows {
            for name in properties {
                all += &format!(", {name} {}", FIRM.name());
            }
        }
        all
    }
}

/// Between two places: `part` is 0 at the first, and 1 at the second.
fn between(a: Area, b: Area, part: f64) -> Area {
    let mix = |a: f64, b: f64| a + (b - a) * part;
    let (from, to) = (a.center(), b.center());
    let size = Size {
        w: mix(a.size.w, b.size.w),
        h: mix(a.size.h, b.size.h),
    };
    Area {
        at: Point {
            x: mix(from.x, to.x) - size.w / 2.0,
            y: mix(from.y, to.y) - size.h / 2.0,
        },
        size,
    }
}

impl Daemon {
    /// Where one sees a window now, also if it is on its way
    pub fn seen(&self, id: &str, now: Instant) -> Area {
        let window = &self.windows[id];
        match window.morph {
            Some(Morph::Waits { from, .. } | Morph::Starts { from, .. }) => from,
            Some(Morph::Moves { from, since }) => {
                let left = FIRM.after(1.0, 0.0, now.saturating_duration_since(since));
                between(window.frame(), from, left)
            }
            Some(Morph::Settles { .. }) | None => window.shift.of(window.frame()),
        }
    }

    /// A window has a new place and will have a new size. `from` is where one has seen it, and
    /// `drawn` how large it was. This has to be before anyone is told about the new place.
    pub fn start_morph(&mut self, id: &str, from: Area, drawn: Size) {
        let is_known = self.knows_screen() && from.size.w > 0.0 && from.size.h > 0.0;
        if !is_known || !self.can_morph(id) {
            return;
        }
        let until = Instant::now() + WAITS;
        let morph = Morph::Waits { from, drawn, until };
        self.set_morph(id, morph);
    }

    /// Someone drags a window out of the place that it has filled, to `at`, where it gets its old size.
    pub fn tear_off(&mut self, id: &str, at: Point) {
        let from = self.seen(id, Instant::now());
        let window = self.windows.get_mut(id).expect("it is dragged");
        let drawn = window.frame().size;
        (window.mode, window.at, window.is_torn) = (Mode::Floating, at, true);
        self.start_morph(id, from, drawn);
    }

    /// An app has drawn another size. `from` is where one saw the window before.
    pub fn morph_is_drawn(&mut self, id: &str, from: Area) {
        let is_still = self.look.opening.is_still();
        let Some(window) = self.windows.get_mut(id) else {
            return;
        };
        if is_still && window.morph.take().is_some() {
            // It is there now.
            let shift = self.wanted_shift(id);
            if let Some(window) = self.windows.get_mut(id) {
                window.shift = shift;
            }
            return;
        }
        let window = &self.windows[id];
        if window.morph.is_some() {
            let morph = Morph::starts(from, Instant::now(), window.is_transformed());
            self.set_morph(id, morph);
        }
    }

    fn set_morph(&mut self, id: &str, morph: Morph) {
        if let Some(window) = self.windows.get_mut(id) {
            window.morph = Some(morph);
        }
        let shift = self.wanted_shift(id);
        if let Some(window) = self.windows.get_mut(id) {
            window.shift = shift;
        }
    }

    /// Nothing else moves it.
    pub fn can_morph(&self, id: &str) -> bool {
        let window = &self.windows[id];
        window.is_placed
            && !window.minimized
            && !self.is_dragged(id)
            && self.spaces.is_shown(window.space)
            && self.overview.is_none()
            && self.peek.is_none()
            && self.swipe.is_none()
    }

    /// Someone moves it or an edge of it, and hasn't only pressed something. What gets its size on the way
    /// can do that.
    pub fn is_dragged(&self, id: &str) -> bool {
        if self.windows[id].is_torn {
            return false;
        }
        let mut drags = self.drags.values().filter(|d| d.window == id);
        drags.any(|d| !d.is_pending && d.from.is_some_and(|from| from != d.pointer))
    }

    /// People can't resize it, we draw its frame, and nothing else moves it.
    pub fn can_grow(&self, id: &str) -> bool {
        let window = &self.windows[id];
        !window.resizable
            && !window.is_undecorated()
            && !window.is_dialog
            && !window.is_grabbed
            && window.morph.is_none()
            && self.can_morph(id)
    }

    pub fn morph_shift(&self, id: &str) -> Option<Shift> {
        let window = &self.windows[id];
        let is_floating = window.mode == Mode::Floating;
        let morph = window.morph?;
        if let Morph::Waits { from, .. } | Morph::Starts { from, .. } = morph
            && window.is_torn
            && !window.is_picture
        {
            return Some(Shift {
                x: from.at.x - window.at.x,
                y: from.at.y - window.at.y,
                is_direct: true,
                ..Shift::default()
            });
        }
        if !window.is_picture {
            return Some(Shift {
                is_lifted: !is_floating && !matches!(morph, Morph::Settles { .. }),
                ..Shift::default()
            });
        }
        let (frame, to) = match morph {
            Morph::Waits { from, drawn, .. } => (
                Area {
                    at: window.at,
                    size: drawn,
                },
                from,
            ),
            Morph::Starts { from, .. } => (window.frame(), from),
            // It goes where it is by itself. While it does, one sees what is behind it.
            Morph::Moves { .. } | Morph::Settles { .. } => {
                return Some(Shift {
                    is_lifted: !is_floating,
                    ..Shift::default()
                });
            }
        };
        Some(Shift {
            is_direct: true,
            is_lifted: !is_floating,
            ..Shift::stretched(frame, to)
        })
    }

    pub fn wake_morphs(&mut self, now: Instant) -> io::Result<()> {
        let mut changed = Vec::new();
        let is_still = self.look.opening.is_still();
        for (id, window) in &mut self.windows {
            let (is_picture, starts) = (window.is_picture, window.is_transformed());
            let new = window.morph.and_then(|m| m.after(now, is_picture, starts));
            // Nothing moves in some themes.
            let new = new.filter(|m| !is_still || matches!(m, Morph::Waits { .. }));
            if std::mem::replace(&mut window.morph, new) != new && !window.is_picture {
                changed.push(id.clone());
            }
        }
        // Those that haven't drawn anything in time go to their new place, too.
        changed.iter().try_for_each(|id| self.write_position(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halfway_between_places() {
        let area = |x: f64, y: f64, w: f64, h: f64| Area {
            at: Point { x, y },
            size: Size { w, h },
        };
        let (a, b) = (
            area(0.0, 0.0, 100.0, 100.0),
            area(100.0, 50.0, 300.0, 200.0),
        );
        assert_eq!(between(a, b, 0.0), a);
        assert_eq!(between(a, b, 1.0), b);
        assert_eq!(between(a, b, 0.5), area(50.0, 25.0, 200.0, 150.0));
        // The other way round, with what one sees
        let shift = Shift::stretched(a, b);
        assert_eq!(shift.of(a), b);
    }
}

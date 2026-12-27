//! Windows that get larger or smaller at once, such as when they are maximized. The app has to draw
//! the new size first, which takes as long as it takes. Until then, the window stays what it was.
//! Then what is new starts at that size, stretched, and grows to its own. Only transforms change, so
//! nothing has to be laid out again on the way.

use std::time::{Duration, Instant};

use crate::Daemon;
use crate::motion::FIRM;
use crate::views::{FRAME, MOVES, Shift};
use crate::window::{Area, Mode, Point, Size};

/// How long apps get to draw a new size
const WAITS: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Morph {
    /// The app hasn't drawn it yet, and what there is has this size.
    Waits {
        from: Area,
        drawn: Size,
        until: Instant,
    },
    /// It has, and this has to be on the screen once, where the old one was.
    Starts { from: Area, until: Instant },
    /// It is on its way.
    Moves { from: Area, since: Instant },
}

impl Morph {
    pub fn next(&self) -> Instant {
        match self {
            Self::Waits { until, .. } | Self::Starts { until, .. } => *until,
            Self::Moves { since, .. } => *since + MOVES,
        }
    }

    /// What comes after this, once its time is over
    fn after(self, now: Instant) -> Option<Self> {
        match self {
            _ if self.next() > now => Some(self),
            Self::Waits { from, .. } => Some(Self::Starts {
                from,
                until: now + FRAME,
            }),
            Self::Starts { from, .. } => Some(Self::Moves { from, since: now }),
            Self::Moves { .. } => None,
        }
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
            None => window.shift.of(window.frame()),
        }
    }

    /// A window has a new place and will have a new size. `from` is where one has seen it, and
    /// `drawn` how large it was. This has to be before anyone is told about the new place.
    pub fn start_morph(&mut self, id: &str, from: Area, drawn: Size) {
        let is_known = self.screen.w > 0.0 && from.size.w > 0.0 && from.size.h > 0.0;
        if !is_known || !self.can_morph(id) {
            return;
        }
        let until = Instant::now() + WAITS;
        let morph = Morph::Waits { from, drawn, until };
        self.set_morph(id, morph);
    }

    /// An app has drawn another size. `from` is where one saw the window before.
    pub fn morph_is_drawn(&mut self, id: &str, from: Area) {
        if self.windows[id].morph.is_some() {
            let until = Instant::now() + FRAME;
            self.set_morph(id, Morph::Starts { from, until });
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
            && !window.is_grabbed
            && window.space == self.spaces.current
            && self.overview.is_none()
            && self.peek.is_none()
            && self.swipe.is_none()
    }

    /// People can't resize it, we draw its frame, and nothing else moves it.
    pub fn can_grow(&self, id: &str) -> bool {
        let window = &self.windows[id];
        !window.resizable
            && !window.is_undecorated()
            && window.morph.is_none()
            && self.can_morph(id)
    }

    pub fn morph_shift(&self, id: &str) -> Option<Shift> {
        let window = &self.windows[id];
        let is_floating = window.mode == Mode::Floating;
        let (frame, to) = match window.morph? {
            Morph::Waits { from, drawn, .. } => (
                Area {
                    at: window.at,
                    size: drawn,
                },
                from,
            ),
            Morph::Starts { from, .. } => (window.frame(), from),
            // It goes where it is by itself. While it does, one sees what is behind it.
            Morph::Moves { .. } => {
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

    pub fn wake_morphs(&mut self, now: Instant) {
        for window in self.windows.values_mut() {
            window.morph = window.morph.and_then(|m| m.after(now));
        }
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

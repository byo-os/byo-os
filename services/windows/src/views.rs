//! Where windows are drawn, if that isn't where they are: smaller in the overview, on their way to
//! the dock, or next to the screen, in another space. Everything moves there by itself.

use std::io;
use std::time::{Duration, Instant};

use byo::protocol::Prop;
use byo_kit::out::val;

use crate::window::{Area, Mode, Point, Size, Window};
use crate::{Daemon, SWIPE};

/// How long it takes a window to get somewhere
pub const MOVES: Duration = Duration::from_millis(280);
/// So that something is drawn where it starts
pub const FRAME: Duration = Duration::from_millis(40);
/// Between spaces while they move
const BETWEEN: f64 = 40.0;

/// How far something is from where it would be, and how large it is, around its middle
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shift {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub opacity: f64,
    /// It is there at once, as it follows a pointer.
    pub is_direct: bool,
}

impl Default for Shift {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            scale: 1.0,
            opacity: 1.0,
            is_direct: false,
        }
    }
}

impl Shift {
    /// From one place to another, which has the same proportions
    pub fn between(from: Area, to: Area) -> Self {
        let (a, b) = (from.center(), to.center());
        Self {
            x: b.x - a.x,
            y: b.y - a.y,
            scale: to.size.w / from.size.w.max(1.0),
            ..Self::default()
        }
    }

    pub fn props(&self) -> [Prop; 5] {
        let moves = "300ms ease-out";
        let all = ["translate-x", "translate-y", "scale", "opacity"];
        let moves = all.map(|p| format!("{p} {moves}")).join(", ");
        [
            val("translate-x", format!("{:.1}", self.x)),
            val("translate-y", format!("{:.1}", self.y)),
            val("scale", format!("{:.4}", self.scale)),
            val("opacity", format!("{}", self.opacity)),
            val("transition", if self.is_direct { "none" } else { &*moves }),
        ]
    }
}

impl Area {
    pub fn center(self) -> Point {
        Point {
            x: self.at.x + self.size.w / 2.0,
            y: self.at.y + self.size.h / 2.0,
        }
    }

    pub fn contains(self, at: Point) -> bool {
        (self.at.x..self.at.x + self.size.w).contains(&at.x)
            && (self.at.y..self.at.y + self.size.h).contains(&at.y)
    }

    /// `left`, `top`, `width` and `height`
    pub fn props(self) -> [Prop; 4] {
        [
            ("left", self.at.x),
            ("top", self.at.y),
            ("width", self.size.w),
            ("height", self.size.h),
        ]
        .map(|(name, v)| val(name, format!("{v:.1}")))
    }
}

impl Window {
    pub fn frame(&self) -> Area {
        let h = self.size.h + self.bar();
        Area {
            at: self.at,
            size: Size { w: self.size.w, h },
        }
    }
}

impl Daemon {
    /// Where a window goes that is minimized
    fn at_dock(&self, window: &Window) -> Shift {
        let dock = self.dock.as_ref().and_then(|d| self.reserved.get(d));
        let [left, top, right, _] = dock.copied().unwrap_or_default();
        let Size { w, h } = self.screen;
        let to = match () {
            () if left > 0.0 => Point { x: 0.0, y: h / 2.0 },
            () if top > 0.0 => Point { x: w / 2.0, y: 0.0 },
            () if right > 0.0 => Point { x: w, y: h / 2.0 },
            () => Point { x: w / 2.0, y: h },
        };
        let from = window.frame().center();
        Shift {
            x: to.x - from.x,
            y: to.y - from.y,
            scale: 0.1,
            opacity: 0.0,
            is_direct: false,
        }
    }

    /// Where a window is while a finger swipes it up
    fn at_finger(&self, id: &str) -> Option<Shift> {
        let mut drags = self.drags.values();
        let drag = drags.find(|d| d.window == id && d.by_handle && !d.is_pending)?;
        let window = &self.windows[id];
        let from = drag.from.filter(|_| window.mode != Mode::Floating)?;
        let up = (from.y - drag.pointer.y).max(0.0);
        let height = window.frame().size.h.max(1.0);
        let scale = 1.0 - 0.6 * (up / height).min(1.0);
        Some(Shift {
            x: drag.pointer.x - from.x,
            // Its lower edge stays at the finger.
            y: height * (1.0 - scale) / 2.0 - up,
            scale,
            opacity: 1.0,
            is_direct: true,
        })
    }

    fn wanted_shift(&self, id: &str) -> Shift {
        let window = &self.windows[id];
        if window.minimized || window.comes_at.is_some() {
            return self.at_dock(window);
        }
        if let Some(shift) = self.at_finger(id) {
            return shift;
        }
        let spaces = &self.spaces;
        if window.space != spaces.current {
            let far = spaces.index(window.space) as f64 - spaces.index(spaces.current) as f64;
            return Shift {
                x: far * (self.screen.w + BETWEEN),
                ..Shift::default()
            };
        }
        self.overview_shift(id).unwrap_or_default()
    }

    /// Have all windows drawn where they should be now.
    pub fn move_views(&mut self, now: Instant) -> io::Result<()> {
        for id in self.stack.clone() {
            let window = self.windows.get_mut(&id).expect("it is there");
            let was_gone = window.is_gone;
            if window.minimized {
                window.comes_at = None;
                if !window.is_gone && window.gone_at.is_none() {
                    window.gone_at = Some(now + MOVES);
                }
            } else {
                window.gone_at = None;
                if std::mem::take(&mut window.is_gone) {
                    window.comes_at = Some(now + FRAME);
                }
            }
            let is_gone = window.is_gone;
            let events = window.in_overview != self.overview.is_some();
            window.in_overview = self.overview.is_some();
            let shift = self.wanted_shift(&id);
            let window = self.windows.get_mut(&id).expect("it is there");
            let old = std::mem::replace(&mut window.shift, shift);
            if old != shift || was_gone != is_gone || events {
                self.write_position(&id)?;
            }
        }
        Ok(())
    }

    /// When something has to happen without anyone doing anything
    pub fn next_wake(&self) -> Option<Instant> {
        let windows = self.windows.values().flat_map(|w| [w.gone_at, w.comes_at]);
        let drags = self.drags.values().map(|d| d.holds_at);
        let others = [
            self.back_fades,
            self.switcher_shows(),
            self.overview_settles(),
        ];
        windows.chain(drags).chain(others).flatten().min()
    }

    pub fn wake(&mut self, now: Instant) -> io::Result<()> {
        let is_due = |at: Option<Instant>| at.is_some_and(|at| at <= now);
        let mut hidden = Vec::new();
        for (id, window) in &mut self.windows {
            if is_due(window.comes_at) {
                window.comes_at = None;
            }
            if is_due(window.gone_at) {
                (window.gone_at, window.is_gone) = (None, true);
                hidden.push(id.clone());
            }
        }
        for id in hidden {
            self.write_position(&id)?;
        }
        if is_due(self.back_fades) {
            self.back_fades = None;
            self.fade_back()?;
        }
        self.wake_overview(now);
        self.wake_switcher(now)?;
        let held: Vec<_> = (self.drags.iter())
            .filter(|(_, d)| is_due(d.holds_at))
            .map(|(seat, _)| seat.clone())
            .collect();
        for seat in held {
            self.hold(&seat)?;
        }
        self.finish(now)
    }

    /// A finger has swiped up from the bar at the bottom, and stays there: at a side for half of
    /// the screen, or else for the overview.
    fn hold(&mut self, seat: &str) -> io::Result<()> {
        let Some(drag) = self.drags.get_mut(seat) else {
            return Ok(());
        };
        drag.holds_at = None;
        let (id, at) = (drag.window.clone(), drag.pointer);
        if drag.from.is_none_or(|from| from.y - at.y < SWIPE) {
            return Ok(());
        }
        if self.show_split(&id, seat, at)? {
            return Ok(());
        }
        self.drags.remove(seat);
        self.let_go(&id);
        self.open_overview(None, seat)
    }
}

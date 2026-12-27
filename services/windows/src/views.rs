//! Where windows are drawn, if that isn't where they are: smaller in the overview, on their way to
//! the dock, or next to the screen, in another space. Everything moves there by itself.

use std::io;
use std::time::{Duration, Instant};

use byo::protocol::Prop;
use byo_kit::objects::{is, text};
use byo_kit::out::val;

use crate::controls::Side;
use crate::motion::{FIRM, SOFT};
use crate::window::{Area, Point, Size, Window};
use crate::{Daemon, SWIPE};

/// How long it takes a window to get somewhere
pub const MOVES: Duration = Duration::from_millis(320);
/// So that something is drawn where it starts
pub const FRAME: Duration = Duration::from_millis(40);
/// Between spaces while they move
const BETWEEN: f64 = 40.0;
/// So that no shadow is left at the edge of the screen
const SHADOW: f64 = 80.0;

/// How fast something moves, and changes its size, per second
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Speed {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
}

/// How far something is from where it would be, and how large it is, around its middle
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shift {
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    /// How much wider and higher it is besides
    pub stretch: (f64, f64),
    pub opacity: f64,
    /// It is there at once, as it follows a pointer.
    pub is_direct: bool,
    /// Someone has let go of it while it had this speed.
    pub speed: Option<Speed>,
    /// It fades while it arrives, not when it starts.
    pub fades_late: bool,
    /// It has corners and a shadow, although it fills the screen.
    pub is_lifted: bool,
}

impl Default for Shift {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            scale: 1.0,
            stretch: (1.0, 1.0),
            opacity: 1.0,
            is_direct: false,
            speed: None,
            fades_late: false,
            is_lifted: false,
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

    /// From one place to another, whatever its proportions are
    pub fn stretched(from: Area, to: Area) -> Self {
        let width = to.size.w / from.size.w.max(1.0);
        let height = to.size.h / from.size.h.max(1.0);
        Self {
            scale: 1.0,
            stretch: (width, height),
            ..Self::between(from, to)
        }
    }

    /// Where one sees something then
    pub fn of(self, frame: Area) -> Area {
        let center = frame.center();
        let size = Size {
            w: frame.size.w * self.scale * self.stretch.0,
            h: frame.size.h * self.scale * self.stretch.1,
        };
        Area {
            at: Point {
                x: center.x + self.x - size.w / 2.0,
                y: center.y + self.y - size.h / 2.0,
            },
            size,
        }
    }

    /// What `child` does then, if it is a part of `parent`
    pub fn follow(self, parent: Area, child: Area) -> Self {
        let (p, c) = (parent.center(), child.center());
        Self {
            x: self.x + (c.x - p.x) * (self.scale * self.stretch.0 - 1.0),
            y: self.y + (c.y - p.y) * (self.scale * self.stretch.1 - 1.0),
            ..self
        }
    }

    pub fn transition(&self) -> String {
        let corners = "border-radius 200ms ease-out";
        if self.is_direct {
            return corners.into();
        }
        let moves = |name: &str, speed: Option<f64>| match speed {
            Some(speed) => format!("{name} {} velocity({speed:.3})", SOFT.name()),
            None => format!("{name} {}", FIRM.name()),
        };
        let x = moves("translate-x", self.speed.map(|s| s.x));
        let y = moves("translate-y", self.speed.map(|s| s.y));
        let scale = moves("scale", self.speed.map(|s| s.scale));
        let fades = match self.fades_late {
            true => "opacity 160ms ease-in 120ms",
            false => "opacity 200ms ease-out",
        };
        format!("{x}, {y}, {scale}, {fades}, {corners}")
    }

    pub fn props(&self) -> [Prop; 7] {
        let (width, height) = self.stretch;
        [
            val("translate-x", format!("{:.1}", self.x)),
            val("translate-y", format!("{:.1}", self.y)),
            val("scale", format!("{:.4}", self.scale)),
            val("opacity", format!("{}", self.opacity)),
            val("transition", self.transition()),
            val("scale-x", format!("{:.4}", self.scale * width)),
            val("scale-y", format!("{:.4}", self.scale * height)),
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
        let Size { w, h } = self.drawn();
        let h = h + self.bar();
        Area {
            at: self.at,
            size: Size { w, h },
        }
    }
}

/// Where the dock wants a window that is minimized
struct Place {
    area: Area,
    /// The window stays visible there.
    shows: bool,
}

impl Daemon {
    /// A `dock-place` for a window, if a dock has made one
    fn place_in_dock(&self, id: &str) -> Option<Place> {
        let places = self.others.objects_of_type("dock-place").into_iter();
        let place = places.filter(|p| text(p, "window") == id).next_back()?;
        let value = |name| text(place, name).parse::<f64>().ok();
        let area = Area {
            at: Point {
                x: value("x")?,
                y: value("y")?,
            },
            size: Size {
                w: value("width")?.max(1.0),
                h: value("height")?.max(1.0),
            },
        };
        let shows = is(place, "shows");
        Some(Place { area, shows })
    }

    /// Where a window goes that is minimized
    pub fn at_dock(&self, id: &str) -> Shift {
        let window = &self.windows[id];
        let group = self.group(id);
        if let Some(parent) = self.windows.get(&group).filter(|_| group != id)
            && (parent.minimized || parent.comes_at.is_some())
        {
            let shift = self.at_dock(&group);
            return shift.follow(parent.frame(), window.frame());
        }
        let frame = window.frame();
        let shift = Shift {
            speed: window.thrown,
            ..Shift::default()
        };
        if let Some(Place { area, shows }) = self.place_in_dock(id) {
            let (from, to) = (frame.center(), area.center());
            let width = area.size.w / frame.size.w.max(1.0);
            let height = area.size.h / frame.size.h.max(1.0);
            return Shift {
                x: to.x - from.x,
                y: to.y - from.y,
                scale: width.min(height).min(1.0),
                opacity: if shows { 1.0 } else { 0.0 },
                fades_late: !shows,
                ..shift
            };
        }
        let Size { w, h } = self.screen;
        let to = match self.dock_side() {
            Side::Left => Point { x: 0.0, y: h / 2.0 },
            Side::Top => Point { x: w / 2.0, y: 0.0 },
            Side::Right => Point { x: w, y: h / 2.0 },
            Side::Bottom => Point { x: w / 2.0, y: h },
        };
        let from = frame.center();
        Shift {
            x: to.x - from.x,
            y: to.y - from.y,
            scale: 0.1,
            opacity: 0.0,
            fades_late: true,
            ..shift
        }
    }

    /// Next to the screen, at the side that is the closest, so that one sees the desktop
    fn aside(&self, id: &str) -> Shift {
        let Area { at, size } = self.windows[id].frame();
        let Size { w, h } = self.screen;
        let (left, right) = (at.x + size.w, w - at.x);
        let (up, down) = (at.y + size.h, h - at.y);
        let far = left.min(right).min(up).min(down);
        let (x, y) = match () {
            () if far == left => (-far - SHADOW, 0.0),
            () if far == right => (far + SHADOW, 0.0),
            () if far == down => (0.0, far + SHADOW),
            () => (0.0, -far - SHADOW),
        };
        Shift {
            x,
            y,
            ..Shift::default()
        }
    }

    pub fn wanted_shift(&self, id: &str) -> Shift {
        let window = &self.windows[id];
        // A sheet is a part of its window.
        let parent = self.with_sheet(id);
        if parent != id {
            let shift = self.wanted_shift(&parent);
            return shift.follow(self.windows[&parent].frame(), window.frame());
        }
        if let Some(shift) = self.swipe_shift(id) {
            return shift;
        }
        if window.comes_at.is_some() {
            return self.at_dock(id);
        }
        if window.minimized {
            let shown = self.overview_shift(id).filter(|_| self.is_picked_from(id));
            return shown.unwrap_or_else(|| self.at_dock(id));
        }
        let spaces = &self.spaces;
        if window.space != spaces.current {
            let far = spaces.index(window.space) as f64 - spaces.index(spaces.current) as f64;
            return Shift {
                x: far * (self.screen.w + BETWEEN),
                ..Shift::default()
            };
        }
        if let Some(peek) = &self.peek {
            return Shift {
                opacity: if peek.is_home { 0.0 } else { 1.0 },
                ..self.aside(id)
            };
        }
        let shift = self.overview_shift(id).or_else(|| self.morph_shift(id));
        shift.unwrap_or_default()
    }

    /// Have all windows drawn where they should be now.
    pub fn move_views(&mut self, now: Instant) -> io::Result<()> {
        for id in self.stack.clone() {
            let root = self.with_sheet(&id);
            let is_swiped = self.is_swiped(&root);
            // Some are shown although they are minimized.
            let is_picked = self.is_picked_from(&root);
            let shows = self
                .place_in_dock(&self.group(&id))
                .is_some_and(|p| p.shows);
            let can_morph = self.can_morph(&id);
            let in_overview = self.overview.is_some();
            let window = self.windows.get_mut(&id).expect("it is there");
            let was_gone = window.is_gone;
            let was_in_dock = window.in_dock;
            let had_growth = window.growth.is_some();
            if window.minimized && !is_swiped && !is_picked {
                window.comes_at = None;
                if shows {
                    (window.is_gone, window.gone_at) = (false, None);
                } else if !window.is_gone && window.gone_at.is_none() {
                    window.gone_at = Some(now + MOVES);
                }
            } else {
                window.gone_at = None;
                if std::mem::take(&mut window.is_gone) && !is_swiped {
                    window.comes_at = Some(now + FRAME);
                }
            }
            window.in_dock = shows && window.minimized && !is_swiped && !is_picked;
            if !window.minimized {
                window.thrown = None;
            }
            if !can_morph {
                window.morph = None;
                // A sheet only gets larger or smaller within its window, wherever that is.
                window.growth = window.growth.filter(|_| window.is_sheet());
            }
            let has_stopped = had_growth && window.growth.is_none();
            let (is_gone, in_dock) = (window.is_gone, window.in_dock);
            let events = window.in_overview != in_overview;
            window.in_overview = in_overview;
            let shift = self.wanted_shift(&id);
            let window = self.windows.get_mut(&id).expect("it is there");
            let old = std::mem::replace(&mut window.shift, shift);
            if old != shift
                || was_gone != is_gone
                || was_in_dock != in_dock
                || events
                || has_stopped
            {
                self.write_position(&id)?;
            }
        }
        Ok(())
    }

    /// When something has to happen without anyone doing anything
    pub fn next_wake(&self) -> Option<Instant> {
        let windows = self.windows.values();
        let windows = windows.flat_map(|w| {
            let growth = w.growth.map(|g| g.until);
            [w.gone_at, w.comes_at, w.morph.map(|m| m.next()), growth]
        });
        let drags = self.drags.values().map(|d| d.holds_at);
        let others = [
            self.back_fades,
            self.switcher_shows(),
            self.overview_settles(),
            self.swipe_ends(),
            self.menu_opens(),
            self.handles_rest,
        ];
        windows.chain(drags).chain(others).flatten().min()
    }

    pub fn wake(&mut self, now: Instant) -> io::Result<()> {
        let is_due = |at: Option<Instant>| at.is_some_and(|at| at <= now);
        let mut changed = Vec::new();
        for (id, window) in &mut self.windows {
            if is_due(window.comes_at) {
                window.comes_at = None;
            }
            if is_due(window.gone_at) {
                (window.gone_at, window.is_gone) = (None, true);
                changed.push(id.clone());
            }
            if is_due(window.growth.map(|g| g.until)) {
                window.growth = None;
                changed.push(id.clone());
            }
        }
        for id in changed {
            self.write_position(&id)?;
        }
        if is_due(self.back_fades) {
            self.back_fades = None;
            self.fade_back()?;
        }
        self.wake_morphs(now);
        self.wake_overview(now);
        self.wake_switcher(now)?;
        self.wake_menu(now)?;
        if is_due(self.swipe_ends()) {
            self.end_swipe()?;
        }
        if is_due(self.handles_rest) {
            self.rest_handles(true)?;
        }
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
        if self.lifted(seat) < SWIPE {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialogs_follow_their_window() {
        let area = |x: f64, y: f64, w: f64, h: f64| Area {
            at: Point { x, y },
            size: Size { w, h },
        };
        let parent = area(100.0, 100.0, 400.0, 400.0);
        let child = area(100.0, 100.0, 200.0, 100.0);
        let half = Shift {
            x: 50.0,
            scale: 0.5,
            ..Shift::default()
        };
        assert_eq!(half.of(parent), area(250.0, 200.0, 200.0, 200.0));
        // It is still in the corner.
        let shift = half.follow(parent, child);
        assert_eq!(shift.of(child), area(250.0, 200.0, 100.0, 50.0));
    }
}

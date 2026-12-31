//! Where windows are drawn, if that isn't where they are: smaller in the overview, on their way to
//! the dock, or next to the screen, in another space. Everything moves there by itself.

use std::io;
use std::time::{Duration, Instant};

use byo::protocol::Prop;
use byo_kit::motion::{FIRM, SOFT};
use byo_kit::objects::{Object, is, text};
use byo_kit::out::val;

use crate::Daemon;
use crate::controls::{Opening, Side};
use crate::morph::Morph;
use crate::window::{Area, Point, Size, Window};

/// How long it takes a window to get somewhere
pub const MOVES: Duration = Duration::from_millis(320);
/// So that something is drawn where it starts
pub const FRAME: Duration = Duration::from_millis(40);
/// How long the title bar of a dialog has another color each time that it flashes
pub const BLINKS: Duration = Duration::from_millis(90);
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
    /// It is in the dock, which gets larger or smaller, and moves together with it: how long that
    /// takes, in milliseconds.
    pub takes: Option<u32>,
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
            takes: None,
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

    /// A part of the way from here to another one, which someone moves with a finger
    pub fn towards(self, to: Self, part: f64) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * part;
        Self {
            x: mix(self.x, to.x),
            y: mix(self.y, to.y),
            scale: mix(self.scale, to.scale),
            opacity: mix(self.opacity, to.opacity),
            is_direct: true,
            is_lifted: to.is_lifted,
            ..Self::default()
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
        if let Some(ms) = self.takes {
            let moves = ["translate-x", "translate-y", "scale", "opacity"];
            let moves = moves.map(|name| format!("{name} {ms}ms ease-out"));
            return format!("{}, {corners}", moves.join(", "));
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
        if let Some(on) = &self.phone {
            return on.place.frame;
        }
        let Size { w, h } = self.drawn();
        let h = h + self.bar();
        Area {
            at: self.at,
            size: Size { w, h },
        }
    }
}

/// Where a `dock-place` is
pub fn area_of(place: &Object) -> Option<Area> {
    let value = |name| text(place, name).parse::<f64>().ok();
    Some(Area {
        at: Point {
            x: value("x")?,
            y: value("y")?,
        },
        size: Size {
            w: value("width")?.max(1.0),
            h: value("height")?.max(1.0),
        },
    })
}

/// Where the dock wants a window that is minimized
pub struct Place {
    pub area: Area,
    /// The window stays visible there.
    shows: bool,
    /// Nobody sees it there, but someone shows what it looks like elsewhere.
    draws: bool,
    /// How long it takes to get there from where the place was before, or nothing if it is there at once
    takes: Option<u32>,
}

/// How a window that is in the dock gets to `new`, if it was drawn at `old` until now. It only takes time if
/// the dock moves bit by bit, too. `has_moved` says whether its place is another one.
fn within_dock(old: Shift, new: Shift, has_moved: bool, takes: Option<u32>) -> Shift {
    let is_same = |shift: Shift| Shift {
        is_direct: old.is_direct,
        takes: old.takes,
        ..shift
    };
    if is_same(new) == old {
        // It may still be on its way.
        return old;
    }
    let takes = takes.filter(|_| has_moved);
    Shift {
        is_direct: takes.is_none(),
        takes,
        ..new
    }
}

/// A window of glass fades on its way to `to`, and doesn't get far.
fn glides_down(frame: Area, to: Point) -> Shift {
    let from = frame.center();
    Shift {
        x: (to.x - from.x) * 0.5,
        y: (to.y - from.y) * 0.5,
        scale: 0.6,
        stretch: (1.0, 0.85),
        opacity: 0.0,
        ..Shift::default()
    }
}

impl Daemon {
    /// A `dock-place` for a window, if a dock has made one
    pub fn place_in_dock(&self, id: &str) -> Option<Place> {
        let mut places = self.others.objects_of_type("dock-place").into_iter();
        let place = places.rfind(|p| text(p, "window") == id)?;
        Some(Place {
            area: area_of(place)?,
            shows: is(place, "shows"),
            draws: is(place, "draws"),
            takes: text(place, "takes").parse().ok().filter(|ms| *ms <= 2000),
        })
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
        let place = self.place_in_dock(id);
        if self.look.opening == Opening::Glass && !place.as_ref().is_some_and(|p| p.shows) {
            let to = match &place {
                Some(place) => place.area.center(),
                None => self.edge_of_dock(id),
            };
            return glides_down(frame, to);
        }
        if let Some(Place { area, shows, .. }) = place {
            let (from, to) = (frame.center(), area.center());
            let width = area.size.w / frame.size.w.max(1.0);
            let height = area.size.h / frame.size.h.max(1.0);
            return Shift {
                x: to.x - from.x,
                y: to.y - from.y,
                scale: width.min(height).min(1.0),
                opacity: if shows { 1.0 } else { 0.0 },
                fades_late: !shows,
                ..Shift::default()
            };
        }
        let (from, to) = (frame.center(), self.edge_of_dock(id));
        Shift {
            x: to.x - from.x,
            y: to.y - from.y,
            scale: 0.1,
            opacity: 0.0,
            fades_late: true,
            ..Shift::default()
        }
    }

    /// The middle of the edge of the screen that the dock is at
    fn edge_of_dock(&self, id: &str) -> Point {
        let Area { at, size } = self.screen(self.windows[id].space);
        let Size { w, h } = size;
        let to = match self.dock_side() {
            Side::Left => Point { x: 0.0, y: h / 2.0 },
            Side::Top => Point { x: w / 2.0, y: 0.0 },
            Side::Right => Point { x: w, y: h / 2.0 },
            Side::Bottom => Point { x: w / 2.0, y: h },
        };
        Point {
            x: at.x + to.x,
            y: at.y + to.y,
        }
    }

    /// Next to the screen, at the side that is the closest, so that one sees the desktop
    fn aside(&self, id: &str) -> Shift {
        let Area { at, size } = self.windows[id].frame();
        let Size { w, h } = self.screen(self.windows[id].space).size;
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
        // A sheet is a part of its window. Other dialogs only go where that goes to be put away or chosen.
        let parent = self.owner(id);
        if parent != id && (window.is_sheet() || self.takes_along(&parent)) {
            let shift = self.wanted_shift(&parent);
            return shift.follow(self.windows[&parent].frame(), window.frame());
        }
        if window.comes_at.is_some() {
            return match window.has_faded {
                true => self.faded(window.space),
                false => self.at_dock(id),
            };
        }
        if let Some(shift) = self.leaving_shift(id) {
            return shift;
        }
        if let Some((origin, _)) = window.arrival {
            return origin.shift(window.frame());
        }
        if window.minimized {
            let shown = self.overview_shift(id).filter(|_| self.is_picked_from(id));
            let at_dock = self.at_dock(id);
            return shown.map_or(at_dock, |shift| self.pulled(at_dock, shift));
        }
        if self.fades(id) {
            return self.faded(window.space);
        }
        let spaces = &self.spaces;
        if !spaces.is_shown(window.space) {
            let far = spaces.index(window.space) as f64 - spaces.index(spaces.current) as f64;
            return self.slid(Shift {
                x: far * (self.screen(window.space).size.w + BETWEEN),
                ..Shift::default()
            });
        }
        if self.peek.is_some() {
            return self.aside(id);
        }
        if let Some(shift) = self.overview_shift(id) {
            return self.pulled(Shift::default(), shift);
        }
        self.slid(self.morph_shift(id).unwrap_or_default())
    }

    /// A window is minimized or comes back from that, or all windows are shown.
    fn takes_along(&self, id: &str) -> bool {
        let window = &self.windows[id];
        self.overview.is_some() || window.minimized || window.comes_at.is_some()
    }

    /// Have all windows drawn where they should be now.
    pub fn move_views(&mut self, now: Instant) -> io::Result<()> {
        self.move_phone(now)?;
        let is_still = self.look.opening.is_still();
        for id in self.stack.clone() {
            if self.windows[&id].phone.is_some() {
                continue;
            }
            let root = self.owner(&id);
            // Some are shown although they are minimized.
            let is_picked = self.is_picked_from(&root);
            let place = self.place_in_dock(&self.group(&id));
            let shows = place.as_ref().is_some_and(|p| p.shows);
            let draws = shows || place.as_ref().is_some_and(|p| p.draws);
            let (can_morph, is_dragged) = (self.can_morph(&id), self.is_dragged(&id));
            let in_overview = self.overview.is_some();
            let fades = self.fades(&id);
            let window = self.windows.get_mut(&id).expect("it is there");
            let was_gone = window.is_gone;
            let was_in_dock = window.in_dock;
            let is_still = is_still && !fades;
            let was_moving = (window.growth.is_some(), window.morph.is_some());
            if fades || (window.minimized && !is_picked) {
                window.has_faded = fades;
                window.comes_at = None;
                if draws && !fades {
                    (window.is_gone, window.gone_at) = (false, None);
                } else if is_still {
                    (window.is_gone, window.gone_at) = (true, None);
                } else if !window.is_gone && window.gone_at.is_none() {
                    window.gone_at = Some(now + MOVES);
                }
            } else {
                window.gone_at = None;
                if std::mem::take(&mut window.is_gone) {
                    let at = now + FRAME;
                    window.comes_at = Some(window.comes_at.map_or(at, |comes| comes.max(at)));
                }
            }
            window.in_dock = shows && window.minimized && !is_picked;
            if !can_morph {
                // A frame that is on its way gets there, whatever else happens, unless someone has grabbed it.
                let goes_on = |m: &Morph| matches!(m, Morph::Moves { .. } | Morph::Settles { .. });
                let goes_on = |m: &Morph| !window.is_picture && !is_dragged && goes_on(m);
                window.morph = window.morph.filter(goes_on);
            }
            if !can_morph || window.is_grabbed {
                // A sheet only gets larger or smaller within its window, wherever that is.
                window.growth = window.growth.filter(|_| window.is_sheet());
            }
            window.is_torn &= window.morph.is_some();
            let has_stopped = was_moving != (window.growth.is_some(), window.morph.is_some());
            let (is_gone, in_dock) = (window.is_gone, window.in_dock);
            let events = window.in_overview != in_overview;
            window.in_overview = in_overview;
            let mut shift = self.wanted_shift(&id);
            let window = self.windows.get_mut(&id).expect("it is there");
            let dock_at = place.as_ref().filter(|_| in_dock).map(|p| p.area);
            let has_moved = std::mem::replace(&mut window.dock_at, dock_at) != dock_at;
            if was_in_dock && in_dock {
                let takes = place.and_then(|p| p.takes);
                shift = within_dock(window.shift, shift, has_moved, takes);
            }
            let shift = window.paced(shift);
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
            let arrival = w.arrival.map(|(_, until)| until);
            let morph = w.morph.map(|m| m.next());
            let flash = w.flashes.map(|(_, at)| at);
            let pace = w.pace.map(|(_, until)| until);
            let room = w.room.next();
            [
                w.gone_at, w.comes_at, w.settles, morph, growth, arrival, flash, pace, room,
            ]
        });
        let others = [
            self.back_fades,
            self.switcher_shows(),
            self.overview_settles(),
            self.swipe_ends(),
            self.menu_opens(),
            self.buttons_hide(),
            self.handles_rest,
            self.flights.next(),
            self.identified.map(|(_, until)| until),
            self.phone_wakes(),
            self.handing_ends(),
            self.full_edges_wake(),
            self.natives_settle(),
        ];
        windows.chain(others).flatten().min()
    }

    pub fn wake(&mut self, now: Instant) -> io::Result<()> {
        // Everything was drawn after the last commands.
        if self.next_wake().is_none_or(|at| at > now) {
            return Ok(());
        }
        let is_due = |at: Option<Instant>| at.is_some_and(|at| at <= now);
        let (mut changed, mut settled) = (Vec::new(), Vec::new());
        for (id, window) in &mut self.windows {
            if is_due(window.settles) {
                settled.push(id.clone());
            }
            if is_due(window.comes_at) {
                window.comes_at = None;
            }
            if is_due(window.arrival.map(|(_, until)| until)) {
                window.arrival = None;
            }
            if is_due(window.pace.map(|(_, until)| until)) {
                window.pace = None;
            }
            if is_due(window.gone_at) {
                (window.gone_at, window.is_gone) = (None, true);
                changed.push(id.clone());
            }
            if let Some((times, _)) = window.flashes.filter(|(_, at)| *at <= now) {
                window.flashes = (times > 1).then(|| (times - 1, now + BLINKS));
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
        for id in settled {
            self.stop_waiting(&id)?;
        }
        if is_due(self.back_fades) {
            self.back_fades = None;
            self.fade_back()?;
        }
        self.wake_flights(now)?;
        self.wake_identified(now)?;
        self.wake_morphs(now)?;
        self.wake_overview(now);
        self.wake_switcher(now)?;
        self.wake_menu(now)?;
        self.wake_swipe(now);
        self.wake_phone(now)?;
        self.wake_handing(now)?;
        self.wake_full_edges(now);
        self.wake_pushed(now)?;
        self.wake_natives(now);
        if is_due(self.handles_rest) {
            self.rest_handles(true)?;
        }
        self.finish(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_in_the_dock_change() {
        let at = |x: f64| Shift {
            x,
            ..Shift::default()
        };
        // It is on its way there, whatever else happens.
        assert_eq!(within_dock(at(5.0), at(5.0), false, Some(300)), at(5.0));
        let along = within_dock(at(5.0), at(9.0), true, Some(300));
        assert!(along.transition().contains("translate-x 300ms ease-out"));
        assert_eq!(within_dock(along, at(9.0), false, Some(300)), along);
        // The dock is somewhere else, or the window has another frame.
        for (has_moved, takes) in [(true, None), (false, Some(300))] {
            let direct = within_dock(along, at(20.0), has_moved, takes);
            assert!(direct.is_direct && direct.x == 20.0 && direct.takes.is_none());
        }
    }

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

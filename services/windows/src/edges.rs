//! Edges of windows that someone moves or resizes: they stop for a moment where they meet others, so that
//! it is easy to have them side by side. With ⌥, a window is resized around its middle, and with ⇧, it
//! keeps its proportions. All of that can change on the way.

use std::io;

use byo::protocol::Prop;

use crate::outlines::{Outline, To};
use crate::window::{Area, Edges, Mode, Point, Size, Window};
use crate::{Daemon, flag};

/// How far a pointer goes on while an edge stays where it meets another one
const HOLDS: f64 = 5.0;
/// Windows that are this close are next to each other.
const NEXT: f64 = 1.0;

/// The keys that matter while something is dragged
#[derive(Debug, Clone, Copy, Default)]
pub struct Held {
    /// Both sides move.
    pub alt: bool,
    /// Width and height stay in proportion.
    pub shift: bool,
    /// Nothing stops it.
    pub meta: bool,
}

impl Held {
    pub fn read(props: &[Prop]) -> Self {
        Self {
            alt: flag(props, "mod-alt"),
            shift: flag(props, "mod-shift"),
            meta: flag(props, "mod-meta"),
        }
    }
}

/// Where something stops, and in which direction: 1, -1, or 0 for both
type Stop = (f64, f64);

/// Something that moves along one axis, and stops there
#[derive(Debug, Clone, Copy, Default)]
pub struct Course {
    /// Where the pointer has it
    last: Option<f64>,
    held: Option<Stop>,
}

impl Course {
    /// Where it is if the pointer has it at `to`. It was at `start` before it moved.
    fn follow(&mut self, start: f64, to: f64, stops: &[Stop]) -> f64 {
        let last = self.last.replace(to).unwrap_or(start);
        if let Some((at, way)) = self.held {
            if (0.0..HOLDS).contains(&((to - at) * way)) {
                return at;
            }
            self.held = None;
        }
        if to == last {
            return to;
        }
        let way = (to - last).signum();
        // Whoever is fast doesn't want to stop there.
        let is_met = |(at, only): &&Stop| {
            let was_before = (at - last) * way >= 0.0;
            *only != -way && was_before && (0.0..HOLDS).contains(&((to - at) * way))
        };
        let met = stops.iter().filter(is_met);
        let first = met.min_by(|a, b| (a.0 * way).total_cmp(&(b.0 * way)));
        self.held = first.map(|(at, _)| (*at, way));
        self.held.map_or(to, |(at, _)| at)
    }
}

/// Where the left or upper edge of a window stops, or the other one
#[derive(Debug, Clone, Copy, PartialEq)]
struct Line {
    at: f64,
    is_end: bool,
    /// As in [`Stop`]
    way: f64,
}

/// Start and end of an area, from left to right or from top to bottom
fn span(area: Area, is_vertical: bool) -> (f64, f64) {
    let Area { at, size } = area;
    match is_vertical {
        false => (at.x, at.x + size.w),
        true => (at.y, at.y + size.h),
    }
}

/// The lines for `mine` along one axis: it meets what is at the same height, and gets in line with what
/// it is next to. It doesn't leave the `screens` that easily.
fn lines(mine: Area, others: &[Area], screens: &[Area], is_vertical: bool) -> Vec<Line> {
    let line = |at, is_end, way| Line { at, is_end, way };
    let (from, to) = span(mine, !is_vertical);
    let mut all = Vec::new();
    for other in others {
        let (start, end) = span(*other, is_vertical);
        let (before, after) = span(*other, !is_vertical);
        if from < after && before < to {
            all.extend([line(end, false, -1.0), line(start, true, 1.0)]);
        }
        if (from - after).abs() <= NEXT || (before - to).abs() <= NEXT {
            all.extend([line(start, false, 0.0), line(end, true, 0.0)]);
        }
    }
    for screen in screens {
        let (start, end) = span(*screen, is_vertical);
        all.extend([line(start, false, -1.0), line(end, true, 1.0)]);
    }
    all
}

/// Edges that someone drags, and what the window was like before
#[derive(Debug, Clone, Copy)]
pub struct Pull {
    pub edges: Edges,
    size: Size,
    /// The middle stays where it is, instead of what is opposite of the edges.
    pub is_centered: bool,
    /// How far the window has moved because of that
    moved: Point,
}

impl Pull {
    pub fn new(edges: Edges, size: Size) -> Self {
        Self {
            edges,
            size,
            is_centered: false,
            moved: Point::default(),
        }
    }

    /// The window has this size now. Returns how far it has to move.
    pub fn moves(&mut self, size: Size) -> Point {
        let along = |is_before: bool, by: f64| match (self.is_centered, is_before) {
            (true, _) => (by / 2.0).round(),
            (false, true) => by,
            (false, false) => 0.0,
        };
        let to = Point {
            x: along(self.edges.left, self.size.w - size.w),
            y: along(self.edges.top, self.size.h - size.h),
        };
        let old = std::mem::replace(&mut self.moved, to);
        Point {
            x: to.x - old.x,
            y: to.y - old.y,
        }
    }
}

/// How much larger something has to be if its width and height are `size`, but its proportions those of
/// `old`
fn scale(edges: Edges, old: Size, size: Size) -> f64 {
    let width = size.w / old.w.max(1.0);
    let height = size.h / old.h.max(1.0);
    match (edges.left || edges.right, edges.top || edges.bottom) {
        (true, false) => width,
        (false, true) => height,
        // The one that changes more
        _ if (width - 1.0).abs() > (height - 1.0).abs() => width,
        _ => height,
    }
}

impl Window {
    /// All that one sees of it, with the frame that some themes have
    pub fn outer(&self) -> Area {
        let Area { at, size } = self.frame();
        if !self.has_frame() || self.mode != Mode::Floating {
            return Area { at, size };
        }
        let (width, top) = self.look.frame();
        // A tab stands on the frame.
        let top = if self.has_tab() { 0.0 } else { top };
        Area {
            at: Point {
                x: at.x - width,
                y: at.y - top,
            },
            size: Size {
                w: size.w + 2.0 * width,
                h: size.h + top + self.look.frame_bottom(),
            },
        }
    }
}

impl Daemon {
    /// Where a window stops from left to right, and from top to bottom
    fn lines_for(&self, id: &str) -> [Vec<Line>; 2] {
        let mut others: Vec<Area> = Vec::new();
        for other in self.stack.iter().rev() {
            let window = &self.windows[other];
            let is_there = window.is_placed
                && !window.minimized
                && !window.is_unlisted
                && window.phone.is_none()
                && self.spaces.is_shown(window.space);
            if !is_there || self.with_sheet(other) == id {
                continue;
            }
            let area = window.outer();
            let is_in = |around: &Area| {
                [false, true].iter().all(|v| {
                    let ((a, b), (from, to)) = (span(area, *v), span(*around, *v));
                    a >= from && b <= to
                })
            };
            // One can't see what is behind another one.
            if !others.iter().any(is_in) {
                others.push(area);
            }
        }
        let space = self.windows[id].space;
        let screens = [self.free(space), self.screen(space)];
        let mine = self.windows[id].outer();
        [false, true].map(|v| lines(mine, &others, &screens, v))
    }

    /// Where the window goes that a seat moves, if the pointer has it at `to`
    pub fn stop_at_edges(&mut self, seat: &str, to: Point, held: Held) -> Point {
        let Some(id) = self.drags.get(seat).map(|d| d.window.clone()) else {
            return to;
        };
        let lines = self.lines_for(&id);
        let window = &self.windows[&id];
        let (at, outer) = (window.at, window.outer());
        // It doesn't have the size yet that it will have there.
        let is_torn = window.is_torn;
        let drag = self.drags.get_mut(seat).expect("it was there");
        if held.meta || is_torn {
            drag.courses = Default::default();
            return to;
        }
        // Lines are for what one sees.
        let mut along = |i: usize, start: f64, to: f64, before: f64, size: f64| {
            let stop = |l: &Line| {
                let at = if l.is_end { l.at - size } else { l.at };
                (at + before, l.way)
            };
            let stops: Vec<Stop> = lines[i].iter().map(stop).collect();
            drag.courses[i].follow(start, to, &stops)
        };
        Point {
            x: along(0, drag.at.x, to.x, at.x - outer.at.x, outer.size.w),
            y: along(1, drag.at.y, to.y, at.y - outer.at.y, outer.size.h),
        }
    }

    /// The pointer of a seat has moved this far with an edge of a window.
    pub fn pull(&mut self, seat: &str, by: Point, held: Held) -> io::Result<()> {
        let Some((id, edges)) = self
            .drags
            .get(seat)
            .and_then(|d| Some((d.window.clone(), d.edges?)))
        else {
            return Ok(());
        };
        let lines = self.lines_for(&id);
        let top = self.free(self.windows[&id].space).at.y;
        let window = self.windows.get_mut(&id).expect("it is dragged");
        let (outer, frame) = (window.outer(), window.frame());
        let bar = window.bar();
        let drag = self.drags.get_mut(seat).expect("it was there");
        if held.meta {
            drag.courses = Default::default();
        }
        let (at, old) = (drag.at, drag.size);
        // How much further out an edge is. `beyond` is the part of the frame there.
        let mut out = |i: usize, is_end: bool, start: f64, by: f64, beyond: f64| {
            let way = if is_end { 1.0 } else { -1.0 };
            let start = start + way * beyond;
            let to = start + by;
            let own = lines[i].iter().filter(|l| l.is_end == is_end);
            let stops: Vec<Stop> = own.map(|l| (l.at, l.way)).collect();
            let at = match held.meta {
                true => to,
                false => drag.courses[i].follow(start, to, &stops),
            };
            (at - start) * way
        };
        let before = Point {
            x: frame.at.x - outer.at.x,
            y: frame.at.y - outer.at.y,
        };
        let below = outer.size.h - frame.size.h - before.y;
        let mut width = match (edges.left, edges.right) {
            (true, _) => out(0, false, at.x, by.x, before.x),
            (_, true) => out(0, true, at.x + old.w, by.x, before.x),
            _ => 0.0,
        };
        let mut height = match (edges.top, edges.bottom) {
            (true, _) => out(1, false, at.y, by.y, before.y),
            (_, true) => out(1, true, at.y + bar + old.h, by.y, below),
            _ => 0.0,
        };
        // The title bar has to stay within reach.
        let above = (at.y - top).max(0.0);
        if edges.top || (held.alt && edges.bottom) {
            height = height.min(above);
        }
        if held.alt {
            (width, height) = (2.0 * width, 2.0 * height);
        }
        let size = Size {
            w: old.w + width,
            h: old.h + height,
        };
        let size = match held.shift {
            true => window.clamp_scaled(old, scale(edges, old, size)),
            false => window.clamp(size),
        };
        if let Some(pull) = &mut window.dragged {
            pull.is_centered = held.alt;
        }
        if self.has_outline(seat) {
            let window = &self.windows[&id];
            // Only to see where that would be
            let by = window.dragged.map(|mut pull| pull.moves(size));
            let by = by.unwrap_or_default();
            let mut area = window.outer();
            area.at.x += by.x;
            area.at.y += by.y;
            area.size.w += size.w - window.size.w;
            area.size.h += size.h - window.size.h;
            let to = To::Size(size);
            return self.show_outline(seat, Outline { to, area });
        }
        self.configure(&id, Some(size))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: f64, y: f64, w: f64, h: f64) -> Area {
        Area {
            at: Point { x, y },
            size: Size { w, h },
        }
    }

    #[test]
    fn edges_stop_for_a_moment() {
        let mut course = Course::default();
        let stops = [(100.0, 1.0), (300.0, 1.0)];
        let mut go = |to| course.follow(90.0, to, &stops);
        assert_eq!(go(98.0), 98.0);
        assert_eq!((go(101.0), go(104.0)), (100.0, 100.0));
        // A bit further, and it goes on where the pointer is.
        assert_eq!((go(105.0), go(103.0), go(104.0)), (105.0, 103.0, 104.0));
        // Not on the way back, only when it gets there once more
        assert_eq!((go(95.0), go(100.0), go(102.0)), (95.0, 100.0, 100.0));
        assert_eq!(go(99.0), 99.0);
        // Nor if it is fast
        assert_eq!((go(290.0), go(320.0)), (290.0, 320.0));
        // One that is there already stays there for a moment, too.
        let mut course = Course::default();
        assert_eq!(course.follow(100.0, 104.0, &stops), 100.0);
    }

    #[test]
    fn what_a_window_meets() {
        let other = area(500.0, 100.0, 200.0, 300.0);
        let all = |mine, is_vertical| {
            let mut all = lines(mine, &[other], &[], is_vertical);
            all.sort_by(|a, b| a.at.total_cmp(&b.at));
            all.into_iter()
                .map(|l| (l.at, l.is_end, l.way))
                .collect::<Vec<_>>()
        };
        // At the same height
        let mine = area(100.0, 200.0, 300.0, 300.0);
        assert_eq!(all(mine, false), [(500.0, true, 1.0), (700.0, false, -1.0)]);
        assert_eq!(all(mine, true), []);
        // Next to it, it can get in line with it.
        let mine = area(200.0, 200.0, 300.0, 300.0);
        assert_eq!(all(mine, true), [(100.0, false, 0.0), (400.0, true, 0.0)]);
        // The screen is around it.
        let edges = lines(mine, &[], &[area(0.0, 30.0, 1000.0, 700.0)], true);
        assert_eq!(edges.len(), 2);
        assert_eq!((edges[0].at, edges[0].way), (30.0, -1.0));
        assert_eq!((edges[1].at, edges[1].way), (730.0, 1.0));
    }

    #[test]
    fn what_stays_where_it_is() {
        let size = |w, h| Size { w, h };
        let at = |x, y| Point { x, y };
        let mut pull = Pull::new(Edges::parse("top-left"), size(400.0, 300.0));
        assert_eq!(pull.moves(size(380.0, 310.0)), at(20.0, -10.0));
        assert_eq!(pull.moves(size(380.0, 310.0)), at(0.0, 0.0));
        // Someone presses ⌥ now.
        pull.is_centered = true;
        assert_eq!(pull.moves(size(360.0, 320.0)), at(0.0, 0.0));
        assert_eq!(pull.moves(size(400.0, 300.0)), at(-20.0, 10.0));
        // What isn't dragged gets larger to the right and to the bottom.
        let mut pull = Pull::new(Edges::parse("right"), size(400.0, 300.0));
        assert_eq!(pull.moves(size(440.0, 330.0)), at(0.0, 0.0));
    }

    #[test]
    fn proportions() {
        let old = Size { w: 400.0, h: 200.0 };
        let to = |edges, w, h| scale(Edges::parse(edges), old, Size { w, h });
        assert_eq!(to("right", 600.0, 200.0), 1.5);
        assert_eq!(to("top", 400.0, 100.0), 0.5);
        assert_eq!(to("top-left", 440.0, 300.0), 1.5);
        assert_eq!(to("top-left", 200.0, 190.0), 0.5);
    }
}

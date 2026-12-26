//! Swiping from the bar at the bottom, as on a phone. The window follows the finger from the first
//! pixel, and gets smaller around it. Up puts it away, up and waiting shows all windows, and sideways
//! goes to the one that was used before, or back. Where it ends is decided by where the finger would
//! have come to rest, and the window goes there with the speed that it had. Until it is there, one can
//! grab it again.

use std::io;
use std::time::{Duration, Instant};

use byo::emitter::Emitter;
use byo_kit::out::val;

use crate::manager::Peek;
use crate::motion::{SOFT, Track, rubber};
use crate::views::{Shift, Speed};
use crate::window::{Mode, Point};
use crate::{Daemon, SWIPE};

/// Between windows that are next to each other
const GAP: f64 = 40.0;
/// How much smaller a window is once the finger has gone as far up as the window is high
const SHRINKS: f64 = 0.6;
/// How far one can pull where there is nothing: down, and to the sides
const DOWN: f64 = 40.0;
const SIDEWAYS: f64 = 120.0;
/// For how long a finger would have gone on, in seconds
const AHEAD: f64 = 0.2;
/// How far to the side it has to go for another window: a part of the screen, but not more than that
const FAR: f64 = 0.3;
const FAR_ENOUGH: f64 = 200.0;
/// How long a window takes to get where it goes
const SETTLES: Duration = Duration::from_millis(600);
/// How far a finger moves until a window that it has caught is where it would be otherwise
const CATCHES: f64 = 150.0;

/// Below menus, but in front of all windows
const CATCH_ORDER: &str = "690000";

/// What happens to the window when the finger is gone
#[derive(Debug, Clone, Copy, PartialEq)]
enum End {
    Stay,
    Home,
    /// The window before this one is at 1, and the one after it at -1.
    Side(isize),
}

/// `x` of a pose is how far a window is to the side, and `y` how far up the finger is.
#[derive(Debug)]
pub struct Swipe {
    seat: String,
    /// All windows that fill the screen. The one that was used last is the first, and at the right.
    order: Vec<String>,
    at: usize,
    /// Where the window was when the finger came
    base: Point,
    from: Point,
    pointer: Point,
    track: Track,
    /// What is different from that, as the window was on its way elsewhere
    rest: Option<Speed>,
    flight: Option<Flight>,
}

/// The finger is gone, and the window on its way.
#[derive(Debug, Clone, Copy)]
struct Flight {
    from: Point,
    speed: Point,
    since: Instant,
    /// It goes to the dock, from here.
    home: Option<Shift>,
}

fn end(pose: Point, speed: Point, width: f64, has_older: bool, has_newer: bool) -> End {
    let x = pose.x + speed.x * AHEAD;
    let up = pose.y + speed.y * AHEAD;
    let side = match x > 0.0 {
        true => has_older.then_some(1),
        false => has_newer.then_some(-1),
    };
    let is_far = x.abs() >= (width * FAR).min(FAR_ENOUGH);
    match side {
        Some(by) if is_far && x.abs() * 0.6 > up => End::Side(by),
        _ if up >= SWIPE => End::Home,
        _ => End::Stay,
    }
}

fn scale_at(up: f64, height: f64) -> f64 {
    1.0 - SHRINKS * (up / height).clamp(0.0, 1.0)
}

/// How fast the size changes if the finger has this speed
fn scale_speed(pose: Point, speed: Point, height: f64) -> f64 {
    match (0.0..height).contains(&pose.y) {
        true => -SHRINKS / height * speed.y,
        false => 0.0,
    }
}

impl Swipe {
    fn pose(&self, height: f64) -> Point {
        let x = self.base.x + self.pointer.x - self.from.x;
        let up = self.base.y + self.from.y - self.pointer.y;
        let up = if up < 0.0 { rubber(up, DOWN) } else { up };
        let has_other = match x > 0.0 {
            true => self.at + 1 < self.order.len(),
            false => self.at > 0,
        };
        if has_other {
            return Point { x, y: up };
        }
        // Further up, one moves it freely, such as to a side.
        let free = (up / (height * 0.2)).clamp(0.0, 1.0);
        let held = rubber(x, SIDEWAYS);
        Point {
            x: held + (x - held) * free,
            y: up,
        }
    }

    fn has_moved(&self) -> bool {
        self.pointer != self.from || self.base != Point::default() || self.rest.is_some()
    }

    fn is_held_by(&self, seat: &str) -> bool {
        self.flight.is_none() && self.seat == seat
    }
}

impl Daemon {
    /// Whether it is like an app on a phone
    fn fills_screen(&self, id: &str) -> bool {
        let window = &self.windows[id];
        matches!(window.mode, Mode::Maximized | Mode::Fullscreen)
            && window.parent.is_none()
            && !window.is_unlisted
    }

    fn swipe_order(&self, id: &str) -> Vec<String> {
        let mut order = vec![id.to_owned()];
        if self.fills_screen(id) {
            let others = self.stack.iter().rev();
            let others = others.filter(|w| *w != id && self.fills_screen(w));
            order.extend(others.cloned());
        }
        order
    }

    /// How high the window is that a finger moves
    fn swiped_height(&self, swipe: &Swipe) -> f64 {
        let window = self.windows.get(&swipe.order[swipe.at]);
        window.map_or(self.screen.h, |w| w.frame().size.h).max(1.0)
    }

    /// How far up a finger has moved the window that it has grabbed at the bar
    pub fn lifted(&self, seat: &str) -> f64 {
        match self.swipe.as_ref().filter(|s| s.is_held_by(seat)) {
            Some(swipe) => swipe.pose(self.swiped_height(swipe)).y,
            None => 0.0,
        }
    }

    /// Which of the windows that take part in a swipe this one is, or belongs to
    fn place_in_swipe(&self, id: &str) -> Option<usize> {
        let swipe = self.swipe.as_ref()?;
        if swipe.flight.is_some_and(|f| f.home.is_some()) {
            return None;
        }
        let i = swipe.order.iter().position(|w| self.is_in(id, w))?;
        let leader = self.windows.get(&swipe.order[i])?;
        // What is put away comes back, if it is next to this one. Its dialogs do, too.
        let is_away = self.windows[id].minimized;
        let comes = leader.minimized && i.abs_diff(swipe.at) <= 1;
        (!is_away || comes).then_some(i)
    }

    /// A finger shows it, or could with the next pixel.
    pub fn is_swiped(&self, id: &str) -> bool {
        self.place_in_swipe(id).is_some()
    }

    /// Where a window is while a finger swipes, and afterwards
    pub fn swipe_shift(&self, id: &str) -> Option<Shift> {
        let swipe = self.swipe.as_ref()?;
        let window = &self.windows[id];
        let Some(i) = self.place_in_swipe(id) else {
            // One sees the desktop behind what is swiped, and no other windows.
            let is_behind = swipe.flight.is_none()
                && swipe.has_moved()
                && !window.minimized
                && window.space == self.spaces.current;
            return is_behind.then(|| Shift {
                opacity: 0.0,
                ..Shift::default()
            });
        };
        let frame = self.windows[&swipe.order[i]].frame();
        if swipe.order[i] != id {
            let shift = self.swipe_shift(&swipe.order[i])?;
            return Some(shift.follow(frame, window.frame()));
        }
        let height = self.swiped_height(swipe);
        // Those that were used before are at the left.
        let far = swipe.at as f64 - i as f64;
        let place = |pose: Point| {
            let scale = scale_at(pose.y, height);
            Shift {
                x: pose.x + far * (self.screen.w * scale + GAP),
                // Its lower edge stays at the finger.
                y: frame.size.h * (1.0 - scale) / 2.0 - pose.y,
                scale,
                ..Shift::default()
            }
        };
        if let Some(flight) = &swipe.flight {
            let scale = scale_speed(flight.from, flight.speed, height);
            let speed = Speed {
                x: flight.speed.x + far * self.screen.w * scale,
                y: -frame.size.h * scale / 2.0 - flight.speed.y,
                scale,
            };
            return Some(Shift {
                speed: Some(speed),
                is_lifted: true,
                ..place(Point::default())
            });
        }
        let mut shift = Shift {
            is_direct: true,
            is_lifted: swipe.has_moved(),
            ..place(swipe.pose(height))
        };
        if let Some(rest) = swipe.rest.filter(|_| i == swipe.at) {
            let (x, y) = (
                swipe.pointer.x - swipe.from.x,
                swipe.pointer.y - swipe.from.y,
            );
            let left = (1.0 - x.hypot(y) / CATCHES).max(0.0);
            shift.x += rest.x * left;
            shift.y += rest.y * left;
            shift.scale += rest.scale * left;
        }
        Some(shift)
    }

    /// A finger is on the bar of a window that doesn't float. It may still be on its way from the
    /// last time.
    pub fn begin_swipe(&mut self, id: &str, seat: &str, at: Point) -> io::Result<()> {
        if self.swipe.as_ref().is_some_and(|s| s.flight.is_none()) {
            // Someone else swipes.
            return Ok(());
        }
        let now = Instant::now();
        let caught = self.catch(id, now);
        self.end_swipe()?;
        let (order, index, base, rest) =
            caught.unwrap_or_else(|| (self.swipe_order(id), 0, Point::default(), None));
        let mut track = Track::default();
        track.add(now, at);
        self.swipe = Some(Swipe {
            seat: seat.to_owned(),
            order,
            at: index,
            base,
            from: at,
            pointer: at,
            track,
            rest,
            flight: None,
        });
        Ok(())
    }

    /// Where a window is on its way: the others, its number, its pose, and what is different from that
    fn catch(&self, id: &str, now: Instant) -> Option<(Vec<String>, usize, Point, Option<Speed>)> {
        let swipe = self.swipe.as_ref()?;
        let flight = swipe.flight.as_ref()?;
        if swipe.order[swipe.at] != id {
            return None;
        }
        let time = now.saturating_duration_since(flight.since);
        let order = swipe.order.clone();
        let Some(from) = flight.home else {
            let after = |from, speed| SOFT.after(from, speed, time);
            let base = Point {
                x: after(flight.from.x, flight.speed.x),
                y: after(flight.from.y, flight.speed.y),
            };
            return Some((order, swipe.at, base, None));
        };
        let height = self.swiped_height(swipe);
        let to = self.at_dock(id);
        let speed = to.speed.unwrap_or_default();
        let is = |from: f64, to: f64, speed| to + SOFT.after(from - to, speed, time);
        let scale = is(from.scale, to.scale, speed.scale);
        let up = ((1.0 - scale) / SHRINKS).clamp(0.0, 1.0) * height;
        let rest = Speed {
            x: is(from.x, to.x, speed.x),
            y: is(from.y, to.y, speed.y) - (height * (1.0 - scale_at(up, height)) / 2.0 - up),
            scale: scale - scale_at(up, height),
        };
        Some((order, swipe.at, Point { x: 0.0, y: up }, Some(rest)))
    }

    /// Someone has pressed where the bar is while the window isn't there yet.
    pub fn catch_swipe(&mut self, seat: &str, at: Point) -> io::Result<()> {
        let Some(swipe) = &self.swipe else {
            return Ok(());
        };
        let id = swipe.order[swipe.at].clone();
        if !self.windows.contains_key(&id) {
            return self.end_swipe();
        }
        self.begin_swipe(&id, seat, at)?;
        if self.windows[&id].minimized {
            self.activate(&id, seat)?;
        }
        self.grab(&id, seat, None, None)?;
        if let Some(drag) = self.drags.get_mut(seat) {
            (drag.by_handle, drag.from) = (true, Some(at));
        }
        Ok(())
    }

    pub fn move_swipe(&mut self, seat: &str, to: Point) {
        if let Some(swipe) = self.swipe.as_mut().filter(|s| s.is_held_by(seat)) {
            swipe.pointer = to;
            swipe.track.add(Instant::now(), to);
        }
    }

    /// The finger is gone.
    pub fn release_swipe(&mut self, id: &str, seat: &str) -> io::Result<()> {
        let Some(swipe) = self.swipe.as_ref().filter(|s| s.is_held_by(seat)) else {
            return self.write_position(id);
        };
        let now = Instant::now();
        let height = self.swiped_height(swipe);
        let mut pose = swipe.pose(height);
        let speed = swipe.track.speed(now);
        let speed = Point {
            x: speed.x,
            y: -speed.y,
        };
        let has_moved = swipe.has_moved();
        let has_older = swipe.at + 1 < swipe.order.len();
        let end = end(pose, speed, self.screen.w, has_older, swipe.at > 0);
        let step = self.screen.w * scale_at(pose.y, height) + GAP;
        let shift = self.swipe_shift(id).unwrap_or_default();
        let Some(swipe) = self.swipe.as_mut().filter(|_| has_moved) else {
            self.swipe = None;
            return self.write_position(id);
        };
        let mut home = None;
        let mut target = None;
        match end {
            End::Stay => {}
            End::Home => home = Some(shift),
            End::Side(by) => {
                pose.x -= by as f64 * step;
                swipe.at = swipe
                    .at
                    .saturating_add_signed(by)
                    .min(swipe.order.len() - 1);
                target = Some(swipe.order[swipe.at].clone());
            }
        }
        swipe.flight = Some(Flight {
            from: pose,
            speed,
            since: now,
            home,
        });
        let catch = [
            val("class", "absolute left-0 bottom-0 w-full h-10"),
            val("order", CATCH_ORDER),
            val("events", "pointerdown"),
        ];
        Emitter::new(&mut self.out).frame(|em| em.upsert("view", "swipe-catch", &catch))?;
        if let Some(target) = target.filter(|t| self.windows.contains_key(t)) {
            return self.activate(&target, seat);
        }
        match home {
            Some(_) => self.go_home(id, seat, pose, speed),
            None => self.write_position(id),
        }
    }

    /// Put a window away with the speed that a finger had, and show the desktop.
    fn go_home(&mut self, id: &str, seat: &str, pose: Point, speed: Point) -> io::Result<()> {
        let height = self.windows[id].frame().size.h.max(1.0);
        let scale = scale_speed(pose, speed, height);
        let thrown = Speed {
            x: speed.x,
            y: -height * scale / 2.0 - speed.y,
            scale,
        };
        self.minimize(id, seat)?;
        if let Some(window) = self.windows.get_mut(id) {
            window.thrown = Some(thrown);
        }
        let current = self.spaces.current;
        if self.shown_in(current).next().is_some() {
            // Or else there would be another window that nobody has asked for.
            self.peek = Some(Peek {
                from: current,
                is_home: true,
            });
        }
        Ok(())
    }

    pub fn swipe_ends(&self) -> Option<Instant> {
        let flight = self.swipe.as_ref()?.flight.as_ref()?;
        Some(flight.since + SETTLES)
    }

    /// Everything is where it belongs, or something else moves the windows now.
    pub fn end_swipe(&mut self) -> io::Result<()> {
        let Some(swipe) = self.swipe.take() else {
            return Ok(());
        };
        let Some(flight) = swipe.flight else {
            return Ok(());
        };
        if flight.home.is_none() {
            for id in &swipe.order {
                // Those that were shown next to it don't fly to the dock again.
                if let Some(window) = self.windows.get_mut(id).filter(|w| w.minimized) {
                    window.is_gone = true;
                }
            }
        }
        Emitter::new(&mut self.out).frame(|em| em.destroy("view", "swipe-catch"))
    }

    /// The window that is being used is another one, so a swipe is over unless it led there.
    pub fn swipe_leads_to(&self, id: &str) -> bool {
        let Some(swipe) = &self.swipe else {
            return true;
        };
        self.is_in(id, &swipe.order[swipe.at])
    }

    /// Someone uses the bar at the bottom, or a window that has one, so one sees it for a while.
    pub fn show_handles(&mut self) -> io::Result<()> {
        if !self.look.has_handle {
            return Ok(());
        }
        self.handles_rest = Some(Instant::now() + RESTS);
        self.rest_handles(false)
    }

    pub fn rest_handles(&mut self, rests: bool) -> io::Result<()> {
        if rests {
            self.handles_rest = None;
        }
        for window in self.windows.values_mut().filter(|w| w.rests != rests) {
            window.rests = rests;
            if window.has_handle() {
                Emitter::new(&mut self.out).frame(|em| window.draw_controls(em))?;
            }
        }
        Ok(())
    }
}

/// How long the bar can be seen without being used
const RESTS: Duration = Duration::from_secs(3);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_a_swipe_ends() {
        let end = |x: f64, y: f64, speed: (f64, f64)| {
            let speed = Point {
                x: speed.0,
                y: speed.1,
            };
            end(Point { x, y }, speed, 1000.0, true, false)
        };
        // By where it is
        assert_eq!(end(0.0, 40.0, (0.0, 0.0)), End::Stay);
        assert_eq!(end(0.0, 200.0, (0.0, 0.0)), End::Home);
        assert_eq!(end(250.0, 10.0, (0.0, 0.0)), End::Side(1));
        // By how fast it was
        assert_eq!(end(0.0, 20.0, (0.0, 900.0)), End::Home);
        assert_eq!(end(0.0, 200.0, (0.0, -900.0)), End::Stay);
        assert_eq!(end(50.0, 5.0, (900.0, 0.0)), End::Side(1));
        assert_eq!(end(250.0, 5.0, (-900.0, 0.0)), End::Stay);
        // There is nothing on that side.
        assert_eq!(end(-400.0, 10.0, (0.0, 0.0)), End::Stay);
        // Rather up than sideways
        assert_eq!(end(250.0, 300.0, (0.0, 0.0)), End::Home);
    }
}

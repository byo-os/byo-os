//! Swiping from the bar at the bottom, which only windows in the full screen have. All that it does is
//! what one sees: up shows all windows, which get smaller as the finger goes up, and sideways goes to the
//! space there, which is right next to this one. The finger decides on one of both when it starts to move.
//! Where it would have come to rest says whether it was far enough. If not, everything goes back.

use std::io;
use std::time::{Duration, Instant};

use byo::emitter::Emitter;
use byo::protocol::{EventKind, Prop};
use byo_kit::motion::{STARTS, Track, is_far, lands, rubber};

use crate::views::{Shift, Speed};
use crate::window::Point;
use crate::{Daemon, point, prop};

/// How far up a finger has to go for all windows, and how much of the screen until they are where they belong
const UP: f64 = 80.0;
const PULLS: f64 = 0.4;
/// How far one can pull to the side where there is no other space
const SIDEWAYS: f64 = 120.0;
/// How long spaces take to get where they go
const SETTLES: Duration = Duration::from_millis(600);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Way {
    Up,
    Sideways,
}

#[derive(Debug)]
pub struct Swipe {
    /// The one with the bar
    pub window: String,
    seat: String,
    from: Point,
    pointer: Point,
    track: Track,
    way: Option<Way>,
}

/// A finger has let go of the spaces, which go on with the speed that they had.
#[derive(Debug, Clone, Copy)]
pub struct Thrown {
    speed: f64,
    until: Instant,
}

impl Swipe {
    /// How far to the side the finger is, and how far up
    fn moved(&self) -> Point {
        Point {
            x: self.pointer.x - self.from.x,
            y: self.from.y - self.pointer.y,
        }
    }
}

fn way(moved: Point) -> Option<Way> {
    match (moved.x.abs(), moved.y) {
        (side, up) if side.max(up) < STARTS => None,
        (side, up) if side > up => Some(Way::Sideways),
        _ => Some(Way::Up),
    }
}

/// How many spaces further a finger goes: 1 is the one at the right.
fn steps(x: f64, speed: f64, width: f64) -> isize {
    let x = lands(x, speed);
    match is_far(x, width) {
        true if x < 0.0 => 1,
        true => -1,
        false => 0,
    }
}

impl Daemon {
    /// A finger is on the bar of a window.
    pub fn begin_swipe(&mut self, id: &str, seat: &str, at: Point) -> io::Result<()> {
        let is_busy = self.swipe.is_some() || self.overview.is_some();
        let Some(window) = self.windows.get(id).filter(|_| !is_busy) else {
            return Ok(());
        };
        let mut track = Track::default();
        track.add(Instant::now(), at);
        self.swipe = Some(Swipe {
            window: id.to_owned(),
            seat: seat.to_owned(),
            from: at,
            pointer: at,
            track,
            way: None,
        });
        let handle = format!("{}-handle", window.prefix);
        Emitter::new(&mut self.out).frame(|em| em.message("capture", &handle, &[] as &[Prop]))
    }

    /// What the finger does that swipes. `None` if it is about something else.
    pub fn swipe_event(
        &mut self,
        kind: &EventKind,
        part: &str,
        props: &[Prop],
    ) -> io::Result<Option<bool>> {
        let Some(swipe) = &self.swipe else {
            return Ok(None);
        };
        // While all windows are shown, the window gets it before its bar does.
        let is_here = matches!(self.split(part), Some((_, "handle" | "root")));
        // Losing the capture isn't about any seat.
        let is_its = prop(props, "seat").is_none_or(|seat| seat == swipe.seat);
        if !is_here || !is_its {
            return Ok(None);
        }
        match kind {
            EventKind::PointerMove => self.move_swipe(point(props))?,
            EventKind::PointerUp => self.release_swipe(true)?,
            EventKind::LostPointerCapture => self.release_swipe(false)?,
            _ => return Ok(None),
        }
        Ok(Some(true))
    }

    fn move_swipe(&mut self, to: Point) -> io::Result<()> {
        let Some(swipe) = &mut self.swipe else {
            return Ok(());
        };
        swipe.pointer = to;
        swipe.track.add(Instant::now(), to);
        let starts = swipe.way.is_none();
        let moved = swipe.moved();
        swipe.way = swipe.way.or_else(|| way(moved));
        let (way, seat) = (swipe.way, swipe.seat.clone());
        if starts && way.is_some() {
            self.thrown = None;
        }
        if way != Some(Way::Up) {
            return Ok(());
        }
        if starts {
            self.pull_overview(&seat)?;
        }
        let height = self.screen(self.spaces.current).size.h;
        let part = moved.y / (height * PULLS).max(1.0);
        self.move_overview(part.clamp(0.0, 1.0))
    }

    /// The finger is gone. If `is_done` is false, something else has taken it away.
    pub fn release_swipe(&mut self, is_done: bool) -> io::Result<()> {
        let Some(swipe) = self.swipe.take() else {
            return Ok(());
        };
        let now = Instant::now();
        let (moved, speed) = (swipe.moved(), swipe.track.speed(now));
        match swipe.way {
            None => Ok(()),
            Some(Way::Up) => match is_done && lands(moved.y, -speed.y) >= UP {
                true => self.settle_overview(&swipe.seat),
                false => self.cancel_overview(&swipe.seat),
            },
            Some(Way::Sideways) => {
                self.thrown = Some(Thrown {
                    speed: speed.x,
                    until: now + SETTLES,
                });
                let width = self.screen(self.spaces.current).size.w;
                match steps(moved.x, speed.x, width) {
                    by if is_done && by != 0 => self.step_space(by, &swipe.seat),
                    _ => Ok(()),
                }
            }
        }
    }

    /// Something else moves the windows now.
    pub fn end_swipe(&mut self) {
        self.swipe = None;
    }

    /// Where a window is while a finger moves all spaces, if it would be at `shift` otherwise
    pub fn slid(&self, shift: Shift) -> Shift {
        if self.has_several() {
            // They would be on the screen next to it on the way.
            return shift;
        }
        let sideways = self.swipe.as_ref();
        if let Some(swipe) = sideways.filter(|s| s.way == Some(Way::Sideways)) {
            let x = swipe.moved().x;
            let by = if x < 0.0 { 1 } else { -1 };
            let x = match self.space_beside(by) {
                Some(_) => x,
                None => rubber(x, SIDEWAYS),
            };
            return Shift {
                x: shift.x + x,
                is_direct: true,
                ..shift
            };
        }
        let speed = self.thrown.map(|thrown| Speed {
            x: thrown.speed,
            ..Speed::default()
        });
        Shift {
            speed: speed.or(shift.speed),
            ..shift
        }
    }

    pub fn swipe_ends(&self) -> Option<Instant> {
        self.thrown.map(|thrown| thrown.until)
    }

    pub fn wake_swipe(&mut self, now: Instant) {
        self.thrown = self.thrown.filter(|thrown| thrown.until > now);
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
        let windows = self.windows.values_mut().filter(|w| w.phone.is_none());
        for window in windows.filter(|w| w.rests != rests) {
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
    fn which_way_a_finger_goes() {
        let way = |x: f64, y: f64| way(Point { x, y });
        assert_eq!(way(5.0, 5.0), None);
        assert_eq!(way(5.0, 12.0), Some(Way::Up));
        assert_eq!(way(-20.0, 12.0), Some(Way::Sideways));
        // There is nothing below it.
        assert_eq!(way(3.0, -50.0), None);
    }

    #[test]
    fn how_far_a_finger_goes() {
        assert_eq!(steps(100.0, 0.0, 1000.0), 0);
        assert_eq!(steps(250.0, 0.0, 1000.0), -1);
        assert_eq!(steps(-250.0, 0.0, 1000.0), 1);
        // By how fast it was
        assert_eq!(steps(-50.0, -900.0, 1000.0), 1);
        assert_eq!(steps(250.0, -900.0, 1000.0), 0);
    }
}

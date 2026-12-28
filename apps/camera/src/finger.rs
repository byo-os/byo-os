//! Swiping over the picture, or over the names of the modes, to get to the next mode.

use byo::Prop;
use byo_kit::device;
use byo_kit::motion::{Point, STARTS, Track, is_far, lands, rubber};
use byo_kit::out::val;
use byo_kit::props::{get, number};

use super::{App, Mode, draw};

pub struct Swipe {
    pointer: String,
    from: Point,
    at: Point,
    track: Track,
    /// It is clear that this is a swipe. Otherwise, it never becomes one if this is `false`.
    is_one: Option<bool>,
}

impl App {
    /// How far a finger has moved the names of the modes
    pub fn moved(&self) -> f64 {
        let Some(swipe) = self.swipe.as_ref().filter(|s| s.is_one == Some(true)) else {
            return 0.0;
        };
        let far = self.along(Point {
            x: swipe.at.x - swipe.from.x,
            y: swipe.at.y - swipe.from.y,
        });
        let has_next = match far < 0.0 {
            true => self.mode.at() + 1 < Mode::ALL.len(),
            false => self.mode.at() > 0,
        };
        match has_next {
            // It doesn't go further than to the next one.
            true => rubber(far, draw::MODE_SIZE * 1.5),
            false => rubber(far, draw::MODE_SIZE / 3.0),
        }
    }

    /// The part of it that goes where the names are, which are above each other if a phone is held sideways
    fn along(&self, way: Point) -> f64 {
        if self.is_sideways() { way.y } else { way.x }
    }

    pub fn finger(&mut self, id: &str, kind: &str, props: &[Prop]) -> bool {
        let pointer = get(props, "pointer-id").unwrap_or_default();
        // The place itself moves, so where it is on the screen counts.
        let of = |name| number(props, name).unwrap_or(0.0);
        let at = Point {
            x: of("client-x"),
            y: of("client-y"),
        };
        if kind == "pointerdown" {
            // There are other ways to do that with a mouse.
            if self.swipe.is_none() && self.is_free() && device::is_finger("w", props) {
                let mut track = Track::default();
                track.add(self.now, at);
                self.swipe = Some(Swipe {
                    pointer: pointer.to_owned(),
                    from: at,
                    at,
                    track,
                    is_one: None,
                });
            }
            return false;
        }
        let Some(mut swipe) = self.swipe.take_if(|s| s.pointer == pointer) else {
            return false;
        };
        let was_one = swipe.is_one == Some(true);
        match kind {
            "pointermove" => {
                swipe.at = at;
                swipe.track.add(self.now, at);
                let way = Point {
                    x: at.x - swipe.from.x,
                    y: at.y - swipe.from.y,
                };
                if swipe.is_one.is_none() && way.x.hypot(way.y) >= STARTS {
                    let along = self.along(way).abs();
                    let is_one = along > way.x.abs().min(way.y.abs());
                    if is_one {
                        let pointer = [val("pointer-id", pointer)];
                        self.page(|page| page.message("capture", id, &pointer));
                    }
                    swipe.is_one = Some(is_one);
                }
                self.swipe = Some(swipe);
            }
            "pointerup" if was_one => {
                let way = Point {
                    x: swipe.at.x - swipe.from.x,
                    y: swipe.at.y - swipe.from.y,
                };
                let speed = self.along(swipe.track.speed(self.now));
                let end = lands(self.along(way), speed);
                if is_far(end, draw::MODE_SIZE * 2.0) {
                    let now = self.mode.at();
                    let next = match end < 0.0 {
                        true => now + 1,
                        false => now.wrapping_sub(1),
                    };
                    if let Some((mode, ..)) = Mode::ALL.get(next) {
                        self.set_mode(*mode);
                    }
                }
            }
            _ => {}
        }
        let is_one = self.swipe.as_ref().is_some_and(|s| s.is_one == Some(true));
        if is_one || was_one {
            self.draw();
        }
        is_one || was_one
    }
}

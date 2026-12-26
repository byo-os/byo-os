//! How the map moves: with fingers, and by itself afterwards. All times are seconds.

use crate::geo::{Camera, Point};

/// How fast it gets slower after it was let go
const SLOWS: f64 = 0.325;
/// How fast it gets to another zoom
const NEARS: f64 = 0.07;
/// How long it takes to go to another place
const FLIGHT: f64 = 0.45;
/// Slower than this, in pixels per second, it stops.
const SLOWEST: f64 = 12.0;
const FASTEST: f64 = 6000.0;
/// Only how it was moved in this time counts when it is let go.
const RECENT: f64 = 0.1;
/// Beyond this many times the window, it doesn't fly, as nobody would see where.
const FAR: f64 = 4.0;

type At = (f64, f64);

#[derive(Debug, Clone, PartialEq)]
enum Motion {
    Still,
    /// The pointer holds it. Where it was, and when
    Dragged(Vec<(f64, At)>),
    /// Fingers hold it: where they and it were at first.
    Pinched {
        from: At,
        was: Camera,
    },
    Coasting {
        speed: At,
        last: Option<f64>,
    },
    /// To another zoom around a point
    Zooming {
        goal: f64,
        at: At,
        last: Option<f64>,
    },
    Flying {
        from: Camera,
        to: Camera,
        began: Option<f64>,
    },
}

pub struct Mover {
    pub camera: Camera,
    pub size: At,
    /// The highest zoom
    pub most: f64,
    /// Whether it may move by itself
    pub has_motion: bool,
    motion: Motion,
}

/// Beyond the limits, it follows the fingers less and less.
fn stretch(zoom: f64, (least, most): (f64, f64)) -> f64 {
    let within = zoom.clamp(least, most);
    within + (zoom - within) * 0.3
}

impl Mover {
    pub fn new(camera: Camera) -> Self {
        Self {
            camera,
            size: (0.0, 0.0),
            most: 19.0,
            has_motion: true,
            motion: Motion::Still,
        }
    }

    fn limits(&self) -> (f64, f64) {
        let least = Camera::least(self.size);
        (least, self.most.max(least))
    }

    fn put(&mut self, camera: Camera) {
        self.camera = camera.within(self.size);
    }

    pub fn resize(&mut self, size: At) {
        self.size = size;
        let (least, most) = self.limits();
        self.camera.zoom = self.camera.zoom.clamp(least, most);
        self.put(self.camera);
        if let Motion::Flying { to, .. } = &mut self.motion {
            to.zoom = to.zoom.clamp(least, most);
            *to = to.within(size);
        }
    }

    /// Whether the next frame is different by itself
    pub fn goes_on(&self) -> bool {
        use Motion::*;
        matches!(
            self.motion,
            Coasting { .. } | Zooming { .. } | Flying { .. }
        )
    }

    pub fn is_dragged(&self) -> bool {
        matches!(self.motion, Motion::Dragged(_))
    }

    /// Where it will be, as far as that is known: tiles on the way there aren't worth loading.
    pub fn goal(&self) -> Camera {
        match &self.motion {
            Motion::Flying { to, .. } => *to,
            Motion::Zooming { goal, at, .. } => {
                let camera = self.camera.zoomed(*goal, *at, *at, self.size);
                camera.within(self.size)
            }
            _ => self.camera,
        }
    }

    // The pointer

    pub fn grab(&mut self, at: At, now: f64) {
        self.motion = Motion::Dragged(vec![(now, at)]);
    }

    pub fn drag(&mut self, at: At, now: f64) {
        let Motion::Dragged(places) = &mut self.motion else {
            return;
        };
        let last = places.last().map_or(at, |(_, at)| *at);
        places.retain(|(time, _)| now - time < RECENT);
        places.push((now, at));
        self.put(self.camera.moved((at.0 - last.0, at.1 - last.1)));
    }

    /// It goes on for a bit if it was fast.
    pub fn release(&mut self, now: f64) {
        let Motion::Dragged(places) = std::mem::replace(&mut self.motion, Motion::Still) else {
            return;
        };
        let mut recent = places.iter().filter(|(time, _)| now - time < RECENT);
        let (Some(first), Some(last)) = (recent.next(), recent.next_back()) else {
            return;
        };
        let time = (last.0 - first.0).max(0.008);
        let speed = |from: f64, to: f64| ((to - from) / time).clamp(-FASTEST, FASTEST);
        let speed = (speed(first.1.0, last.1.0), speed(first.1.1, last.1.1));
        if self.has_motion && speed.0.hypot(speed.1) > 10.0 * SLOWEST {
            self.motion = Motion::Coasting { speed, last: None };
        }
    }

    pub fn stop(&mut self) {
        self.motion = Motion::Still;
    }

    pub fn move_by(&mut self, by: At) {
        self.motion = Motion::Still;
        self.put(self.camera.moved(by));
    }

    // Fingers

    pub fn pinch(&mut self, at: At) {
        self.motion = Motion::Pinched {
            from: at,
            was: self.camera,
        };
    }

    /// `scale` is since they came.
    pub fn pinch_to(&mut self, scale: f64, at: At) {
        let Motion::Pinched { from, was } = self.motion else {
            return;
        };
        let zoom = stretch(was.zoom + scale.max(1e-6).log2(), self.limits());
        self.put(was.zoomed(zoom, from, at, self.size));
    }

    pub fn end_pinch(&mut self, at: At) {
        if !matches!(self.motion, Motion::Pinched { .. }) {
            return;
        }
        self.motion = Motion::Still;
        let (least, most) = self.limits();
        let goal = self.camera.zoom.clamp(least, most);
        if goal != self.camera.zoom {
            self.zoom_to(goal, at);
        }
    }

    // By itself

    /// Several of these, such as the steps of a wheel, add up.
    pub fn zoom_by(&mut self, by: f64, at: At) {
        let zoom = match self.motion {
            Motion::Zooming { goal, .. } => goal,
            _ => self.camera.zoom,
        };
        self.zoom_to(zoom + by, at);
    }

    /// The next whole one in a direction, with which tiles are as sharp as they can be
    pub fn zoom_step(&mut self, is_in: bool, at: At) {
        let zoom = self.goal().zoom;
        let next = match is_in {
            true => (zoom + 0.1).floor() + 1.0,
            false => (zoom - 0.1).ceil() - 1.0,
        };
        self.zoom_to(next, at);
    }

    pub fn zoom_to(&mut self, goal: f64, at: At) {
        let (least, most) = self.limits();
        let goal = goal.clamp(least, most);
        if !self.has_motion {
            self.motion = Motion::Still;
            return self.put(self.camera.zoomed(goal, at, at, self.size));
        }
        let last = match self.motion {
            Motion::Zooming { last, .. } => last,
            _ => None,
        };
        self.motion = Motion::Zooming { goal, at, last };
    }

    pub fn go(&mut self, to: Camera) {
        let (least, most) = self.limits();
        let zoom = to.zoom.clamp(least, most);
        // The shorter way around the world
        let x = to.x + (self.camera.x - to.x).round();
        let to = Camera { x, zoom, ..to }.within(self.size);
        let point = Point { x: to.x, y: to.y };
        let (x, y) = self.camera.to_screen(point, self.size);
        let way = (x - self.size.0 / 2.0).hypot(y - self.size.1 / 2.0);
        let is_far = way > FAR * self.size.0.max(self.size.1);
        if !self.has_motion || is_far || (to.zoom - self.camera.zoom).abs() > 5.0 {
            self.motion = Motion::Still;
            self.camera = to;
            return;
        }
        self.motion = Motion::Flying {
            from: self.camera,
            to,
            began: None,
        };
    }

    /// Go on to what is shown at `time`. Without one, nobody sees it, and it is there at once.
    pub fn frame(&mut self, time: Option<f64>) {
        let Some(time) = time else {
            let goal = self.goal();
            if self.goes_on() {
                self.motion = Motion::Still;
                self.camera = goal;
            }
            return;
        };
        let since = |last: &mut Option<f64>| {
            let passed = last.map_or(1.0 / 60.0, |last| time - last);
            *last = Some(time);
            passed.clamp(0.0, 0.25)
        };
        let old = self.camera;
        match &mut self.motion {
            Motion::Coasting { speed, last } => {
                let slower = (-since(last) / SLOWS).exp();
                let way = SLOWS * (1.0 - slower);
                let by = (speed.0 * way, speed.1 * way);
                *speed = (speed.0 * slower, speed.1 * slower);
                let is_over = speed.0.hypot(speed.1) < SLOWEST;
                self.put(old.moved(by));
                if is_over {
                    self.motion = Motion::Still;
                }
            }
            Motion::Zooming { goal, at, last } => {
                let (goal, at) = (*goal, *at);
                let rest = (old.zoom - goal) * (-since(last) / NEARS).exp();
                let is_over = rest.abs() < 0.002;
                let zoom = if is_over { goal } else { goal + rest };
                self.put(old.zoomed(zoom, at, at, self.size));
                if is_over {
                    self.motion = Motion::Still;
                }
            }
            Motion::Flying { from, to, began } => {
                let part = (time - *began.get_or_insert(time)) / FLIGHT;
                let part = part.clamp(0.0, 1.0);
                let part = part * part * (3.0 - 2.0 * part);
                let (from, to) = (*from, *to);
                if part >= 1.0 {
                    self.camera = to;
                    self.motion = Motion::Still;
                    return;
                }
                let along = |from: f64, to: f64| from + (to - from) * part;
                self.put(Camera {
                    x: along(from.x, to.x),
                    y: along(from.y, to.y),
                    zoom: along(from.zoom, to.zoom),
                });
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mover() -> Mover {
        let mut mover = Mover::new(Camera {
            x: 0.5,
            y: 0.5,
            zoom: 5.0,
        });
        mover.resize((800.0, 600.0));
        mover
    }

    /// Until it is still. Returns how many frames that took.
    fn run(mover: &mut Mover) -> usize {
        for i in 0..1000 {
            if !mover.goes_on() {
                return i;
            }
            mover.frame(Some(10.0 + i as f64 / 60.0));
        }
        panic!("it never stops");
    }

    #[test]
    fn dragging_and_letting_go() {
        let mut mover = mover();
        let held = mover.camera.to_world((100.0, 100.0), mover.size);
        mover.grab((100.0, 100.0), 0.0);
        for i in 1..=10 {
            let i = f64::from(i);
            mover.drag((100.0 + 10.0 * i, 100.0), i * 0.01);
        }
        let (x, y) = mover.camera.to_screen(held, mover.size);
        assert!((x - 200.0).abs() < 1e-6 && (y - 100.0).abs() < 1e-6);
        mover.release(0.1);
        assert!(mover.goes_on());
        run(&mut mover);
        // 1000 pixels per second
        let (x, _) = mover.camera.to_screen(held, mover.size);
        assert!((x - 200.0 - 1000.0 * SLOWS).abs() < 10.0, "{x}");

        // Not if it was held still at the end
        mover.grab((0.0, 0.0), 1.0);
        mover.drag((100.0, 0.0), 1.01);
        mover.release(2.0);
        assert!(!mover.goes_on());
    }

    #[test]
    fn fingers() {
        let mut mover = mover();
        let held = mover.camera.to_world((300.0, 200.0), mover.size);
        mover.pinch((300.0, 200.0));
        mover.pinch_to(2.0, (320.0, 220.0));
        assert!((mover.camera.zoom - 6.0).abs() < 1e-9);
        let (x, y) = mover.camera.to_screen(held, mover.size);
        assert!((x - 320.0).abs() < 1e-6 && (y - 220.0).abs() < 1e-6);
        mover.end_pinch((320.0, 220.0));
        assert!(!mover.goes_on());

        // Too large: it follows less, and goes back.
        mover.pinch((300.0, 200.0));
        mover.pinch_to(2f64.powi(20), (300.0, 200.0));
        assert!(mover.camera.zoom > 19.0 && mover.camera.zoom < 22.0);
        mover.end_pinch((300.0, 200.0));
        assert!(run(&mut mover) > 3);
        assert_eq!(mover.camera.zoom, 19.0);
    }

    #[test]
    fn steps() {
        let mut mover = mover();
        let at = (10.0, 10.0);
        mover.zoom_step(true, at);
        mover.zoom_step(true, at);
        assert_eq!(mover.goal().zoom, 7.0);
        let held = mover.camera.to_world(at, mover.size);
        run(&mut mover);
        assert_eq!(mover.camera.zoom, 7.0);
        let (x, y) = mover.camera.to_screen(held, mover.size);
        assert!((x - 10.0).abs() < 1e-3 && (y - 10.0).abs() < 1e-3);
        mover.zoom_by(-0.4, at);
        run(&mut mover);
        mover.zoom_step(false, at);
        assert_eq!(mover.goal().zoom, 6.0);
        mover.has_motion = false;
        mover.zoom_by(-100.0, at);
        assert!(!mover.goes_on());
        assert_eq!(mover.camera.zoom, Camera::least(mover.size));
    }

    #[test]
    fn flights() {
        let mut mover = mover();
        let near = Camera {
            x: 0.51,
            y: 0.49,
            zoom: 6.0,
        };
        // The same place, seen from another copy of the world
        mover.go(Camera { x: 7.51, ..near });
        assert!((mover.goal().x - near.x).abs() < 1e-9, "the shorter way");
        assert!(run(&mut mover) > 10);
        assert!((mover.camera.x - near.x).abs() < 1e-9);
        assert_eq!(mover.camera.zoom, 6.0);
        mover.go(Camera {
            x: 0.1,
            y: 0.2,
            zoom: 6.0,
        });
        assert!(!mover.goes_on(), "too far to fly");
        mover.go(Camera {
            zoom: 7.0,
            ..mover.camera
        });
        mover.frame(None);
        assert_eq!(mover.camera.zoom, 7.0);
    }
}

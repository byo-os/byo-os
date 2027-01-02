//! How the map moves: with fingers, and by itself afterwards. All times are seconds.

use crate::geo::{AROUND_AREA, Area, Camera, Point};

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

/// How many degrees the map is turned and tilted with each pixel that the pointer moves
const TURNS: f64 = 0.4;
const TILTS: f64 = 0.3;
/// Fingers that zoom always turn a bit, too, which doesn't count, in degrees.
const UNSTEADY: f64 = 10.0;
/// If it is almost north that is at the top, it becomes that.
const ALMOST: f64 = 6.0;

/// Closer to the middle of the compass than this, one can't say in which direction, in pixels.
const INNER: f64 = 4.0;
/// How far the pointer may move for a click on it
const STILL: f64 = 4.0;

type At = (f64, f64);

/// Someone holds the compass. All places are from its middle.
pub struct Spin {
    from: At,
    /// Where the pointer was last, going around to the right
    angle: Option<f64>,
    turned: f64,
    /// It hasn't moved yet.
    pub is_click: bool,
}

impl Spin {
    pub fn new(at: At) -> Self {
        Self {
            from: at,
            angle: Self::angle(at),
            turned: 0.0,
            is_click: true,
        }
    }

    fn angle((x, y): At) -> Option<f64> {
        (x.hypot(y) >= INNER).then(|| y.atan2(x).to_degrees())
    }

    /// Returns how far it was turned to the right in all, in degrees, which can be more than once around.
    pub fn turn(&mut self, at: At) -> Option<f64> {
        let far = (at.0 - self.from.0).hypot(at.1 - self.from.1);
        if self.is_click && far < STILL {
            return None;
        }
        self.is_click = false;
        let now = Self::angle(at)?;
        let last = self.angle.replace(now).unwrap_or(now);
        self.turned += (now - last + 180.0).rem_euclid(360.0) - 180.0;
        Some(self.turned)
    }
}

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
    /// The pointer turns and tilts it: where they were at first.
    Turned {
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

/// What should be in the middle of the part that nothing covers
#[derive(Debug, Clone, Copy, PartialEq)]
enum Aim {
    Place(Camera),
    /// Also how far it is turned and tilted
    Exactly(Camera),
    /// All of it, how close at most, and how many pixels there are around it
    Area(Area, f64, f64),
}

pub struct Mover {
    /// What is in the middle of the window, which something can cover
    pub camera: Camera,
    pub size: At,
    /// How much is covered at the top, right, bottom and left
    cover: [f64; 4],
    /// Until someone moves the map
    aim: Option<Aim>,
    /// Nobody has seen it anywhere yet.
    is_fresh: bool,
    /// The highest zoom
    pub most: f64,
    /// Whether it may move by itself
    pub has_motion: bool,
    /// Whether it can be turned and tilted, which needs a GPU
    pub can_turn: bool,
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
            cover: [0.0; 4],
            aim: Some(Aim::Place(camera)),
            is_fresh: true,
            most: 19.0,
            has_motion: true,
            can_turn: false,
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
        if let Some(aimed) = self.aim.map(|aim| self.aimed(aim)) {
            match &mut self.motion {
                Motion::Flying { to, .. } => {
                    *to = aimed;
                    return;
                }
                Motion::Still => {
                    self.camera = aimed;
                    return;
                }
                _ => {}
            }
        }
        self.camera.zoom = self.camera.zoom.clamp(least, most);
        self.put(self.camera);
    }

    /// Something covers the map at its edges. What someone looks at stays in the middle of the rest.
    pub fn cover(&mut self, cover: [f64; 4]) {
        if cover == self.cover {
            return;
        }
        self.cover = cover;
        let Some(aimed) = self.aim.map(|aim| self.aimed(aim)) else {
            return;
        };
        match self.motion {
            Motion::Still if self.is_fresh => self.camera = aimed,
            Motion::Still | Motion::Flying { .. } => self.go(aimed),
            _ => {}
        }
    }

    /// How large the part is that nothing covers
    fn free(&self) -> At {
        let [top, right, bottom, left] = self.cover;
        let free = |size: f64, covered: f64| (size - covered).max(1.0);
        (
            free(self.size.0, left + right),
            free(self.size.1, top + bottom),
        )
    }

    /// Where its middle is
    pub fn middle(&self) -> At {
        let [top, .., left] = self.cover;
        let free = self.free();
        (left + free.0 / 2.0, top + free.1 / 2.0)
    }

    /// From the middle of the window to that one
    fn offset(&self) -> At {
        if self.size.0 < 1.0 || self.size.1 < 1.0 {
            return (0.0, 0.0);
        }
        let middle = self.middle();
        (middle.0 - self.size.0 / 2.0, middle.1 - self.size.1 / 2.0)
    }

    fn aimed(&self, aim: Aim) -> Camera {
        let camera = match aim {
            Aim::Place(camera) => {
                let Camera { bearing, pitch, .. } = self.goal();
                Camera {
                    bearing,
                    pitch,
                    ..camera
                }
            }
            Aim::Exactly(camera) => Camera {
                bearing: if self.can_turn { camera.bearing } else { 0.0 },
                pitch: if self.can_turn { camera.pitch } else { 0.0 },
                ..camera
            },
            // All of something is best seen from above.
            Aim::Area(area, most, around) => Camera::showing_with(area, self.free(), most, around),
        };
        let (least, most) = self.limits();
        let zoom = camera.zoom.clamp(least, most);
        // The copy of the world that is the closest
        let x = camera.x + (self.camera.x - camera.x).round();
        let camera = Camera { x, zoom, ..camera };
        let (x, y) = (self.size.0 / 2.0, self.size.1 / 2.0);
        let by = self.offset();
        let aimed = camera.dragged((x, y), (x + by.0, y + by.1), self.size);
        aimed.within(self.size)
    }

    /// What is, or will be, in the middle of the part that nothing covers
    pub fn seen(&self) -> Camera {
        let (x, y) = (self.size.0 / 2.0, self.size.1 / 2.0);
        let by = self.offset();
        self.goal().dragged((x + by.0, y + by.1), (x, y), self.size)
    }

    /// The corners of that part: at the top left, and at the bottom right
    pub fn corners(&self) -> (At, At) {
        let [top, right, bottom, left] = self.cover;
        ((left, top), (self.size.0 - right, self.size.1 - bottom))
    }

    /// Whether something is in that part
    pub fn shows(&self, point: Point) -> bool {
        let at = self.camera.to_screen_near(point, self.size);
        let (from, to) = self.corners();
        (from.0..to.0).contains(&at.0) && (from.1..to.1).contains(&at.1)
    }

    /// Go there, so that it is in the middle of that part.
    pub fn look_at(&mut self, camera: Camera) {
        self.aim_at(Aim::Place(camera));
    }

    /// The same, turned and tilted like that, as soon as this is possible
    pub fn look_from(&mut self, camera: Camera) {
        self.aim_at(Aim::Exactly(camera));
    }

    /// Whoever draws it can turn it now.
    pub fn allow_turning(&mut self) {
        self.can_turn = true;
        if let (Some(aim @ Aim::Exactly(_)), Motion::Still) = (self.aim, &self.motion) {
            self.camera = self.aimed(aim);
        }
    }

    /// Show all of it in that part.
    pub fn show(&mut self, area: Area, most: f64) {
        self.show_with(area, most, AROUND_AREA);
    }

    /// The same, with at least so many pixels at each side
    pub fn show_with(&mut self, area: Area, most: f64, around: f64) {
        self.aim_at(Aim::Area(area, most, around));
    }

    fn aim_at(&mut self, aim: Aim) {
        self.aim = Some(aim);
        self.go(self.aimed(aim));
        if self.size.0 >= 1.0 {
            self.is_fresh = false;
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

    /// Whether the pointer has it, to move or to turn it
    pub fn is_held(&self) -> bool {
        matches!(self.motion, Motion::Dragged(_) | Motion::Turned { .. })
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
        self.aim = None;
        self.motion = Motion::Dragged(vec![(now, at)]);
    }

    pub fn drag(&mut self, at: At, now: f64) {
        let Motion::Dragged(places) = &mut self.motion else {
            return;
        };
        let last = places.last().map_or(at, |(_, at)| *at);
        places.retain(|(time, _)| now - time < RECENT);
        places.push((now, at));
        self.put(self.camera.dragged(last, at, self.size));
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

    /// The pointer turns it to the side, and tilts it up and down.
    pub fn grab_to_turn(&mut self, at: At) {
        self.aim = None;
        self.motion = Motion::Turned {
            from: at,
            was: self.camera,
        };
    }

    /// It was grabbed at the compass, which has been turned so far to the right since then, in degrees.
    pub fn spin(&mut self, turned: f64) {
        if let Motion::Turned { was, .. } = self.motion {
            let bearing = was.bearing - turned;
            self.put(was.turned(bearing, was.pitch, self.middle(), self.size));
        }
    }

    pub fn end_spin(&mut self) {
        if matches!(self.motion, Motion::Turned { .. }) {
            self.motion = Motion::Still;
            self.snap_to_north();
        }
    }

    fn snap_to_north(&mut self) {
        if self.camera.bearing != 0.0 && self.camera.bearing.abs() < ALMOST {
            self.turn_to(0.0, self.camera.pitch);
        }
    }

    pub fn turn_with(&mut self, at: At) {
        let Motion::Turned { from, was } = self.motion else {
            return;
        };
        let bearing = was.bearing + (at.0 - from.0) * TURNS;
        let pitch = was.pitch - (at.1 - from.1) * TILTS;
        self.put(was.turned(bearing, pitch, self.middle(), self.size));
    }

    /// Several of these add up. The first number is to the right, and the second one to the horizon, in degrees.
    pub fn turn_by(&mut self, bearing: f64, pitch: f64) {
        if !self.can_turn {
            return;
        }
        let goal = self.goal();
        self.turn_to(goal.bearing + bearing, goal.pitch + pitch);
    }

    pub fn turn_to(&mut self, bearing: f64, pitch: f64) {
        self.aim = None;
        let to = self.goal().turned(bearing, pitch, self.middle(), self.size);
        self.go(to);
    }

    /// It can't be turned any more.
    pub fn flatten(&mut self) {
        self.can_turn = false;
        self.motion = Motion::Still;
        let flat = self.camera.turned(0.0, 0.0, self.middle(), self.size);
        self.put(flat);
    }

    pub fn move_by(&mut self, by: At) {
        self.aim = None;
        self.motion = Motion::Still;
        self.put(self.camera.moved(by));
    }

    // Fingers

    pub fn pinch(&mut self, at: At) {
        self.aim = None;
        self.motion = Motion::Pinched {
            from: at,
            was: self.camera,
        };
    }

    /// Both are since they came: how much larger it is, and how far it is turned to the right.
    pub fn pinch_to(&mut self, scale: f64, turned: f64, at: At) {
        let Motion::Pinched { from, was } = self.motion else {
            return;
        };
        let zoom = stretch(was.zoom + scale.max(1e-6).log2(), self.limits());
        let by = turned.signum() * (turned.abs() - UNSTEADY).max(0.0);
        let by = if self.can_turn { by } else { 0.0 };
        let bearing = (was.bearing - by + 180.0).rem_euclid(360.0) - 180.0;
        let new = Camera {
            zoom,
            bearing,
            ..was
        };
        self.put(was.held(new, from, at, self.size));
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
        } else {
            self.snap_to_north();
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
        self.aim = None;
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

    fn go(&mut self, to: Camera) {
        let (least, most) = self.limits();
        let zoom = to.zoom.clamp(least, most);
        // The shorter way around the world
        let x = to.x + (self.camera.x - to.x).round();
        let bearing = self.camera.bearing;
        // The shorter way to turn, too
        let bearing = bearing + (to.bearing - bearing + 180.0).rem_euclid(360.0) - 180.0;
        let to = Camera {
            x,
            zoom,
            bearing,
            ..to
        }
        .within(self.size);
        let point = Point { x: to.x, y: to.y };
        let (x, y) = self.camera.to_screen(point, self.size);
        let way = (x - self.size.0 / 2.0).hypot(y - self.size.1 / 2.0);
        let is_far = way > FAR * self.size.0.max(self.size.1);
        if !self.has_motion || is_far || (to.zoom - self.camera.zoom).abs() > 5.0 {
            self.motion = Motion::Still;
            self.camera = to.upright();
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
                self.camera = goal.upright();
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
                    self.camera = to.upright();
                    self.motion = Motion::Still;
                    return;
                }
                let along = |from: f64, to: f64| from + (to - from) * part;
                self.put(Camera {
                    x: along(from.x, to.x),
                    y: along(from.y, to.y),
                    zoom: along(from.zoom, to.zoom),
                    bearing: along(from.bearing, to.bearing),
                    pitch: along(from.pitch, to.pitch),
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
            ..Camera::default()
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
        mover.pinch_to(2.0, 0.0, (320.0, 220.0));
        assert!((mover.camera.zoom - 6.0).abs() < 1e-9);
        let (x, y) = mover.camera.to_screen(held, mover.size);
        assert!((x - 320.0).abs() < 1e-6 && (y - 220.0).abs() < 1e-6);
        mover.end_pinch((320.0, 220.0));
        assert!(!mover.goes_on());

        // Too large: it follows less, and goes back.
        mover.pinch((300.0, 200.0));
        mover.pinch_to(2f64.powi(20), 0.0, (300.0, 200.0));
        assert!(mover.camera.zoom > 19.0 && mover.camera.zoom < 22.0);
        mover.end_pinch((300.0, 200.0));
        assert!(run(&mut mover) > 3);
        assert_eq!(mover.camera.zoom, 19.0);
    }

    #[test]
    fn turning() {
        let mut mover = mover();
        mover.turn_by(15.0, 10.0);
        assert!(!mover.goes_on(), "only with a GPU");
        mover.can_turn = true;
        mover.turn_by(15.0, 10.0);
        mover.turn_by(15.0, 10.0);
        assert!(run(&mut mover) > 10);
        let Camera { bearing, pitch, .. } = mover.camera;
        assert!((bearing - 30.0).abs() < 1e-9 && (pitch - 20.0).abs() < 1e-9);
        // It stays like that at another place.
        mover.look_at(Camera {
            x: 0.51,
            y: 0.49,
            zoom: 6.0,
            ..Camera::default()
        });
        run(&mut mover);
        assert!((mover.camera.bearing - 30.0).abs() < 1e-9);

        mover.grab_to_turn((400.0, 300.0));
        mover.turn_with((500.0, 1000.0));
        assert!(mover.is_held() && mover.camera.pitch == 0.0);
        assert!((mover.camera.bearing - 30.0 - 100.0 * TURNS).abs() < 1e-9);
        mover.stop();

        // Fingers that only zoom don't turn it.
        let before = mover.camera.bearing;
        mover.pinch((300.0, 200.0));
        mover.pinch_to(1.0, UNSTEADY - 1.0, (300.0, 200.0));
        assert!((mover.camera.bearing - before).abs() < 1e-9);
        mover.pinch_to(1.0, before + UNSTEADY - 2.0, (300.0, 200.0));
        assert!((mover.camera.bearing - 2.0).abs() < 1e-9);
        mover.end_pinch((300.0, 200.0));
        run(&mut mover);
        assert_eq!(mover.camera.bearing, 0.0, "it was almost north");
        mover.turn_by(-20.0, 90.0);
        mover.flatten();
        assert!(mover.camera.is_flat());
    }

    #[test]
    fn the_compass() {
        let mut spin = Spin::new((0.0, -14.0));
        assert_eq!(spin.turn((1.0, -14.0)), None, "it could be a click");
        assert!(spin.is_click);
        let mut turned = |at| spin.turn(at).map(f64::round);
        assert_eq!(turned((14.0, 0.0)), Some(90.0));
        assert_eq!(turned((0.0, 1.0)), None, "too close to the middle");
        assert_eq!(turned((0.0, 14.0)), Some(180.0));
        assert_eq!(turned((-14.0, 0.0)), Some(270.0));
        assert_eq!(turned((0.0, -14.0)), Some(360.0));

        let mut mover = mover();
        mover.can_turn = true;
        mover.grab_to_turn((0.0, 0.0));
        mover.spin(30.0);
        assert!((mover.camera.bearing + 30.0).abs() < 1e-9);
        mover.spin(ALMOST - 1.0);
        mover.end_spin();
        run(&mut mover);
        assert_eq!(mover.camera.bearing, 0.0, "it was almost north");
        mover.spin(30.0);
        assert_eq!(mover.camera.bearing, 0.0, "nobody holds it");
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
    fn something_is_in_front() {
        let mut mover = mover();
        // At the start, it is just there.
        mover.cover([50.0, 0.0, 0.0, 300.0]);
        assert!(!mover.goes_on());
        assert_eq!(mover.middle(), (550.0, 325.0));
        let near = |a: Camera, b: Camera| {
            assert!((a.x - b.x).abs() < 1e-9 && (a.y - b.y).abs() < 1e-9);
        };
        let place = Camera {
            x: 0.51,
            y: 0.49,
            zoom: 6.0,
            ..Camera::default()
        };
        mover.look_at(place);
        near(mover.seen(), place);
        run(&mut mover);
        let point = Point { x: 0.51, y: 0.49 };
        let (x, y) = mover.camera.to_screen(point, mover.size);
        assert!((x - 550.0).abs() < 1e-6 && (y - 325.0).abs() < 1e-6);
        assert!(mover.shows(point));

        // It stays in the middle of what is free.
        mover.cover([50.0, 0.0, 0.0, 0.0]);
        run(&mut mover);
        let (x, _) = mover.camera.to_screen(point, mover.size);
        assert!((x - 400.0).abs() < 1e-6);
        mover.resize((1000.0, 600.0));
        let (x, _) = mover.camera.to_screen(point, mover.size);
        assert!((x - 500.0).abs() < 1e-6);

        // Not if someone has moved it
        mover.move_by((30.0, 0.0));
        let camera = mover.camera;
        mover.cover([50.0, 0.0, 0.0, 300.0]);
        assert_eq!(mover.camera, camera);

        let area = Area {
            from: Point { x: 0.4, y: 0.52 }.place(),
            to: Point { x: 0.6, y: 0.48 }.place(),
        };
        mover.has_motion = false;
        mover.show(area, 17.0);
        let (from, to) = mover.corners();
        assert_eq!((from, to), ((300.0, 50.0), (1000.0, 600.0)));
        assert!(mover.shows(area.from.point()) && mover.shows(area.to.point()));
    }

    #[test]
    fn flights() {
        let mut mover = mover();
        let near = Camera {
            x: 0.51,
            y: 0.49,
            zoom: 6.0,
            ..Camera::default()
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
            ..Camera::default()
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

//! What fingers on a trackpad mean: moving, tapping, scrolling, swiping. Nothing here knows where that goes. `byo-trackpad` and
//! the keyboard on the screen have one.

use crate::motion::Point;

/// How far a finger moves by accident, in logical pixels
const STILL: f64 = 4.0;

/// How long a tap can take, in milliseconds. A button of a mouse is only that, so it has more time.
const TAP: u64 = 220;
const CLICK: u64 = 700;

/// How long the button stays down after a tap, for a finger that comes back to drag something
const AGAIN: u64 = 180;

/// How far three fingers have to go
const SWIPE: f64 = 60.0;

/// Slow fingers are exact, and fast ones get far. In pixels per millisecond, and how much further that goes.
const SLOW: f64 = 0.1;
const FAST: f64 = 1.6;
const LEAST: f64 = 0.8;
const MOST: f64 = 3.2;

/// How scrolling goes on by itself: until its speed is a third, in milliseconds, and between which speeds, in pixels
/// per millisecond
const GLIDE: f64 = 325.0;
const STARTS: f64 = 0.12;
const ENDS: f64 = 0.02;
const FASTEST: f64 = 6.0;
const STEP: u64 = 16;

/// Only what a finger did in that time says how fast it is.
const RECENT: u64 = 80;

/// Nobody has that many.
const MOST_FINGERS: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
    Start,
    Move,
    End,
    /// It goes on by itself.
    Glide,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Do {
    Move(Point),
    Press(&'static str),
    Release(&'static str),
    /// How much further one looks to the right and down
    Scroll(Point, Phase),
    /// Something for the desktop
    Desk(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Use {
    /// It could still be a tap.
    Open,
    Move,
    Scroll,
    /// Three fingers, and how far they have gone
    Swipe(Point),
    /// Whatever it was, it is over, but not all fingers are gone.
    Done,
}

#[derive(Debug)]
struct Finger {
    id: String,
    start: Point,
    at: Point,
    then: u64,
}

#[derive(Debug)]
pub struct Gestures {
    fingers: Vec<Finger>,
    /// The most that there were at once since the first one
    most: usize,
    since: u64,
    used: Use,
    is_mouse: bool,
    /// Pixels per millisecond, not only of the last event
    speed: f64,
    /// How far it has scrolled in the last moments
    recent: Vec<(u64, Point)>,
    /// Scrolling that goes on, how fast, and since when
    glide: Option<(Point, u64)>,
    /// The left button is down after a tap until then, or longer if a finger comes back.
    release_at: Option<u64>,
    is_dragging: bool,
    /// How far the pointer goes, as people like it
    pub pace: f64,
}

impl Default for Gestures {
    fn default() -> Self {
        Self {
            fingers: Vec::new(),
            most: 0,
            since: 0,
            used: Use::Open,
            is_mouse: false,
            speed: 0.0,
            recent: Vec::new(),
            glide: None,
            release_at: None,
            is_dragging: false,
            pace: 1.0,
        }
    }
}

fn length(by: Point) -> f64 {
    by.x.hypot(by.y)
}

fn times(by: Point, factor: f64) -> Point {
    Point {
        x: by.x * factor,
        y: by.y * factor,
    }
}

fn between(from: Point, to: Point) -> Point {
    Point {
        x: to.x - from.x,
        y: to.y - from.y,
    }
}

/// How much further the pointer goes than the finger
fn gain(speed: f64) -> f64 {
    let far = ((speed - SLOW) / (FAST - SLOW)).clamp(0.0, 1.0);
    // Without a step anywhere, or one would feel it.
    LEAST + (MOST - LEAST) * far * far * (3.0 - 2.0 * far)
}

impl Gestures {
    /// A finger is there, or the left button of a mouse.
    pub fn down(&mut self, id: &str, at: Point, is_mouse: bool, now: u64, acts: &mut Vec<Do>) {
        self.fingers.retain(|f| f.id != id);
        if self.fingers.len() >= MOST_FINGERS {
            return;
        }
        // It stops what still moves, and that is all this tap does.
        let has_stopped = self.glide.take().is_some();
        if self.fingers.is_empty() {
            self.most = 0;
            self.since = now;
            self.used = if has_stopped { Use::Move } else { Use::Open };
            self.is_mouse = is_mouse;
            self.speed = 0.0;
        }
        self.fingers.push(Finger {
            id: id.to_owned(),
            start: at,
            at,
            then: now,
        });
        let count = self.fingers.len();
        self.most = self.most.max(count);
        if count == 1 {
            // The button is still down from the tap before.
            self.is_dragging = self.release_at.take().is_some();
            return;
        }
        if std::mem::take(&mut self.is_dragging) {
            acts.push(Do::Release("left"));
        }
        match self.used {
            Use::Scroll if count > 2 => {
                acts.push(Do::Scroll(Point::default(), Phase::End));
                self.used = Use::Swipe(Point::default());
            }
            Use::Move if count == 2 => {
                self.used = Use::Open;
                // Too late for a tap
                self.since = 0;
            }
            _ => {}
        }
    }

    pub fn moved(&mut self, id: &str, at: Point, now: u64, acts: &mut Vec<Do>) {
        let count = self.fingers.len();
        let Some(finger) = self.fingers.iter_mut().find(|f| f.id == id) else {
            return;
        };
        let by = between(finger.at, at);
        let far = length(between(finger.start, at));
        let time = now.saturating_sub(finger.then).max(1);
        if self.used == Use::Open {
            if far < STILL {
                return;
            }
            self.used = match count {
                1 => Use::Move,
                2 => Use::Scroll,
                _ => Use::Swipe(Point::default()),
            };
            self.recent.clear();
            if count == 2 {
                acts.push(Do::Scroll(Point::default(), Phase::Start));
            }
        }
        finger.at = at;
        finger.then = now;
        match &mut self.used {
            Use::Move => {
                self.speed += (length(by) / time as f64 - self.speed) * 0.4;
                let by = times(by, gain(self.speed) * self.pace);
                acts.push(Do::Move(by));
            }
            Use::Scroll => {
                // Each finger tells its half of it. What is seen follows them.
                let by = times(by, -1.0 / count as f64);
                self.recent.push((now, by));
                self.recent.retain(|(then, _)| now - then <= RECENT);
                acts.push(Do::Scroll(by, Phase::Move));
            }
            Use::Swipe(all) => {
                let by = times(by, 1.0 / count as f64);
                *all = Point {
                    x: all.x + by.x,
                    y: all.y + by.y,
                };
                let (across, down) = (all.x.abs(), all.y.abs());
                let what = match all {
                    _ if across.max(down) < SWIPE => return,
                    all if across > down && all.x < 0.0 => "next-space",
                    _ if across > down => "previous-space",
                    all if all.y < 0.0 => "show-windows",
                    _ => "show-desktop",
                };
                acts.push(Do::Desk(what));
                self.used = Use::Done;
            }
            Use::Open | Use::Done => {}
        }
    }

    pub fn up(&mut self, id: &str, now: u64, acts: &mut Vec<Do>) {
        let Some(at) = self.fingers.iter().position(|f| f.id == id) else {
            return;
        };
        self.fingers.remove(at);
        if self.used == Use::Scroll {
            acts.push(Do::Scroll(Point::default(), Phase::End));
            self.used = Use::Done;
            self.start_glide(now);
        }
        if !self.fingers.is_empty() {
            return;
        }
        let most = if self.is_mouse { CLICK } else { TAP };
        let is_tap = self.used == Use::Open && now.saturating_sub(self.since) <= most;
        let was_dragging = std::mem::take(&mut self.is_dragging);
        if was_dragging {
            acts.push(Do::Release("left"));
        }
        match self.most {
            1 if is_tap => {
                acts.push(Do::Press("left"));
                // With a mouse, one drags with its own button.
                if self.is_mouse {
                    acts.push(Do::Release("left"));
                } else {
                    self.release_at = Some(now + AGAIN);
                }
            }
            2 if is_tap => acts.extend([Do::Press("right"), Do::Release("right")]),
            3 if is_tap => acts.extend([Do::Press("middle"), Do::Release("middle")]),
            _ => {}
        }
    }

    /// Another button of a mouse
    pub fn button(&mut self, name: &'static str, is_down: bool, acts: &mut Vec<Do>) {
        self.stop(acts);
        acts.push(match is_down {
            true => Do::Press(name),
            false => Do::Release(name),
        });
    }

    /// Whatever goes on is over, as the fingers belong to something else now.
    pub fn stop(&mut self, acts: &mut Vec<Do>) {
        if self.used == Use::Scroll && !self.fingers.is_empty() {
            acts.push(Do::Scroll(Point::default(), Phase::End));
        }
        self.fingers.clear();
        self.used = Use::Done;
        self.glide = None;
        let is_down = std::mem::take(&mut self.is_dragging) | self.release_at.take().is_some();
        if is_down {
            acts.push(Do::Release("left"));
        }
    }

    fn start_glide(&mut self, now: u64) {
        self.recent
            .retain(|(then, _)| now.saturating_sub(*then) <= RECENT);
        let sum = self
            .recent
            .iter()
            .fold(Point::default(), |all, (_, by)| Point {
                x: all.x + by.x,
                y: all.y + by.y,
            });
        let has_some = self.recent.len() >= 3;
        let first = self.recent.first().map_or(now, |(then, _)| *then);
        let speed = times(sum, 1.0 / now.saturating_sub(first).max(STEP) as f64);
        self.recent.clear();
        let fast = length(speed);
        if has_some && fast > STARTS {
            let speed = times(speed, FASTEST.min(fast) / fast);
            self.glide = Some((speed, now));
        }
    }

    /// When to call [`Gestures::tick`]
    pub fn next(&self) -> Option<u64> {
        let glide = self.glide.map(|(_, then)| then + STEP);
        glide.into_iter().chain(self.release_at).min()
    }

    pub fn tick(&mut self, now: u64, acts: &mut Vec<Do>) {
        if self.release_at.is_some_and(|at| at <= now) {
            self.release_at = None;
            acts.push(Do::Release("left"));
        }
        let Some((speed, then)) = self.glide.filter(|(_, then)| then + STEP <= now) else {
            return;
        };
        // As far as it went since then, however late we are, but not after a long sleep
        let time = (now - then) as f64;
        let left = (-time / GLIDE).exp();
        if time < 250.0 {
            acts.push(Do::Scroll(times(speed, GLIDE * (1.0 - left)), Phase::Glide));
        }
        let speed = times(speed, left);
        self.glide = (length(speed) > ENDS && time < 250.0).then_some((speed, now));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn at(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    #[derive(Default)]
    struct Pad(Gestures, u64);

    impl Pad {
        fn act(&mut self, f: impl FnOnce(&mut Gestures, u64, &mut Vec<Do>)) -> Vec<Do> {
            let mut acts = Vec::new();
            f(&mut self.0, self.1, &mut acts);
            acts
        }

        fn down(&mut self, id: &str, x: f64, y: f64) -> Vec<Do> {
            self.act(|g, now, acts| g.down(id, at(x, y), false, now, acts))
        }

        fn up(&mut self, id: &str) -> Vec<Do> {
            self.act(|g, now, acts| g.up(id, now, acts))
        }

        /// All of these go so far, in steps of 8 ms
        fn slide(&mut self, ids: &[&str], by: Point, steps: u32) -> Vec<Do> {
            let mut acts = Vec::new();
            let start = |id: &&str| self.0.fingers.iter().find(|f| f.id == **id).unwrap().at;
            let starts: Vec<Point> = ids.iter().map(start).collect();
            for step in 1..=steps {
                self.1 += 8;
                for (id, start) in ids.iter().zip(&starts) {
                    let step = f64::from(step);
                    let to = at(start.x + by.x * step, start.y + by.y * step);
                    acts.extend(self.act(|g, now, acts| g.moved(id, to, now, acts)));
                }
            }
            acts
        }

        fn wait(&mut self, time: u64) -> Vec<Do> {
            let mut acts = Vec::new();
            for _ in 0..time {
                self.1 += 1;
                if self.0.next().is_some_and(|next| next <= self.1) {
                    acts.extend(self.act(|g, now, acts| g.tick(now, acts)));
                }
            }
            acts
        }
    }

    fn moved(acts: &[Do]) -> Point {
        acts.iter().fold(Point::default(), |all, act| match act {
            Do::Move(by) | Do::Scroll(by, _) => at(all.x + by.x, all.y + by.y),
            _ => all,
        })
    }

    #[test]
    fn fast_goes_further() {
        assert_eq!(gain(0.0), LEAST);
        assert_eq!(gain(9.0), MOST);
        for i in 0..100 {
            let (one, next) = (gain(f64::from(i) * 0.02), gain(f64::from(i + 1) * 0.02));
            assert!(next >= one && next - one < 0.1, "{one} {next}");
        }
        let mut pad = Pad::default();
        pad.down("1", 0.0, 0.0);
        let slow = moved(&pad.slide(&["1"], at(0.5, 0.0), 200)).x;
        pad.up("1");
        pad.down("1", 0.0, 0.0);
        let fast = moved(&pad.slide(&["1"], at(10.0, 0.0), 10)).x;
        assert!(slow < 100.0 && slow > 70.0, "{slow}");
        assert!(fast > 180.0, "{fast}");
        assert!(pad.up("1").is_empty());
    }

    #[test]
    fn taps() {
        let mut pad = Pad::default();
        pad.down("1", 0.0, 0.0);
        pad.slide(&["1"], at(1.0, 0.0), 2);
        assert_eq!(pad.up("1"), [Do::Press("left")]);
        assert_eq!(pad.wait(200), [Do::Release("left")]);
        // Twice
        pad.down("1", 0.0, 0.0);
        pad.up("1");
        pad.wait(80);
        assert!(pad.down("1", 0.0, 0.0).is_empty());
        pad.wait(50);
        assert_eq!(pad.up("1"), [Do::Release("left"), Do::Press("left")]);
        assert_eq!(pad.wait(300), [Do::Release("left")]);
        // Two and three fingers, which are never there at the same moment
        for (count, name) in [(2, "right"), (3, "middle")] {
            let ids = &["1", "2", "3"][..count];
            for id in ids {
                pad.down(id, 0.0, 0.0);
                pad.wait(20);
            }
            let acts: Vec<_> = ids.iter().flat_map(|id| pad.up(id)).collect();
            assert_eq!(acts, [Do::Press(name), Do::Release(name)]);
        }
        // Only resting there
        pad.down("1", 0.0, 0.0);
        pad.wait(400);
        assert!(pad.up("1").is_empty());
    }

    #[test]
    fn a_tap_and_a_drag() {
        let mut pad = Pad::default();
        pad.down("1", 0.0, 0.0);
        assert_eq!(pad.up("1"), [Do::Press("left")]);
        pad.wait(100);
        pad.down("1", 0.0, 0.0);
        let acts = pad.slide(&["1"], at(5.0, 0.0), 50);
        assert!(acts.iter().all(|a| matches!(a, Do::Move(_))));
        assert!(pad.wait(1000).is_empty());
        assert_eq!(pad.up("1"), [Do::Release("left")]);
        assert_eq!(pad.0.next(), None);
    }

    #[test]
    fn scrolling_goes_on() {
        let mut pad = Pad::default();
        pad.down("1", 0.0, 300.0);
        pad.down("2", 50.0, 300.0);
        let acts = pad.slide(&["1", "2"], at(0.0, -10.0), 20);
        assert_eq!(acts[0], Do::Scroll(Point::default(), Phase::Start));
        let far = moved(&acts);
        // What is above goes away, so one sees what is below.
        assert!((far.y - 200.0).abs() < 10.0 && far.x == 0.0, "{far:?}");
        assert_eq!(pad.up("1"), [Do::Scroll(Point::default(), Phase::End)]);
        assert!(pad.up("2").is_empty());
        let glide = pad.wait(3000);
        let is_glide = |a: &Do| matches!(a, Do::Scroll(_, Phase::Glide));
        assert!(glide.iter().all(is_glide));
        let far = moved(&glide).y;
        assert!(far > 200.0 && far < 500.0, "{far}");
        assert_eq!(pad.0.next(), None);

        // A finger stops it, and doesn't press anything.
        pad.down("1", 0.0, 300.0);
        pad.down("2", 50.0, 300.0);
        pad.slide(&["1", "2"], at(0.0, -10.0), 20);
        pad.up("1");
        pad.up("2");
        assert!(pad.0.next().is_some());
        pad.wait(50);
        pad.down("1", 0.0, 0.0);
        assert!(pad.up("1").is_empty());
        assert!(pad.wait(500).is_empty());

        // Fingers that rest before they are lifted
        pad.down("1", 0.0, 300.0);
        pad.down("2", 50.0, 300.0);
        pad.slide(&["1", "2"], at(0.0, -10.0), 20);
        pad.wait(100);
        pad.up("1");
        assert!(pad.wait(100).is_empty());
    }

    #[test]
    fn three_fingers() {
        let ways = [
            (at(-8.0, 1.0), "next-space"),
            (at(8.0, 1.0), "previous-space"),
            (at(1.0, -8.0), "show-windows"),
            (at(1.0, 8.0), "show-desktop"),
        ];
        for (by, name) in ways {
            let mut pad = Pad::default();
            let ids = ["1", "2", "3"];
            for id in ids {
                pad.down(id, 100.0, 100.0);
            }
            assert_eq!(pad.slide(&ids, by, 40), [Do::Desk(name)]);
            let acts: Vec<_> = ids.iter().flat_map(|id| pad.up(id)).collect();
            assert!(acts.is_empty());
        }
    }

    #[test]
    fn whatever_was_pressed_is_released() {
        let mut pad = Pad::default();
        pad.down("1", 0.0, 0.0);
        pad.up("1");
        assert_eq!(pad.act(|g, _, acts| g.stop(acts)), [Do::Release("left")]);
        pad.down("1", 0.0, 0.0);
        pad.up("1");
        pad.down("1", 0.0, 0.0);
        // A second finger makes it something else.
        assert_eq!(pad.down("2", 0.0, 0.0), [Do::Release("left")]);
        // Events of fingers that nobody knows
        assert!(pad.up("7").is_empty());
        assert!(
            pad.act(|g, now, acts| g.moved("7", at(1.0, 1.0), now, acts))
                .is_empty()
        );
    }

    #[test]
    fn with_a_mouse() {
        let mut pad = Pad::default();
        pad.act(|g, now, acts| g.down("mouse", at(0.0, 0.0), true, now, acts));
        pad.wait(400);
        assert_eq!(pad.up("mouse"), [Do::Press("left"), Do::Release("left")]);
        let acts = pad.act(|g, _, acts| g.button("right", true, acts));
        assert_eq!(acts, [Do::Press("right")]);
    }
}

//! How a page of a `navigation-view` slides over the one before it, and what fingers have to do to go back.
//! See “Navigation” in `CONTROLS.md`.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use byo::protocol::Prop;
use byo_kit::motion::{FIRM, Point, STARTS, Track, is_far, lands};

/// After that, one sees no difference any more, in milliseconds.
pub const SETTLES: u64 = 450;

/// How long an app has to go back after someone has swiped, in milliseconds. If it doesn't, as it may ask
/// something first, the page comes back.
pub const WAITS: u64 = 1500;

/// How far from the edge a finger on the screen has to start
pub const EDGE: f64 = 20.0;

/// How far the page below moves, in percent, as in the class for it
const BELOW: f64 = 33.0;

/// How much more a finger has to go to the side than up or down
const STEEP: f64 = 1.5;

/// How fast something may be that is as far from its place as the page is wide, in pages per second
const FASTEST: f64 = 20.0;

/// If nothing was heard of fingers for this long, what they do next is something new.
const FORGOTTEN: Duration = Duration::from_secs(1);

/// Which one there is to see, if there is only space for one
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Page {
    Side,
    Content,
}

impl Page {
    pub fn other(self) -> Self {
        match self {
            Self::Side => Self::Content,
            Self::Content => Self::Side,
        }
    }
}

/// The second page moves over the first one, which is usually the sidebar. All parts are how much of it one
/// sees: 0 is nothing, and 1 all.
#[derive(Debug)]
pub struct Slide {
    from: f64,
    to: f64,
    /// In parts per second
    speed: f64,
    since: Instant,
    /// Fingers decide where it is, and nothing goes on by itself.
    pub is_held: bool,
}

impl Slide {
    /// It doesn't get further than where it belongs, however fast it was.
    pub fn new(from: f64, to: f64, speed: f64, now: Instant) -> Self {
        let most = (from - to).abs() * FASTEST;
        Self {
            from,
            to,
            speed: speed.clamp(-most, most),
            since: now,
            is_held: false,
        }
    }

    pub fn held(at: f64, now: Instant) -> Self {
        let at = at.clamp(0.0, 1.0);
        Self {
            from: at,
            to: at,
            speed: 0.0,
            since: now,
            is_held: true,
        }
    }

    /// Where one sees it now
    pub fn at(&self, now: Instant) -> f64 {
        let time = now.saturating_duration_since(self.since);
        let at = self.to + FIRM.after(self.from - self.to, self.speed, time);
        at.clamp(0.0, 1.0)
    }

    /// What the compositor has to do for it. If nothing should move, the second page only fades.
    pub fn look(&self, is_still: bool) -> Look {
        let mut look = Look::of(self.to, is_still && !self.is_held);
        if self.is_held {
            return look;
        }
        let moves = |name: &str, speed: f64| {
            let speed = speed * self.speed;
            format!("{name} {} velocity({speed:.3})", FIRM.name())
        };
        look.moves = match is_still {
            true => [None, Some("opacity 150ms ease-out".to_owned()), None],
            false => [
                Some(moves("translate-x", -BELOW)),
                Some(moves("translate-x", -100.0)),
                Some(moves("opacity", 1.0)),
            ],
        };
        look
    }
}

/// Where the pages are: the one below, the one above, and the shade between them
pub struct Look {
    pub below: String,
    pub above: String,
    pub shade: String,
    /// The `transition` of each
    pub moves: [Option<String>; 3],
}

impl Look {
    /// `part` of the second page can be seen.
    pub fn of(part: f64, is_still: bool) -> Self {
        let percent = (part * 100.0).round();
        let (below, above, shade) = match is_still {
            true => (0.0, 0.0, 0.0),
            false => (-part * BELOW, (1.0 - part) * 100.0, percent),
        };
        let fades = if is_still { percent } else { 100.0 };
        Self {
            below: format!("translate-x-[{below:.2}%]"),
            above: format!("translate-x-[{above:.2}%] opacity-{fades}"),
            shade: format!("opacity-{shade}"),
            moves: [None, None, None],
        }
    }
}

/// `transition` in a patch
pub fn moves(transition: &Option<String>) -> Prop {
    match transition {
        Some(transition) => Prop::val("transition", transition.clone()),
        None => Prop::remove("transition"),
    }
}

/// What fingers do from when they touch something until they are gone
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Way {
    /// To the right, as if they move the page away
    Back,
    /// Up, down or to the left, or it scrolls something
    Other,
}

fn way(moved: Point) -> Option<Way> {
    let aside = moved.y.abs();
    match moved.x.abs().max(aside) < STARTS {
        true => None,
        false if moved.x > aside * STEEP => Some(Way::Back),
        false => Some(Way::Other),
    }
}

#[derive(Debug)]
pub struct Gesture {
    moved: Point,
    track: Track,
    way: Option<Way>,
    last: Instant,
    /// Which `navigation-view` they swipe, and how much of its second page there was to see at the start
    pub holds: Option<(String, f64)>,
}

impl Gesture {
    fn new(now: Instant) -> Self {
        Self {
            moved: Point::default(),
            track: Track::default(),
            way: None,
            last: now,
            holds: None,
        }
    }

    /// How far they have moved the page, without what it took to see where they go
    fn distance(&self) -> f64 {
        (self.moved.x - STARTS).max(0.0)
    }

    /// How much of the second page there is to see now, if all is `width` wide
    pub fn part(&self, width: f64) -> f64 {
        let start = self.holds.as_ref().map_or(1.0, |(_, start)| *start);
        (start - self.distance() / width.max(1.0)).clamp(0.0, 1.0)
    }

    pub fn speed(&self, now: Instant) -> f64 {
        self.track.speed(now).x
    }

    /// Whether it goes back if they let go now
    pub fn is_enough(&self, width: f64, now: Instant) -> bool {
        let far = lands(self.distance(), self.speed(now));
        far > 0.0 && is_far(far, width)
    }
}

/// What the fingers of everyone do, by seat, or by finger on the screen
#[derive(Debug, Default)]
pub struct Gestures(HashMap<String, Gesture>);

impl Gestures {
    /// They have moved. Once it is clear where they go, that stays so.
    pub fn add(&mut self, who: &str, by: Point, now: Instant) -> (&mut Gesture, Option<Way>) {
        let gesture = self.0.entry(who.to_owned());
        let gesture = gesture.or_insert_with(|| Gesture::new(now));
        if gesture.holds.is_none() && now.saturating_duration_since(gesture.last) > FORGOTTEN {
            *gesture = Gesture::new(now);
        }
        gesture.last = now;
        gesture.moved.x += by.x;
        gesture.moved.y += by.y;
        gesture.track.add(now, gesture.moved);
        gesture.way = gesture.way.or_else(|| way(gesture.moved));
        let way = gesture.way;
        (gesture, way)
    }

    /// Something has scrolled by that. To the side, it isn't about pages until they are gone. But fingers that go to the
    /// side often begin a bit up or down, and before they move at all, a Mac already says that they are there.
    pub fn scrolled(&mut self, who: &str, by: Point, now: Instant) {
        let (gesture, _) = self.add(who, by, now);
        if gesture.holds.is_none() && by.x.abs() > by.y.abs() {
            gesture.way = Some(Way::Other);
        }
    }

    pub fn end(&mut self, who: &str) -> Option<Gesture> {
        self.0.remove(who)
    }

    /// The view is gone.
    pub fn forget(&mut self, id: &str) {
        let is_other = |g: &Gesture| g.holds.as_ref().is_none_or(|(held, _)| held != id);
        self.0.retain(|_, gesture| is_other(gesture));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    /// Fingers that have moved by `x` in steps of 10 ms, and whether that is enough in a width of 400
    fn swiped(steps: &[f64], rests: u64) -> bool {
        let start = Instant::now();
        let mut gestures = Gestures::default();
        for (i, step) in steps.iter().enumerate() {
            let now = start + Duration::from_millis(i as u64 * 10);
            gestures.add("a", point(*step, 0.0), now);
        }
        let end = start + Duration::from_millis(steps.len() as u64 * 10 + rests);
        gestures.end("a").unwrap().is_enough(400.0, end)
    }

    #[test]
    fn where_fingers_go() {
        assert_eq!(way(point(5.0, 3.0)), None);
        assert_eq!(way(point(12.0, 3.0)), Some(Way::Back));
        assert_eq!(way(point(12.0, -11.0)), Some(Way::Other));
        assert_eq!(way(point(2.0, 30.0)), Some(Way::Other));
        assert_eq!(way(point(-30.0, 0.0)), Some(Way::Other));
    }

    #[test]
    fn distance_and_speed() {
        // Far enough, and slowly
        assert!(swiped(&[50.0, 50.0, 50.0], 200));
        assert!(!swiped(&[30.0, 30.0], 200));
        // The same, but fast
        assert!(swiped(&[30.0, 30.0], 0));
        // Far, but back again
        assert!(!swiped(&[100.0, 50.0, -40.0, -40.0], 0));
    }

    #[test]
    fn once_decided_it_stays() {
        let now = Instant::now();
        let mut gestures = Gestures::default();
        assert_eq!(gestures.add("a", point(0.0, 20.0), now).1, Some(Way::Other));
        assert_eq!(gestures.add("a", point(90.0, 0.0), now).1, Some(Way::Other));
        // Someone else has fingers of their own.
        assert_eq!(gestures.add("b", point(90.0, 0.0), now).1, Some(Way::Back));
        gestures.end("a");
        assert_eq!(gestures.add("a", point(90.0, 0.0), now).1, Some(Way::Back));

        // Something has scrolled sideways first.
        gestures.end("a");
        gestures.scrolled("a", point(2.0, 0.0), now);
        assert_eq!(gestures.add("a", point(90.0, 0.0), now).1, Some(Way::Other));
        // It was down, and far enough to be meant.
        gestures.end("a");
        gestures.scrolled("a", point(1.0, -20.0), now);
        assert_eq!(gestures.add("a", point(90.0, 0.0), now).1, Some(Way::Other));
        // They only rested there, or trembled.
        gestures.end("a");
        gestures.scrolled("a", point(0.0, 0.0), now);
        gestures.scrolled("a", point(1.0, -2.0), now);
        assert_eq!(gestures.add("a", point(90.0, 0.0), now).1, Some(Way::Back));
        gestures.end("a");
        gestures.scrolled("a", point(2.0, 0.0), now);
        let later = now + FORGOTTEN * 2;
        assert_eq!(
            gestures.add("a", point(90.0, 0.0), later).1,
            Some(Way::Back)
        );
    }

    #[test]
    fn slides_end_where_they_belong() {
        let now = Instant::now();
        let slide = Slide::new(1.0, 0.0, -2.0, now);
        assert_eq!(slide.at(now), 1.0);
        let at = |ms| slide.at(now + Duration::from_millis(ms));
        assert!(at(50) < 1.0 && at(50) > at(100));
        assert!(at(SETTLES) < 0.01);
        assert_eq!(Slide::held(0.4, now).at(now + FORGOTTEN), 0.4);
    }

    #[test]
    fn looks() {
        let look = Look::of(1.0, false);
        assert_eq!(look.below, "translate-x-[-33.00%]");
        assert_eq!(look.above, "translate-x-[0.00%] opacity-100");
        assert_eq!(look.shade, "opacity-100");
        // Less motion
        let slide = Slide::new(1.0, 0.0, 0.0, Instant::now());
        let look = slide.look(true);
        assert_eq!(look.above, "translate-x-[0.00%] opacity-0");
        assert_eq!(look.below, "translate-x-[0.00%]");
        assert!(look.moves[0].is_none() && look.moves[1].is_some());
        let look = slide.look(false);
        assert!(
            look.moves
                .iter()
                .flatten()
                .all(|m| m.contains("physics-spring(500,44)"))
        );
    }
}

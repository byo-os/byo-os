//! How a page slides over the one before it, and back if someone swipes. The pages of a `navigation-view` do, and those
//! of the browser.

use std::time::Instant;

use byo::Prop;

use crate::motion::FIRM;

/// After that, one sees no difference any more, in milliseconds.
pub const SETTLES: u64 = 450;

/// How long an app has to go back after someone has swiped, in milliseconds. If it doesn't, as it may ask
/// something first, the page comes back.
pub const WAITS: u64 = 1500;

/// How far the page below moves, in percent, as in the class for it
const BELOW: f64 = 33.0;

/// How much more a finger has to go to the side than up or down
pub const STEEP: f64 = 1.5;

/// How fast something may be that is as far from its place as the page is wide, in pages per second
const FASTEST: f64 = 20.0;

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
                Some(moves("translate-start", -BELOW)),
                Some(moves("translate-start", -100.0)),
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
            below: format!("translate-start-[{below:.2}%]"),
            above: format!("translate-start-[{above:.2}%] opacity-{fades}"),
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn slides_end_where_they_belong() {
        let now = Instant::now();
        let slide = Slide::new(1.0, 0.0, -2.0, now);
        assert_eq!(slide.at(now), 1.0);
        let at = |ms| slide.at(now + Duration::from_millis(ms));
        assert!(at(50) < 1.0 && at(50) > at(100));
        assert!(at(SETTLES) < 0.01);
        assert_eq!(Slide::held(0.4, now).at(now + Duration::from_secs(1)), 0.4);
    }

    #[test]
    fn looks() {
        let look = Look::of(1.0, false);
        assert_eq!(look.below, "translate-start-[-33.00%]");
        assert_eq!(look.above, "translate-start-[0.00%] opacity-100");
        assert_eq!(look.shade, "opacity-100");
        // Less motion
        let slide = Slide::new(1.0, 0.0, 0.0, Instant::now());
        let look = slide.look(true);
        assert_eq!(look.above, "translate-start-[0.00%] opacity-0");
        assert_eq!(look.below, "translate-start-[0.00%]");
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

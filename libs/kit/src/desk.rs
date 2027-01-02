//! Pages of a fixed size, on what they lie on: how large one sees them, and which part of them, as with a PDF. The text on them stays as
//! it was laid out, whatever the window does. Turning them is in [`crate::turning`].

use byo::Prop;

use crate::out::val;

type Pair = (f64, f64);

/// What is around pages
const EDGE: f64 = 16.0;
const LEAST: f64 = 0.1;
const MOST: f64 = 6.0;
/// If it nearly fits, it is meant to.
const NEARLY: f64 = 0.02;
const STEPS: [f64; 14] = [
    0.1, 0.25, 0.33, 0.5, 0.67, 0.75, 1.0, 1.25, 1.5, 2.0, 2.5, 3.0, 4.0, 6.0,
];
/// How large it gets and where it goes change in the same way, so what is below the pointer stays there.
const GLIDES: &str = "scale 180ms ease-out, translate-x 180ms ease-out, translate-y 180ms ease-out";

/// How large pages are shown
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Zoom {
    /// All of them can be seen, however large the window is.
    #[default]
    Fit,
    /// So many times their own size, also if the window gets another one
    Times(f64),
}

impl Zoom {
    /// As in the settings
    pub fn named(name: &str) -> Self {
        match name.parse::<f64>() {
            Ok(times) if times.is_finite() => Self::Times(times.clamp(LEAST, MOST)),
            _ => Self::Fit,
        }
    }

    pub fn name(self) -> String {
        match self {
            Self::Fit => "fit".into(),
            Self::Times(times) => format!("{times:.3}"),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Desk {
    pub zoom: Zoom,
    /// How large all pages are that one sees at once, as they were laid out
    size: Pair,
    /// How much space there is for them
    space: Pair,
    /// Where their corner is in that
    at: Pair,
    /// What two fingers hold: how large it was, and what is between them
    held: Option<(f64, Pair)>,
    glides: bool,
}

impl Desk {
    /// How large all of it is now. What was in the middle stays there.
    pub fn arrange(&mut self, size: Pair, space: Pair) {
        if (self.size, self.space) == (size, space) {
            return;
        }
        let old = self.scale();
        let is_new = self.size != size;
        let middle = self.spot((self.space.0 / 2.0, self.space.1 / 2.0), old);
        (self.size, self.space) = (size, space);
        self.glides = false;
        if is_new {
            self.held = None;
            self.at = (EDGE, EDGE);
            self.keep();
        } else {
            self.bring(middle, (space.0 / 2.0, space.1 / 2.0));
        }
    }

    fn fitting(&self) -> f64 {
        let of = |space: f64, size: f64| (space - 2.0 * EDGE) / size.max(1.0);
        of(self.space.0, self.size.0)
            .min(of(self.space.1, self.size.1))
            .clamp(LEAST, MOST)
    }

    pub fn scale(&self) -> f64 {
        match self.zoom {
            Zoom::Fit => self.fitting(),
            Zoom::Times(times) => times,
        }
    }

    /// How wide it is on the screen
    pub fn width(&self) -> f64 {
        self.size.0 * self.scale()
    }

    /// What is at a place, as it was laid out
    fn spot(&self, at: Pair, scale: f64) -> Pair {
        ((at.0 - self.at.0) / scale, (at.1 - self.at.1) / scale)
    }

    fn bring(&mut self, spot: Pair, to: Pair) {
        let scale = self.scale();
        self.at = (to.0 - spot.0 * scale, to.1 - spot.1 * scale);
        self.keep();
    }

    /// The least and the most that its corner can be at, along one side. They are the same if there is nothing more to see.
    fn range(space: f64, size: f64) -> Pair {
        match size + 2.0 * EDGE - space {
            more if more > 0.5 => (space - EDGE - size, EDGE),
            _ => ((space - size) / 2.0, (space - size) / 2.0),
        }
    }

    fn ranges(&self) -> [Pair; 2] {
        let scale = self.scale();
        [
            Self::range(self.space.0, self.size.0 * scale),
            Self::range(self.space.1, self.size.1 * scale),
        ]
    }

    fn keep(&mut self) {
        let [x, y] = self.ranges();
        self.at = (self.at.0.clamp(x.0, x.1), self.at.1.clamp(y.0, y.1));
    }

    /// Whether there is more of it than one sees
    pub fn is_larger(&self) -> bool {
        self.ranges().iter().any(|(least, most)| most > least)
    }

    /// Move it by as much as possible. Returns whether it has moved.
    pub fn pan(&mut self, by: Pair) -> bool {
        let old = self.at;
        self.at = (old.0 + by.0, old.1 + by.1);
        self.keep();
        self.glides = false;
        (self.at.0 - old.0).abs() + (self.at.1 - old.1).abs() > 0.1
    }

    /// The same for keys, which go in steps
    pub fn step(&mut self, by: Pair) -> bool {
        let has_moved = self.pan(by);
        self.glides = has_moved;
        has_moved
    }

    /// By as much as one sees, up or down
    pub fn screen(&mut self, by: isize) -> bool {
        self.step((0.0, -by as f64 * (self.space.1 - 60.0).max(40.0)))
    }

    /// Show the start of the pages, or their end. The first lines of some are at the right.
    pub fn begin(&mut self, is_end: bool, is_reversed: bool) {
        let [x, y] = self.ranges();
        let of = |(least, most): Pair, is_last: bool| if is_last { least } else { most };
        self.at = (of(x, is_end != is_reversed), of(y, is_end));
        self.glides = false;
    }

    /// Another size, where what is at a place stays there, or what is in the middle
    pub fn resize(&mut self, zoom: Zoom, at: Option<Pair>) {
        let at = at.unwrap_or((self.space.0 / 2.0, self.space.1 / 2.0));
        let spot = self.spot(at, self.scale());
        self.zoom = zoom;
        self.bring(spot, at);
        self.glides = true;
    }

    /// The next size that is larger or smaller, if there is one
    pub fn next(&self, is_larger: bool) -> Option<f64> {
        let now = self.scale();
        match is_larger {
            true => STEPS.iter().find(|s| **s > now * 1.01),
            false => STEPS.iter().rev().find(|s| **s < now * 0.99),
        }
        .copied()
    }

    /// Two fingers tapped twice: something twice as large, or all of it
    pub fn toggle(&mut self, at: Pair) {
        let fitting = self.fitting();
        let is_all = (self.scale() / fitting - 1.0).abs() < NEARLY;
        let zoom = match is_all {
            true => Zoom::Times((fitting * 2.0).min(MOST)),
            false => Zoom::Fit,
        };
        self.resize(zoom, Some(at));
    }

    pub fn is_held(&self) -> bool {
        self.held.is_some()
    }

    pub fn hold(&mut self, at: Pair) {
        let scale = self.scale();
        self.held = Some((scale, self.spot(at, scale)));
    }

    /// Fingers are so many times as far from each other as when they began, or a wheel was turned.
    pub fn pinch(&mut self, times: f64, at: Pair, is_wheel: bool) {
        let Some((was, spot)) = self.held.filter(|_| times.is_finite()) else {
            return;
        };
        self.zoom = Zoom::Times((was * times).clamp(LEAST, MOST));
        self.bring(spot, at);
        self.glides = is_wheel;
    }

    /// The fingers are gone. Returns whether they held it.
    pub fn let_go(&mut self) -> bool {
        if self.held.take().is_none() {
            return false;
        }
        if (self.scale() / self.fitting() - 1.0).abs() < NEARLY {
            self.zoom = Zoom::Fit;
            self.keep();
            self.glides = true;
        }
        true
    }

    /// Of the view with all pages, which is at the corner of the space for them
    pub fn props(&self) -> Vec<Prop> {
        let scale = self.scale();
        // Views are scaled around their middle.
        let moved = |at: f64, size: f64| format!("{:.2}", at + size * (scale - 1.0) / 2.0);
        let mut props = vec![
            val("width", self.size.0.to_string()),
            val("height", self.size.1.to_string()),
            val("scale", format!("{scale:.5}")),
            val("translate-x", moved(self.at.0, self.size.0)),
            val("translate-y", moved(self.at.1, self.size.1)),
        ];
        props.extend(self.glides.then(|| val("transition", GLIDES)));
        props
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desk() -> Desk {
        let mut desk = Desk::default();
        desk.arrange((400.0, 600.0), (832.0, 632.0));
        desk
    }

    #[test]
    fn all_of_it_fits() {
        let mut desk = desk();
        assert_eq!((desk.scale(), desk.at), (1.0, (216.0, 16.0)));
        assert!(!desk.pan((30.0, 30.0)));
        // The window gets another size.
        desk.arrange((400.0, 600.0), (232.0, 632.0));
        assert_eq!((desk.scale(), desk.at), (0.5, (16.0, 166.0)));
        // One that was chosen stays.
        desk.resize(Zoom::Times(1.0), None);
        desk.arrange((400.0, 600.0), (832.0, 332.0));
        assert_eq!(desk.scale(), 1.0);
    }

    #[test]
    fn what_is_between_fingers_stays_there() {
        let mut desk = desk();
        let at = (400.0, 300.0);
        let spot = desk.spot(at, desk.scale());
        desk.hold(at);
        desk.pinch(3.0, at, false);
        assert_eq!(desk.scale(), 3.0);
        let now = desk.spot(at, 3.0);
        assert!((now.0 - spot.0).abs() + (now.1 - spot.1).abs() < 1e-6);
        // They move together, and it goes with them.
        desk.pinch(3.0, (420.0, 310.0), false);
        let now = desk.spot((420.0, 310.0), 3.0);
        assert!((now.0 - spot.0).abs() < 1e-6);
        assert!(desk.let_go() && !desk.let_go());
        assert_eq!(desk.zoom, Zoom::Times(3.0));
        desk.pinch(1.0, at, false);
        assert_eq!(desk.scale(), 3.0);
        desk.hold(at);
        desk.pinch(0.335, at, false);
        desk.let_go();
        assert_eq!(desk.zoom, Zoom::Fit);
        desk.toggle(at);
        assert_eq!(desk.scale(), 2.0);
        desk.toggle(at);
        assert_eq!(desk.zoom, Zoom::Fit);
    }

    #[test]
    fn moving_over_a_page() {
        let mut desk = desk();
        desk.resize(Zoom::Times(2.0), None);
        desk.begin(false, false);
        assert_eq!(desk.at.1, EDGE);
        assert!(desk.screen(1));
        assert!(!desk.pan((0.0, 0.0)));
        while desk.screen(1) {}
        assert_eq!(desk.at.1, 632.0 - EDGE - 1200.0);
        desk.begin(true, false);
        assert!(!desk.screen(1) && desk.screen(-1));
    }

    #[test]
    fn sizes() {
        let mut desk = desk();
        assert_eq!(
            (desk.next(true), desk.next(false)),
            (Some(1.25), Some(0.75))
        );
        desk.resize(Zoom::Times(6.0), None);
        assert_eq!(desk.next(true), None);
        for zoom in [Zoom::Fit, Zoom::Times(1.25)] {
            assert_eq!(Zoom::named(&zoom.name()), zoom);
        }
        assert_eq!(Zoom::named("900"), Zoom::Times(6.0));
        assert_eq!(Zoom::named("NaN"), Zoom::Fit);
    }
}

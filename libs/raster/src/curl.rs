//! A page of a book that is turned. The same as `curled` in `group.wesl` of the compositor.
//!
//! It lies flat up to a line, is bent around a cylinder there, and lies upside down after that. The line goes from the
//! corner to the spine, and is a bit at an angle in the beginning.

use std::f32::consts::PI;

use glam::{Vec2, vec2};

/// The node is twice as wide as the page, and its halves are the two sides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curl {
    /// From 0, where one sees the side that it comes from, to 1, where one sees the other one
    pub amount: f32,
    /// Its first side is the left half.
    pub is_from_left: bool,
}

/// What is at a place, from top to bottom
pub(crate) struct Seen {
    pub back: Side,
    pub front: Side,
    /// How bright both are
    pub light: f32,
    /// How dark it is below `back`
    pub shadow: f32,
}

pub(crate) struct Side {
    /// Where that is in the node if the page lies flat
    pub place: Vec2,
    /// How much of the pixel it covers
    pub covered: f32,
}

impl Curl {
    /// `at` and `half`, which is half of the size, are in coordinates of the node, and `scale` is how many of these a pixel is.
    pub(crate) fn at(&self, at: Vec2, half: Vec2, scale: f32) -> Seen {
        let side = if self.is_from_left { -1.0 } else { 1.0 };
        let amount = self.amount.clamp(0.0, 1.0);
        let at = vec2(at.x * side, at.y);
        let left = 1.0 - amount;
        let angle = (half.x / (2.0 * half.y).max(1.0)).min(0.35) * left * left;
        let along = vec2(angle.cos(), angle.sin());
        let fold = left * half.dot(along);
        let radius = (0.18 * half.x * (1.0 - amount.powi(3))).max(0.001);
        let beyond = at.dot(along) - fold;
        let steep = (beyond / radius).clamp(0.0, 1.0);
        // How far that is along the paper
        let flat = match beyond <= 0.0 {
            true => beyond,
            false => radius * steep.asin(),
        };
        let back = at + along * (radius * PI - flat - beyond);
        let front = at + along * (flat - beyond);
        let edge = ((radius - beyond) / scale + 0.5).clamp(0.0, 1.0);

        // The spine is at 0.
        let distance = |place: Vec2| {
            let out = vec2((-place.x).max(place.x - half.x), place.y.abs() - half.y);
            out.max_element().min(0.0) + out.max(Vec2::ZERO).length()
        };
        let on = |place: Vec2, half_of_it: f32| {
            let inside = place.clamp(vec2(0.5, 0.5 - half.y), half - 0.5);
            Side {
                place: vec2(inside.x * half_of_it * side, inside.y),
                covered: (0.5 - distance(place) / scale).clamp(0.0, 1.0) * edge,
            }
        };
        let away = vec2(distance(back).max(0.0), (beyond - radius).max(0.0)).length();
        Seen {
            light: 1.0 - 0.34 * steep * steep,
            shadow: 0.38 * (1.0 - away / (1.4 * radius)).max(0.0).powi(2),
            back: on(back, -1.0),
            front: on(front, 1.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALF: Vec2 = Vec2::new(200.0, 300.0);

    fn seen(amount: f32, is_from_left: bool, x: f32, y: f32) -> Seen {
        let curl = Curl {
            amount,
            is_from_left,
        };
        curl.at(vec2(x, y), HALF, 1.0)
    }

    #[test]
    fn it_is_flat_at_both_ends() {
        for is_from_left in [false, true] {
            let side = if is_from_left { -1.0 } else { 1.0 };
            for x in [0.5, 77.5, 199.5] {
                for y in [-299.5, 0.5, 299.5] {
                    let first = seen(0.0, is_from_left, side * x, y);
                    assert_eq!((first.back.covered, first.shadow), (0.0, 0.0));
                    assert_eq!((first.front.covered, first.light), (1.0, 1.0));
                    assert!((first.front.place - vec2(side * x, y)).length() < 0.01);
                    assert_eq!(seen(0.0, is_from_left, -side * x, y).front.covered, 0.0);

                    let last = seen(1.0, is_from_left, -side * x, y);
                    assert!(last.back.covered > 0.99 && last.light == 1.0);
                    assert!((last.back.place - vec2(-side * x, y)).length() < 0.01);
                    let gone = seen(1.0, is_from_left, side * x, y);
                    assert!(gone.back.covered + gone.front.covered + gone.shadow < 0.01);
                }
            }
        }
    }

    #[test]
    fn it_is_bent_in_between() {
        // The lower corner comes first.
        assert!(seen(0.08, false, 199.0, 299.0).front.covered < 0.5);
        assert_eq!(seen(0.08, false, 199.0, -299.0).front.covered, 1.0);
        // Close to the spine, it is still there, and next to where it was, one sees what comes next.
        assert_eq!(seen(0.5, false, 5.5, 0.0).front.covered, 1.0);
        let next = seen(0.5, false, 180.5, 0.0);
        assert_eq!(next.back.covered + next.front.covered, 0.0);
        // It is never torn off at the spine.
        for i in 0..100 {
            for y in [-299.5, 299.5] {
                let seen = seen(i as f32 / 100.0, false, 0.5, y);
                assert!(seen.front.covered.max(seen.back.covered) > 0.49, "{i} {y}");
            }
        }
    }
}

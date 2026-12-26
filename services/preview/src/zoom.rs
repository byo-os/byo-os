//! Fingers that make a preview larger. The picture is only scaled and moved, so nothing else has to
//! know about it, and nothing is laid out again.

/// How large it can be made
const MOST: f64 = 6.0;

type Point = (f64, f64);

/// Where the picture is, around the middle of the space that it has
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zoom {
    pub scale: f64,
    pub x: f64,
    pub y: f64,
}

impl Default for Zoom {
    fn default() -> Self {
        Self {
            scale: 1.0,
            x: 0.0,
            y: 0.0,
        }
    }
}

impl Zoom {
    /// Whether there is anything to see that doesn't fit
    pub fn is_larger(&self) -> bool {
        self.scale > 1.001
    }

    /// The same, as if what was at `from` had been taken to `to` and was `times` as large.
    /// Beyond the limits, it follows less and less.
    pub fn pinched(&self, times: f64, from: Point, to: Point, space: Point) -> Self {
        let wanted = self.scale * times.max(0.001);
        let within = wanted.clamp(1.0, MOST);
        let scale = within * (wanted / within).powf(0.3);
        let along = |from: f64, to: f64, space: f64, old: f64| {
            let middle = space / 2.0;
            to - middle - (from - middle - old) / self.scale * scale
        };
        Self {
            scale,
            x: along(from.0, to.0, space.0, self.x),
            y: along(from.1, to.1, space.1, self.y),
        }
    }

    /// Within the limits, and without space next to it that it could fill
    pub fn settled(&self, size: Point, space: Point) -> Self {
        let scale = self.scale.clamp(1.0, MOST);
        let along = |at: f64, size: f64, space: f64| {
            let most = ((size * scale - space) / 2.0).max(0.0);
            at.clamp(-most, most)
        };
        Self {
            scale,
            x: along(self.x, size.0, space.0),
            y: along(self.y, size.1, space.1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPACE: Point = (200.0, 100.0);

    #[test]
    fn what_is_between_the_fingers_stays() {
        let zoom = Zoom::default().pinched(2.0, (150.0, 50.0), (150.0, 50.0), SPACE);
        // It was 50 from the middle, and would be 100 from it.
        assert_eq!((zoom.scale, zoom.x, zoom.y), (2.0, -50.0, 0.0));
        let back = zoom.pinched(0.5, (150.0, 50.0), (150.0, 50.0), SPACE);
        assert_eq!(back, Zoom::default());
        let moved = zoom.pinched(1.0, (10.0, 10.0), (15.0, 0.0), SPACE);
        assert_eq!((moved.x, moved.y), (-45.0, -10.0));
    }

    #[test]
    fn limits() {
        let far = Zoom::default().pinched(100.0, (0.0, 0.0), (0.0, 0.0), SPACE);
        assert!(far.scale > MOST && far.scale < 3.0 * MOST);
        assert_eq!(far.settled(SPACE, SPACE).scale, MOST);
        let small = Zoom::default().pinched(0.5, (0.0, 0.0), (0.0, 0.0), SPACE);
        assert!(small.scale < 1.0 && small.scale > 0.5);
        assert_eq!(small.settled(SPACE, SPACE), Zoom::default());
        // A picture that is 100 wide has to be larger than 200 to leave the middle.
        let zoom = Zoom {
            scale: 3.0,
            x: 80.0,
            y: 80.0,
        };
        let settled = zoom.settled((100.0, 20.0), SPACE);
        assert_eq!((settled.x, settled.y), (50.0, 0.0));
    }
}

//! Where things are: transforms, rectangles and round corners, without anything of Windows

/// `a b c d` as in CSS, and how far it moves
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub m: [f32; 4],
    pub x: f32,
    pub y: f32,
}

impl Affine {
    pub const IDENTITY: Self = Self {
        m: [1.0, 0.0, 0.0, 1.0],
        x: 0.0,
        y: 0.0,
    };

    pub fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        let [a, b, c, d] = self.m;
        (a * x + c * y + self.x, b * x + d * y + self.y)
    }

    /// First `inner`, then this
    pub fn then_inner(&self, inner: &Self) -> Self {
        let [a, b, c, d] = self.m;
        let [e, f, g, h] = inner.m;
        let (x, y) = self.apply(inner.x, inner.y);
        Self {
            m: [a * e + c * f, b * e + d * f, a * g + c * h, b * g + d * h],
            x,
            y,
        }
    }

    pub fn inverse(&self) -> Option<Self> {
        let [a, b, c, d] = self.m;
        let det = a * d - b * c;
        if det.abs() < 1e-9 || !det.is_finite() {
            return None;
        }
        let m = [d / det, -b / det, -c / det, a / det];
        Some(Self {
            m,
            x: -(m[0] * self.x + m[2] * self.y),
            y: -(m[1] * self.x + m[3] * self.y),
        })
    }

    /// From an element to its parent: its rectangle there, and what turns it around its center
    pub fn of(rect: [f32; 4], transform: Option<[f32; 4]>) -> Self {
        let [x, y, w, h] = rect;
        let Some([a, b, c, d]) = transform else {
            return Self {
                x,
                y,
                ..Self::IDENTITY
            };
        };
        let (cx, cy) = (w / 2.0, h / 2.0);
        Self {
            m: [a, b, c, d],
            x: x + cx - (a * cx + c * cy),
            y: y + cy - (b * cx + d * cy),
        }
    }

    /// It is neither turned nor skewed.
    pub fn is_straight(&self) -> bool {
        self.m[1].abs() < 1e-4 && self.m[2].abs() < 1e-4
    }

    /// It only moves.
    pub fn is_plain(&self) -> bool {
        self.is_straight() && (self.m[0] - 1.0).abs() < 1e-4 && (self.m[3] - 1.0).abs() < 1e-4
    }

    /// The smallest rectangle around another one, as `x y width height`
    pub fn bounds(&self, [x, y, w, h]: [f32; 4]) -> [f32; 4] {
        let corners =
            [(x, y), (x + w, y), (x, y + h), (x + w, y + h)].map(|(x, y)| self.apply(x, y));
        let least = |f: fn(&(f32, f32)) -> f32| corners.iter().map(f).fold(f32::INFINITY, f32::min);
        let most =
            |f: fn(&(f32, f32)) -> f32| corners.iter().map(f).fold(f32::NEG_INFINITY, f32::max);
        let (left, top) = (least(|c| c.0), least(|c| c.1));
        [left, top, most(|c| c.0) - left, most(|c| c.1) - top]
    }
}

/// A rectangle with round corners: how far each of them goes along both edges. Top left, top right, bottom right,
/// bottom left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rounded {
    /// Left, top, right, bottom
    pub edges: [f32; 4],
    pub radii: [[f32; 2]; 4],
}

impl Rounded {
    /// The corners are made smaller if they don't fit.
    pub fn new([x, y, w, h]: [f32; 4], radii: [f32; 4]) -> Self {
        let fits = |a: f32, b: f32, length: f32| {
            if a + b > length {
                length / (a + b)
            } else {
                1.0
            }
        };
        let [tl, tr, br, bl] = radii.map(|r| r.max(0.0));
        let by = [
            fits(tl, tr, w),
            fits(bl, br, w),
            fits(tl, bl, h),
            fits(tr, br, h),
        ];
        let by = by.into_iter().fold(1.0, f32::min).max(0.0);
        Self {
            edges: [x, y, x + w, y + h],
            radii: [tl, tr, br, bl].map(|r| [r * by; 2]),
        }
    }

    pub fn is_empty(&self) -> bool {
        let [left, top, right, bottom] = self.edges;
        right <= left || bottom <= top
    }

    /// What is left without so much of the top, right, bottom and left. With less than nothing, it is larger, but corners
    /// that aren't round stay so.
    pub fn inset(&self, by: [f32; 4]) -> Self {
        let [top, right, bottom, left] = by;
        let e = self.edges;
        let less = |[x, y]: [f32; 2], dx: f32, dy: f32| match x > 0.0 && y > 0.0 {
            true => [(x - dx).max(0.0), (y - dy).max(0.0)],
            false => [0.0; 2],
        };
        let r = self.radii;
        Self {
            edges: [e[0] + left, e[1] + top, e[2] - right, e[3] - bottom],
            radii: [
                less(r[0], left, top),
                less(r[1], right, top),
                less(r[2], right, bottom),
                less(r[3], left, bottom),
            ],
        }
    }

    /// The radius of all corners, if they are the same
    pub fn radius(&self) -> Option<f32> {
        let first = self.radii[0][0];
        let mut all = self.radii.iter().flatten();
        all.all(|r| (r - first).abs() < 0.01).then_some(first)
    }

    pub fn rect(&self) -> [f32; 4] {
        let [left, top, right, bottom] = self.edges;
        [left, top, right - left, bottom - top]
    }
}

/// The nine parts of a picture of which only the middle is stretched: from where, and to where, each `x y width height`.
/// `corner` is how much of it isn't stretched, at each end.
pub fn nine(from: [f32; 2], to: [f32; 2], corner: [f32; 2]) -> Vec<([f32; 4], [f32; 4])> {
    let cuts = |from: f32, to: f32, corner: f32| -> Vec<([f32; 2], [f32; 2])> {
        if (from - to).abs() < 0.01 || from <= 2.0 * corner {
            return vec![([0.0, from], [0.0, to])];
        }
        let middle = to - 2.0 * corner;
        // Only the middle of the middle, so that nothing of the corners gets into it.
        let half = from / 2.0;
        vec![
            ([0.0, corner], [0.0, corner]),
            ([half - 0.5, 1.0], [corner, middle]),
            ([from - corner, corner], [to - corner, corner]),
        ]
    };
    let across = cuts(from[0], to[0], corner[0]);
    let down = cuts(from[1], to[1], corner[1]);
    let mut parts = Vec::new();
    for (fy, ty) in &down {
        for (fx, tx) in &across {
            if tx[1] > 0.0 && ty[1] > 0.0 {
                parts.push(([fx[0], fy[0], fx[1], fy[1]], [tx[0], ty[0], tx[1], ty[1]]));
            }
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let turned = Affine::of([10.0, 20.0, 40.0, 20.0], Some([0.0, 1.0, -1.0, 0.0]));
        // The center stays where it is.
        assert_eq!(turned.apply(20.0, 10.0), (30.0, 30.0));
        let back = turned.inverse().unwrap();
        let (x, y) = back.apply(30.0, 30.0);
        assert!((x - 20.0).abs() < 1e-4 && (y - 10.0).abs() < 1e-4);
        let moved = Affine::of([5.0, 6.0, 1.0, 1.0], None);
        let both = moved.then_inner(&turned);
        assert_eq!(both.apply(20.0, 10.0), (35.0, 36.0));
        assert!(moved.is_plain() && !turned.is_straight());
        assert_eq!(
            turned.bounds([0.0, 0.0, 40.0, 20.0]),
            [20.0, 10.0, 20.0, 40.0]
        );
    }

    #[test]
    fn corners() {
        let all = Rounded::new([0.0, 0.0, 20.0, 10.0], [99.0; 4]);
        assert_eq!(all.radius(), Some(5.0));
        let inner = all.inset([1.0, 2.0, 1.0, 2.0]);
        assert_eq!(inner.edges, [2.0, 1.0, 18.0, 9.0]);
        assert_eq!(inner.radii[0], [3.0, 4.0]);
        assert_eq!(inner.radius(), None);
        let hard = Rounded::new([0.0, 0.0, 20.0, 10.0], [0.0; 4]).inset([-3.0; 4]);
        assert_eq!(hard.radius(), Some(0.0));
        assert_eq!(hard.rect(), [-3.0, -3.0, 26.0, 16.0]);
    }

    #[test]
    fn nine_parts() {
        let parts = nine([9.0, 9.0], [100.0, 9.0], [4.0, 4.0]);
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[1], ([4.0, 0.0, 1.0, 9.0], [4.0, 0.0, 92.0, 9.0]));
        assert_eq!(parts[2].1, [96.0, 0.0, 4.0, 9.0]);
        assert_eq!(nine([9.0, 9.0], [100.0, 50.0], [4.0, 4.0]).len(), 9);
    }
}

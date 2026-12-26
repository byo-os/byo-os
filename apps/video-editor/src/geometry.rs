//! What a crop and turning do to a picture, and how it is fitted into another shape.

/// How small a part of a picture can be, in its pixels
pub const LEAST: f64 = 16.0;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    pub fn whole((w, h): (f64, f64)) -> Self {
        Self::new(0.0, 0.0, w, h)
    }

    /// The same with everything larger
    pub fn times(self, by: f64) -> Self {
        Self::new(self.x * by, self.y * by, self.w * by, self.h * by)
    }

    /// Whole pixels, and an even number of them, as most formats need that
    pub fn rounded(self, (w, h): (f64, f64)) -> Self {
        let side = |side: f64, most: f64| {
            let even = (side / 2.0).round() * 2.0;
            let most = (most / 2.0).floor() * 2.0;
            even.clamp(2.0, most.max(2.0))
        };
        let (width, height) = (side(self.w, w), side(self.h, h));
        Self {
            x: self.x.round().clamp(0.0, (w - width).max(0.0)),
            y: self.y.round().clamp(0.0, (h - height).max(0.0)),
            w: width,
            h: height,
        }
    }
}

/// How a picture is turned: first mirrored from left to right, then turned to the right by some quarters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Turn {
    pub quarters: u8,
    pub is_mirrored: bool,
}

impl Turn {
    /// As it is seen now, turned to the right once more
    pub fn right(self) -> Self {
        Self {
            quarters: (self.quarters + 1) % 4,
            ..self
        }
    }

    pub fn left(self) -> Self {
        self.right().right().right()
    }

    /// As it is seen now, mirrored from left to right. What was turned to the right is turned to the left then.
    pub fn mirrored(self) -> Self {
        Self {
            quarters: (4 - self.quarters) % 4,
            is_mirrored: !self.is_mirrored,
        }
    }

    /// Mirrored from top to bottom
    pub fn flipped(self) -> Self {
        self.mirrored().right().right()
    }

    pub fn is_sideways(self) -> bool {
        self.quarters % 2 == 1
    }

    pub fn size(self, (w, h): (f64, f64)) -> (f64, f64) {
        if self.is_sideways() { (h, w) } else { (w, h) }
    }

    /// Where a part of a picture of some size is once that is turned
    pub fn apply(self, rect: Rect, size: (f64, f64)) -> Rect {
        let mut rect = rect;
        let (mut width, mut height) = size;
        if self.is_mirrored {
            rect.x = width - rect.x - rect.w;
        }
        for _ in 0..self.quarters {
            rect = Rect::new(height - rect.y - rect.h, rect.x, rect.h, rect.w);
            (width, height) = (height, width);
        }
        rect
    }

    /// The other way round: `size` is still that of the picture before it is turned.
    pub fn undo(self, rect: Rect, size: (f64, f64)) -> Rect {
        let mut rect = rect;
        let (mut width, mut height) = self.size(size);
        for _ in 0..self.quarters {
            rect = Rect::new(rect.y, width - rect.x - rect.w, rect.h, rect.w);
            (width, height) = (height, width);
        }
        if self.is_mirrored {
            rect.x = width - rect.x - rect.w;
        }
        rect
    }
}

/// As large as it can be in some space, in the middle of it
pub fn fit(size: (f64, f64), space: (f64, f64)) -> Rect {
    if size.0 <= 0.0 || size.1 <= 0.0 {
        return Rect::whole(space);
    }
    let scale = (space.0 / size.0).min(space.1 / size.1).max(0.0);
    let (w, h) = (size.0 * scale, size.1 * scale);
    Rect::new((space.0 - w) / 2.0, (space.1 - h) / 2.0, w, h)
}

/// A corner or side of a frame that someone drags: -1 is the left or top one, and 1 the right or bottom one.
/// With neither, it is the whole frame.
pub type Handle = (i8, i8);

pub const HANDLES: [Handle; 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
];

/// The frame `from`, after one of its handles was moved by `by`. It stays inside of `space`, and keeps its
/// proportions if there is a `ratio` of width to height.
pub fn drag(
    from: Rect,
    (across, down): Handle,
    by: (f64, f64),
    space: (f64, f64),
    ratio: Option<f64>,
) -> Rect {
    if (across, down) == (0, 0) {
        return Rect {
            x: (from.x + by.0).clamp(0.0, (space.0 - from.w).max(0.0)),
            y: (from.y + by.1).clamp(0.0, (space.1 - from.h).max(0.0)),
            ..from
        };
    }
    // What isn't dragged stays where it is, or the middle if it is in the other direction.
    let most = |side: i8, start: f64, length: f64, space: f64| match side {
        1 => space - start,
        -1 => start + length,
        _ if ratio.is_some() => 2.0 * (start + length / 2.0).min(space - start - length / 2.0),
        _ => length,
    };
    let most_w = most(across, from.x, from.w, space.0);
    let most_h = most(down, from.y, from.h, space.1);
    let (mut w, mut h) = (
        from.w + f64::from(across) * by.0,
        from.h + f64::from(down) * by.1,
    );
    match ratio {
        Some(ratio) => {
            w = match (across, down) {
                (0, _) => h * ratio,
                (_, 0) => w,
                _ => w.max(h * ratio),
            };
            let least = LEAST.max(LEAST * ratio);
            w = w.max(least).min(most_w).min(most_h * ratio);
            h = w / ratio;
        }
        None => {
            w = w.max(LEAST).min(most_w);
            h = h.max(LEAST).min(most_h);
        }
    }
    let place = |side: i8, start: f64, old: f64, new: f64| match side {
        1 => start,
        -1 => start + old - new,
        _ => start + (old - new) / 2.0,
    };
    Rect {
        x: place(across, from.x, from.w, w),
        y: place(down, from.y, from.h, h),
        w,
        h,
    }
}

/// The largest frame of some proportions, as close to the middle of the one before as possible
pub fn with_ratio(from: Rect, ratio: f64, space: (f64, f64)) -> Rect {
    let best = fit((ratio, 1.0), space);
    let (x, y) = (from.x + from.w / 2.0, from.y + from.h / 2.0);
    Rect {
        x: (x - best.w / 2.0).clamp(0.0, (space.0 - best.w).max(0.0)),
        y: (y - best.h / 2.0).clamp(0.0, (space.1 - best.h).max(0.0)),
        ..best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (f64, f64) = (400.0, 200.0);

    fn all() -> impl Iterator<Item = Turn> {
        (0..8).map(|i| Turn {
            quarters: i % 4,
            is_mirrored: i > 3,
        })
    }

    #[test]
    fn turning_and_back() {
        let corner = Rect::new(10.0, 20.0, 100.0, 50.0);
        let right = Turn::default().right();
        // What was at the top left is at the top right.
        assert_eq!(
            right.apply(corner, SIZE),
            Rect::new(130.0, 10.0, 50.0, 100.0)
        );
        assert_eq!(right.size(SIZE), (200.0, 400.0));
        let mirrored = Turn::default().mirrored();
        assert_eq!(
            mirrored.apply(corner, SIZE),
            Rect::new(290.0, 20.0, 100.0, 50.0)
        );
        let flipped = Turn::default().flipped();
        assert_eq!(
            flipped.apply(corner, SIZE),
            Rect::new(10.0, 130.0, 100.0, 50.0)
        );
        for turn in all() {
            let there = turn.apply(corner, SIZE);
            assert_eq!(turn.undo(there, SIZE), corner, "{turn:?}");
            assert_eq!(turn.left().right(), turn);
            assert_eq!(turn.mirrored().mirrored(), turn);
            assert_eq!(turn.flipped().flipped(), turn);
        }
    }

    #[test]
    fn mirroring_is_about_what_one_sees() {
        let corner = Rect::new(10.0, 20.0, 100.0, 50.0);
        for turn in all() {
            let seen = turn.apply(corner, SIZE);
            let width = turn.size(SIZE).0;
            let expected = Rect {
                x: width - seen.x - seen.w,
                ..seen
            };
            assert_eq!(turn.mirrored().apply(corner, SIZE), expected, "{turn:?}");
        }
    }

    #[test]
    fn fitting() {
        assert_eq!(
            fit((200.0, 100.0), (100.0, 100.0)),
            Rect::new(0.0, 25.0, 100.0, 50.0)
        );
        assert_eq!(fit((0.0, 0.0), SIZE), Rect::whole(SIZE));
    }

    #[test]
    fn dragging_a_frame() {
        let frame = Rect::new(100.0, 50.0, 100.0, 100.0);
        let moved = drag(frame, (0, 0), (500.0, -10.0), SIZE, None);
        assert_eq!(moved, Rect::new(300.0, 40.0, 100.0, 100.0));
        let wider = drag(frame, (-1, 0), (-30.0, 99.0), SIZE, None);
        assert_eq!(wider, Rect::new(70.0, 50.0, 130.0, 100.0));
        // The other side stays, however far it goes.
        let least = drag(frame, (-1, -1), (900.0, 900.0), SIZE, None);
        assert_eq!(least, Rect::new(184.0, 134.0, LEAST, LEAST));
        let most = drag(frame, (1, 1), (900.0, 900.0), SIZE, None);
        assert_eq!(most, Rect::new(100.0, 50.0, 300.0, 150.0));
    }

    #[test]
    fn frames_keep_their_proportions() {
        let frame = Rect::new(100.0, 50.0, 100.0, 100.0);
        for handle in HANDLES {
            for by in [(500.0, 500.0), (-500.0, -500.0), (7.0, -3.0), (0.0, 0.0)] {
                for ratio in [1.0, 16.0 / 9.0, 9.0 / 16.0] {
                    let r = drag(frame, handle, by, SIZE, Some(ratio));
                    let is_inside = r.x >= -1e-9
                        && r.y >= -1e-9
                        && r.x + r.w <= SIZE.0 + 1e-9
                        && r.y + r.h <= SIZE.1 + 1e-9;
                    assert!(is_inside, "{handle:?} {by:?} {r:?}");
                    assert!((r.w / r.h - ratio).abs() < 1e-9, "{handle:?} {r:?}");
                    assert!(r.w > 15.9 && r.h > 15.9, "{handle:?} {r:?}");
                }
            }
        }
        let wide = with_ratio(Rect::new(300.0, 0.0, 100.0, 100.0), 1.0, SIZE);
        assert_eq!(wide, Rect::new(200.0, 0.0, 200.0, 200.0));
    }

    #[test]
    fn whole_pixels() {
        let rect = Rect::new(0.4, 10.6, 101.2, 398.0).rounded((101.0, 399.0));
        assert_eq!(rect, Rect::new(0.0, 1.0, 100.0, 398.0));
    }
}

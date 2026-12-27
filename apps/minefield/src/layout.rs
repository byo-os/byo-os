//! How large the cells are, and which one is where someone points.

use crate::board::Size;

/// How large cells are at first, and how small and large they can get
pub const CELL: f64 = 28.0;
pub const LEAST: f64 = 12.0;
pub const MOST: f64 = 96.0;

/// How small they are on a phone, for fingers. A field that doesn't fit then scrolls.
pub const FINGER: f64 = 34.0;

/// The frame around them
pub const FRAME: f64 = 8.0;

/// What is free around that
pub const MARGIN: f64 = 12.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    size: Size,
    pub cell: f64,
    /// Where the first cell is
    pub left: f64,
    pub top: f64,
}

/// How much space a field needs with cells of that size
pub fn needed(size: Size, cell: f64) -> (f64, f64) {
    let of = |count: usize| count as f64 * cell + 2.0 * FRAME;
    // There is something above it already.
    (of(size.width) + 2.0 * MARGIN, of(size.height) + MARGIN)
}

impl Layout {
    /// `least` is how small cells can get.
    pub fn new(size: Size, (width, height): (f64, f64), least: f64) -> Self {
        let (around, below) = needed(size, 0.0);
        let cell = ((width - around) / size.width as f64)
            .min((height - below) / size.height as f64)
            .floor()
            .clamp(least, MOST);
        let (all_width, all_height) = needed(size, cell);
        Self {
            size,
            cell,
            left: ((width - all_width) / 2.0).max(0.0).floor() + MARGIN + FRAME,
            top: ((height - all_height) / 2.0).max(0.0).floor() + FRAME,
        }
    }

    /// How large the field is, which is at least all of the space
    pub fn whole(&self, (width, height): (f64, f64)) -> (f64, f64) {
        let (all_width, all_height) = needed(self.size, self.cell);
        (width.max(all_width), height.max(all_height))
    }

    /// Where a cell is
    pub fn place(&self, at: usize) -> (f64, f64) {
        let (x, y) = (at % self.size.width, at / self.size.width);
        (
            self.left + x as f64 * self.cell,
            self.top + y as f64 * self.cell,
        )
    }

    /// The frame: from the left, from the top, and how wide and high
    pub fn frame(&self) -> [f64; 4] {
        let of = |count: usize| count as f64 * self.cell + 2.0 * FRAME;
        [
            self.left - FRAME,
            self.top - FRAME,
            of(self.size.width),
            of(self.size.height),
        ]
    }

    pub fn hit(&self, (x, y): (f64, f64)) -> Option<usize> {
        let column = ((x - self.left) / self.cell).floor();
        let row = ((y - self.top) / self.cell).floor();
        let is_in = |n: f64, count: usize| (0.0..count as f64).contains(&n);
        let is_there = is_in(column, self.size.width) && is_in(row, self.size.height);
        is_there.then(|| row as usize * self.size.width + column as usize)
    }

    /// Where an arrow key leads
    pub fn go(&self, at: usize, key: &str) -> Option<usize> {
        let Size { width, height, .. } = self.size;
        let (x, y) = (at % width, at / width);
        let (x, y) = match key {
            "ArrowLeft" => (x.saturating_sub(1), y),
            "ArrowRight" => ((x + 1).min(width - 1), y),
            "ArrowUp" => (x, y.saturating_sub(1)),
            "ArrowDown" => (x, (y + 1).min(height - 1)),
            "Home" => (0, y),
            "End" => (width - 1, y),
            "PageUp" => (x, 0),
            "PageDown" => (x, height - 1),
            _ => return None,
        };
        Some(y * width + x)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Level;

    #[test]
    fn everything_fits() {
        for level in Level::TIMED {
            let size = level.size().unwrap();
            let layout = Layout::new(size, needed(size, CELL), LEAST);
            assert_eq!(layout.cell, CELL);
            assert_eq!((layout.left, layout.top), (MARGIN + FRAME, FRAME));
            for (width, height) in [(500.0, 300.0), (1200.0, 700.0), (640.0, 1000.0)] {
                let layout = Layout::new(size, (width, height), LEAST);
                let [left, top, wide, high] = layout.frame();
                assert!(left >= 0.0 && left + wide <= width, "{layout:?}");
                assert!(top >= 0.0 && top + high <= height, "{layout:?}");
            }
        }
        let size = Level::Expert.size().unwrap();
        assert_eq!(Layout::new(size, (10.0, 10.0), LEAST).cell, LEAST);
    }

    #[test]
    fn fingers_need_large_cells() {
        let space = (390.0, 600.0);
        let of = |level: Level| Layout::new(level.size().unwrap(), space, FINGER);
        let beginner = of(Level::Beginner);
        assert!(beginner.cell > FINGER && beginner.whole(space) == space);
        let expert = of(Level::Expert);
        assert_eq!(expert.cell, FINGER);
        assert!(expert.whole(space).0 > 1000.0);
    }

    #[test]
    fn cells_and_points() {
        let size = Size::new(12, 9, 10);
        let layout = Layout::new(size, (700.0, 400.0), LEAST);
        for at in 0..size.count() {
            let (x, y) = layout.place(at);
            assert_eq!(layout.hit((x + 0.5, y + 0.5)), Some(at));
            let end = layout.cell - 0.5;
            assert_eq!(layout.hit((x + end, y + end)), Some(at));
        }
        let (x, y) = layout.place(0);
        assert_eq!(layout.hit((x - 1.0, y + 1.0)), None);
        let (x, y) = layout.place(size.count() - 1);
        assert_eq!(layout.hit((x + layout.cell + 1.0, y + 1.0)), None);
    }

    #[test]
    fn arrows() {
        let layout = Layout::new(Size::new(10, 9, 10), (700.0, 400.0), LEAST);
        let go = |at, key| layout.go(at, key).unwrap();
        assert_eq!([go(0, "ArrowLeft"), go(0, "ArrowUp")], [0, 0]);
        assert_eq!([go(9, "ArrowRight"), go(12, "ArrowRight")], [9, 13]);
        assert_eq!([go(12, "ArrowDown"), go(85, "ArrowDown")], [22, 85]);
        assert_eq!([go(15, "Home"), go(15, "End")], [10, 19]);
        assert_eq!([go(15, "PageUp"), go(15, "PageDown")], [5, 85]);
        assert_eq!(layout.go(0, "a"), None);
    }
}

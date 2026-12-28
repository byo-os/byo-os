//! Where pinned apps are, and where one goes that is dragged. Nothing here knows about the screen or anyone's apps.
//!
//! Where something is held says all: next to another one, that makes space, and on its icon, both become a folder.

use crate::place::Area;

/// Above an icon with its name below it, and before one with its name next to it
const ABOVE: f64 = 10.0;
const BEFORE: f64 = 8.0;
/// How close the middles of two icons have to be to make a folder of them
const NEAR: f64 = 24.0;
/// Places of pages get larger if there is space, but not so much that nothing belongs together.
const WIDER: f64 = 1.4;
const HIGHER: f64 = 1.25;

const TILE: (f64, f64) = (104.0, 104.0);
const ICON: f64 = 48.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grid {
    pub columns: usize,
    /// How many of them a page has. Without pages, there are as many as needed.
    pub rows: Option<usize>,
    pub cell: (f64, f64),
    pub icon: f64,
    /// Names are next to the icons.
    pub is_list: bool,
    /// Where the first one is
    start: (f64, f64),
}

/// Where something would go
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Aim {
    /// To this place, counted without itself
    Place(usize),
    /// Onto the one that is at this place now
    Join(usize),
}

impl Grid {
    /// As many as fit next to each other
    pub fn tiles(width: f64) -> Self {
        let columns = (width / TILE.0).floor().max(1.0);
        Self {
            columns: columns as usize,
            rows: None,
            cell: (width / columns, TILE.1),
            icon: ICON,
            is_list: false,
            start: (0.0, 0.0),
        }
    }

    /// One below the other
    pub fn list(width: f64, height: f64, icon: f64) -> Self {
        Self {
            columns: 1,
            rows: None,
            cell: (width, height),
            icon,
            is_list: true,
            start: (0.0, 0.0),
        }
    }

    /// Pages of this size. `cell` is the least that each needs.
    pub fn pages((width, height): (f64, f64), cell: (f64, f64), icon: f64) -> Self {
        let columns = (width / cell.0).floor().max(1.0);
        let rows = (height / cell.1).floor().max(1.0);
        let cell = (
            (width / columns).min(cell.0 * WIDER),
            (height / rows).min(cell.1 * HIGHER),
        );
        Self {
            columns: columns as usize,
            rows: Some(rows as usize),
            cell,
            icon,
            is_list: false,
            start: (((width - columns * cell.0) / 2.0).max(0.0), 0.0),
        }
    }

    pub fn capacity(&self) -> usize {
        self.rows.map_or(usize::MAX, |rows| rows * self.columns)
    }

    /// How high so many are
    pub fn height(&self, count: usize) -> f64 {
        count.div_ceil(self.columns) as f64 * self.cell.1
    }

    /// The left upper corner of a place
    pub fn place(&self, at: usize) -> (f64, f64) {
        let (column, row) = (at % self.columns, at / self.columns);
        (
            self.start.0 + column as f64 * self.cell.0,
            self.start.1 + row as f64 * self.cell.1,
        )
    }

    pub fn icon_area(&self, at: usize) -> Area {
        let (x, y) = self.place(at);
        let (left, top) = match self.is_list {
            true => (BEFORE, (self.cell.1 - self.icon) / 2.0),
            false => ((self.cell.0 - self.icon) / 2.0, ABOVE),
        };
        [x + left, y + top, self.icon, self.icon]
    }

    /// The place that is there, or the closest one
    fn nearest(&self, (x, y): (f64, f64)) -> usize {
        let column = ((x - self.start.0) / self.cell.0).floor().max(0.0) as usize;
        let row = ((y - self.start.1) / self.cell.1).floor().max(0.0) as usize;
        let row = self.rows.map_or(row, |rows| row.min(rows - 1));
        row * self.columns + column.min(self.columns - 1)
    }

    /// The place that is right there
    pub fn hit(&self, (x, y): (f64, f64)) -> Option<usize> {
        let at = self.nearest((x, y));
        let (left, top) = self.place(at);
        let is_in =
            (left..left + self.cell.0).contains(&x) && (top..top + self.cell.1).contains(&y);
        is_in.then_some(at)
    }

    /// Where something goes whose middle is there. `count` are all that one sees on the page, with the `gap` that is
    /// left free for it.
    pub fn aim(
        &self,
        at: (f64, f64),
        count: usize,
        gap: Option<usize>,
        can_join: impl Fn(usize) -> bool,
    ) -> Aim {
        let others = count - usize::from(gap.is_some());
        let place = self.nearest(at);
        if place >= count {
            return Aim::Place(others);
        }
        if gap == Some(place) {
            return Aim::Place(place);
        }
        let [left, top, width, height] = self.icon_area(place);
        let (x, y) = (at.0 - left - width / 2.0, at.1 - top - height / 2.0);
        let (is_near, is_after) = match self.is_list {
            true => (y.abs() <= self.cell.1 / 4.0, y > 0.0),
            false => (x.hypot(y) <= NEAR, x > 0.0),
        };
        if is_near && can_join(place) {
            return Aim::Join(place);
        }
        let own = place - usize::from(gap.is_some_and(|gap| gap < place));
        Aim::Place(own + usize::from(is_after))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_they_are() {
        let grid = Grid::tiles(530.0);
        assert_eq!((grid.columns, grid.cell), (5, (106.0, 104.0)));
        assert_eq!(grid.place(6), (106.0, 104.0));
        assert_eq!(grid.icon_area(0), [29.0, 10.0, 48.0, 48.0]);
        assert_eq!(grid.hit((110.0, 110.0)), Some(6));
        assert_eq!(grid.hit((540.0, 0.0)), None);
        assert_eq!((grid.height(5), grid.height(6)), (104.0, 208.0));
        assert_eq!(grid.capacity(), usize::MAX);
        assert_eq!(Grid::tiles(20.0).columns, 1);

        let list = Grid::list(240.0, 32.0, 24.0);
        assert_eq!(list.icon_area(2), [8.0, 68.0, 24.0, 24.0]);
        assert_eq!(list.hit((200.0, 40.0)), Some(1));
    }

    #[test]
    fn pages_are_in_the_middle() {
        let grid = Grid::pages((1000.0, 500.0), (120.0, 120.0), 64.0);
        assert_eq!((grid.columns, grid.rows), (8, Some(4)));
        assert_eq!(grid.capacity(), 32);
        assert_eq!(grid.cell, (125.0, 125.0));
        // Few on a large screen don't fill it.
        let grid = Grid::pages((230.0, 100.0), (120.0, 120.0), 64.0);
        assert_eq!((grid.columns, grid.rows), (1, Some(1)));
        assert_eq!(grid.place(0), ((230.0 - 168.0) / 2.0, 0.0));
    }

    #[test]
    fn next_to_others_or_onto_them() {
        // Three places of 100 in a row, and the first one was taken away.
        let grid = Grid::pages((300.0, 100.0), (100.0, 100.0), 48.0);
        let aim = |x: f64, gap| grid.aim((x, 34.0), 3, gap, |_| true);
        assert_eq!(aim(50.0, Some(0)), Aim::Place(0));
        // Before the next one, it is still where it was.
        assert_eq!(aim(110.0, Some(0)), Aim::Place(0));
        assert_eq!(aim(150.0, Some(0)), Aim::Join(1));
        assert_eq!(aim(190.0, Some(0)), Aim::Place(1));
        // That one has made space, so nothing changes any more.
        assert_eq!(aim(190.0, Some(1)), Aim::Place(1));
        assert_eq!(aim(110.0, Some(1)), Aim::Place(1));
        assert_eq!(aim(90.0, Some(1)), Aim::Place(1));
        assert_eq!(aim(10.0, Some(1)), Aim::Place(0));
        // Not everything can be in a folder.
        let alone = |x: f64| grid.aim((x, 34.0), 3, Some(0), |_| false);
        assert_eq!((alone(149.0), alone(151.0)), (Aim::Place(0), Aim::Place(1)));
        // After all others
        assert_eq!(grid.aim((290.0, 34.0), 2, Some(0), |_| true), Aim::Place(1));
        assert_eq!(grid.aim((290.0, 34.0), 2, None, |_| true), Aim::Place(2));

        let list = Grid::list(200.0, 32.0, 24.0);
        let aim = |y: f64| list.aim((100.0, y), 3, Some(0), |_| true);
        assert_eq!(aim(34.0), Aim::Place(0));
        assert_eq!(aim(48.0), Aim::Join(1));
        assert_eq!(aim(62.0), Aim::Place(1));
        assert_eq!(aim(500.0), Aim::Place(2));
    }
}

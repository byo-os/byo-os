//! Where files are on the desktop, which has to show all of them without scrolling.
//!
//! The grid is as people want it while there is space. With more files, it gets denser, and then
//! icons get smaller, down to a size at which one can still read the names. What doesn't fit
//! even then is in a stack at the end. Where people have put files is only read here, so if the
//! screen gets smaller, they are elsewhere only until it is large again.

pub type Point = (f64, f64);

/// How large icons can get if there isn't enough space
const SMALLER: [u32; 9] = [160, 128, 96, 80, 64, 56, 48, 40, 32];

/// A narrower column can't have names that one can read.
const NARROWEST: f64 = 76.0;

/// Where someone has put a file: its middle, from the nearest edges. From the right and the bottom,
/// it is negative.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot(pub f64, pub f64);

impl Spot {
    pub fn of((x, y): Point, area: Point) -> Self {
        let from = |at: f64, length: f64| if at <= length / 2.0 { at } else { at - length };
        Self(from(x, area.0), from(y, area.1))
    }

    pub fn at(self, area: Point) -> Point {
        let to = |at: f64, length: f64| if at < 0.0 { at + length } else { at };
        (to(self.0, area.0), to(self.1, area.1))
    }

    fn is_in(self, area: Point) -> bool {
        let (x, y) = self.at(area);
        (0.0..=area.0).contains(&x) && (0.0..=area.1).contains(&y)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grid {
    pub columns: usize,
    pub rows: usize,
    /// From one column to the next. What is left over goes between them.
    pitch: Point,
    pub tile: Point,
    /// How large icons are
    pub icon: u32,
    /// There is less space around them.
    pub is_tight: bool,
}

impl Grid {
    fn new(area: Point, icon: u32, is_tight: bool) -> Self {
        let size = f64::from(icon);
        let tile = match is_tight {
            true => ((size + 24.0).max(NARROWEST), size + 44.0),
            false => (size + 48.0, size + 54.0),
        };
        let count = |length: f64, one: f64| (length / one).floor().max(1.0) as usize;
        let columns = count(area.0, tile.0);
        Self {
            columns,
            rows: count(area.1, tile.1),
            pitch: ((area.0 / columns as f64).max(tile.0), tile.1),
            tile,
            icon,
            is_tight,
        }
    }

    pub fn capacity(&self) -> usize {
        self.columns * self.rows
    }

    /// The upper left corner of a cell. They are counted in the way that one reads.
    pub fn corner(&self, cell: usize) -> Point {
        let (column, row) = (cell % self.columns, cell / self.columns);
        let space = (self.pitch.0 - self.tile.0) / 2.0;
        // Text is only sharp on whole pixels.
        let x = (column as f64 * self.pitch.0 + space).round();
        (x, (row as f64 * self.pitch.1).round())
    }

    pub fn middle(&self, cell: usize) -> Point {
        let (x, y) = self.corner(cell);
        (x + self.tile.0 / 2.0, y + self.tile.1 / 2.0)
    }

    pub fn nearest(&self, (x, y): Point) -> usize {
        let at = |x: f64, one: f64, count: usize| ((x / one).max(0.0) as usize).min(count - 1);
        at(y, self.pitch.1, self.rows) * self.columns + at(x, self.pitch.0, self.columns)
    }

    /// The nearest one that isn't taken
    fn nearest_free(&self, to: Point, taken: &[bool]) -> Option<usize> {
        let free = (0..self.capacity()).filter(|cell| !taken[*cell]);
        free.min_by(|a, b| {
            let far = |cell: usize| distance(self.middle(cell), to);
            far(*a).total_cmp(&far(*b))
        })
    }
}

fn distance(a: Point, b: Point) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// Something that wants a cell
#[derive(Debug, Clone, Copy, Default)]
pub struct Item {
    /// The stack that it is in, which is open
    pub of: Option<usize>,
    pub spot: Option<Spot>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum What {
    Item(usize),
    /// Those that there is no space for, and the stack that they are of, if any
    More(Option<usize>, Vec<usize>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    pub what: What,
    pub cell: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub grid: Grid,
    pub tiles: Vec<Tile>,
}

/// Find a place for everything. Files in open stacks come right after the stack.
pub fn arrange(items: &[Item], area: Point, icon: u32) -> Layout {
    let smaller = SMALLER.into_iter().filter(|s| *s < icon);
    let tight = std::iter::once(icon).chain(smaller);
    let mut grid = Grid::new(area, icon, false);
    for icon in tight {
        if grid.capacity() >= items.len() {
            break;
        }
        grid = Grid::new(area, icon, true);
    }
    let what = choose(items, grid.capacity(), area);
    let is_by_hand = items.iter().any(|i| i.spot.is_some());
    let cells: Vec<usize> = match is_by_hand {
        true => {
            let target = |what: &What| match what {
                What::Item(i) => items[*i].spot.map(|s| s.at(area)),
                What::More(..) => Some(grid.middle(grid.capacity() - 1)),
            };
            place(&what.iter().map(target).collect::<Vec<_>>(), &grid)
        }
        false => (0..what.len()).collect(),
    };
    let tiles = what.into_iter().zip(cells);
    Layout {
        grid,
        tiles: tiles.map(|(what, cell)| Tile { what, cell }).collect(),
    }
}

/// What is shown by itself, and what is in stacks for the rest
fn choose(items: &[Item], capacity: usize, area: Point) -> Vec<What> {
    if items.len() <= capacity {
        return (0..items.len()).map(What::Item).collect();
    }
    let of = |stack: Option<usize>| (0..items.len()).filter(move |i| items[*i].of == stack);
    let mut loose: Vec<usize> = of(None).collect();
    if loose.len() > capacity {
        // Files that are where someone has put them stay there.
        loose.sort_by_key(|i| items[*i].spot.is_some_and(|s| !s.is_in(area)));
        let mut rest = loose.split_off(capacity - 1);
        loose.sort_unstable();
        rest.sort_unstable();
        let shown = loose.into_iter().map(What::Item);
        return shown.chain([What::More(None, rest)]).collect();
    }
    // Files of open stacks get what the others leave.
    let mut room = capacity - loose.len();
    let is_open = |i: &&usize| of(Some(**i)).next().is_some();
    let mut open = loose.iter().filter(is_open).count();
    let mut all = Vec::new();
    for i in loose {
        all.push(What::Item(i));
        let mut files: Vec<usize> = of(Some(i)).collect();
        if files.is_empty() {
            continue;
        }
        open -= 1;
        let own = files.len().min(room.saturating_sub(open));
        room -= own;
        if own == files.len() {
            all.extend(files.into_iter().map(What::Item));
        } else if own > 0 {
            let rest = files.split_off(own - 1);
            all.extend(files.into_iter().map(What::Item));
            all.push(What::More(Some(i), rest));
        }
    }
    all
}

/// Cells for things that should be somewhere. If two want the same, the nearer one gets it. Those
/// that don't care get what is free.
fn place(targets: &[Option<Point>], grid: &Grid) -> Vec<usize> {
    let mut cells = vec![None; targets.len()];
    let mut taken = vec![false; grid.capacity()];
    let wanted = targets.iter().enumerate();
    let mut wanted: Vec<(f64, usize, Point)> = wanted
        .filter_map(|(i, to)| {
            let to = (*to)?;
            Some((distance(grid.middle(grid.nearest(to)), to), i, to))
        })
        .collect();
    wanted.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    for (_, i, to) in &wanted {
        let cell = grid.nearest(*to);
        if !std::mem::replace(&mut taken[cell], true) {
            cells[*i] = Some(cell);
        }
    }
    for (_, i, to) in &wanted {
        if cells[*i].is_none()
            && let Some(cell) = grid.nearest_free(*to, &taken)
        {
            taken[cell] = true;
            cells[*i] = Some(cell);
        }
    }
    for cell in cells.iter_mut().filter(|c| c.is_none()) {
        *cell = taken.iter().position(|t| !t);
        if let Some(cell) = cell {
            taken[*cell] = true;
        }
    }
    cells.into_iter().map(Option::unwrap_or_default).collect()
}

impl Layout {
    /// Where tiles get to if they are moved together, held at the first of them. All others stay
    /// where they are.
    pub fn moved(&self, tiles: &[usize], to: Point) -> Vec<(usize, usize)> {
        let Some(held) = tiles.first().and_then(|t| self.tiles.get(*t)) else {
            return Vec::new();
        };
        let grid = &self.grid;
        let mut taken = vec![false; grid.capacity()];
        for (i, tile) in self.tiles.iter().enumerate() {
            taken[tile.cell] |= !tiles.contains(&i);
        }
        let (from, to) = (grid.middle(held.cell), grid.middle(grid.nearest(to)));
        let mut moved = Vec::new();
        for tile in tiles.iter().filter(|t| **t < self.tiles.len()) {
            let (x, y) = grid.middle(self.tiles[*tile].cell);
            let target = (x + to.0 - from.0, y + to.1 - from.1);
            if let Some(cell) = grid.nearest_free(target, &taken) {
                taken[cell] = true;
                moved.push((*tile, cell));
            }
        }
        moved
    }

    /// The tile that a key goes to
    pub fn next(&self, from: usize, key: &str) -> Option<usize> {
        let by_cell = |i: &usize| self.tiles[*i].cell;
        let all = 0..self.tiles.len();
        match key {
            "Home" => return all.min_by_key(by_cell),
            "End" => return all.max_by_key(by_cell),
            _ => {}
        }
        let at = |i: usize| {
            let cell = self.tiles[i].cell;
            let columns = self.grid.columns;
            ((cell % columns) as i64, (cell / columns) as i64)
        };
        let (x, y) = at(from);
        // How far it is in the direction of the key, and to the side
        let far = |i: usize| {
            let (dx, dy) = (at(i).0 - x, at(i).1 - y);
            let (along, aside) = match key {
                "ArrowLeft" => (-dx, dy),
                "ArrowRight" => (dx, dy),
                "ArrowUp" => (-dy, dx),
                "ArrowDown" => (dy, dx),
                _ => return None,
            };
            (along > 0).then_some(along + 3 * aside.abs())
        };
        all.filter_map(|i| Some((far(i)?, i))).min().map(|(_, i)| i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const SCREEN: Point = (1280.0, 700.0);

    fn plain(count: usize) -> Vec<Item> {
        vec![Item::default(); count]
    }

    /// Everything is somewhere, and nothing is in the same place, or cannot be seen.
    fn check(items: &[Item], layout: &Layout, area: Point) {
        let cells: HashSet<usize> = layout.tiles.iter().map(|t| t.cell).collect();
        assert_eq!(cells.len(), layout.tiles.len(), "two in one cell");
        for tile in &layout.tiles {
            let (x, y) = layout.grid.corner(tile.cell);
            let (width, height) = layout.grid.tile;
            assert!(x >= 0.0 && y >= 0.0);
            assert!(x + width <= area.0 + 1.0 && y + height <= area.1 + 1.0);
        }
        let mut found: Vec<usize> = Vec::new();
        for tile in &layout.tiles {
            match &tile.what {
                What::Item(i) => found.push(*i),
                What::More(_, rest) => found.extend(rest),
            }
        }
        found.sort_unstable();
        assert_eq!(found, (0..items.len()).collect::<Vec<_>>(), "all are there");
    }

    #[test]
    fn it_gets_denser() {
        let mut before = (u32::MAX, false);
        for count in 0..400 {
            let items = plain(count);
            let layout = arrange(&items, SCREEN, 64);
            check(&items, &layout, SCREEN);
            let grid = layout.grid;
            assert!(grid.icon >= 32 && grid.icon <= before.0);
            assert!(grid.is_tight >= before.1);
            before = (grid.icon, grid.is_tight);
            let has_more =
                matches!(layout.tiles.last(), Some(t) if matches!(t.what, What::More(..)));
            assert_eq!(has_more, count > grid.capacity());
        }
        assert_eq!(before, (32, true));
        let usual = arrange(&plain(10), SCREEN, 64).grid;
        assert_eq!((usual.icon, usual.is_tight, usual.columns), (64, false, 11));
        // Icons that people want to be small stay so.
        assert_eq!(arrange(&plain(400), SCREEN, 32).grid.icon, 32);
        assert!(arrange(&plain(40), SCREEN, 192).grid.icon < 192);
    }

    #[test]
    fn tiny_screens() {
        for area in [(1.0, 1.0), (76.0, 76.0), (200.0, 50.0)] {
            let layout = arrange(&plain(5), area, 64);
            assert_eq!(layout.tiles.len().min(1), 1);
            assert!(layout.tiles.len() <= layout.grid.capacity());
        }
    }

    #[test]
    fn open_stacks() {
        // Two loose ones, a stack with 500 files, and another one with 3
        let mut items = plain(3);
        let in_stack = |of| Item {
            of: Some(of),
            spot: None,
        };
        items.extend(vec![in_stack(2); 500]);
        items.push(Item::default());
        items.extend(vec![in_stack(503); 3]);
        items.push(Item::default());
        let layout = arrange(&items, SCREEN, 64);
        check(&items, &layout, SCREEN);
        // The other stack, and what comes after it, are still there.
        let shown = |i| layout.tiles.iter().any(|t| t.what == What::Item(i));
        assert!(shown(2) && shown(503) && shown(507));
        let more = layout.tiles.iter().filter_map(|t| match &t.what {
            What::More(of, rest) => Some((*of, rest.len())),
            What::Item(_) => None,
        });
        let more: Vec<_> = more.collect();
        assert_eq!(more[0].0, Some(2));
        assert!(more[0].1 > 1);
    }

    /// Files that someone has put somewhere
    fn by_hand(spots: &[Point], area: Point) -> Vec<Item> {
        let item = |p: &Point| Item {
            of: None,
            spot: Some(Spot::of(*p, area)),
        };
        spots.iter().map(item).collect()
    }

    fn corners(layout: &Layout) -> Vec<Point> {
        let tiles = layout.tiles.iter();
        tiles.map(|t| layout.grid.corner(t.cell)).collect()
    }

    #[test]
    fn what_was_put_somewhere_comes_back() {
        let spots = [
            (60.0, 60.0),
            (1230.0, 60.0),
            (700.0, 400.0),
            (820.0, 400.0),
            (60.0, 640.0),
        ];
        let items = by_hand(&spots, SCREEN);
        let large = arrange(&items, SCREEN, 64);
        check(&items, &large, SCREEN);
        for area in [(640.0, 480.0), (300.0, 240.0), (120.0, 120.0)] {
            let small = arrange(&items, area, 64);
            check(&items, &small, area);
        }
        // What is at the right edge stays there.
        let small = arrange(&items, (640.0, 480.0), 64);
        let last = small.grid.columns - 1;
        assert_eq!(small.tiles[1].cell % small.grid.columns, last);
        assert_eq!(small.tiles[0].cell, 0);
        assert_eq!(corners(&arrange(&items, SCREEN, 64)), corners(&large));
    }

    #[test]
    fn those_out_of_sight_go_first() {
        let area = (160.0, 160.0);
        // In 2 by 2 cells
        let mut spots = vec![Spot(600.0, 40.0)];
        spots.extend([Spot(40.0, 40.0), Spot(120.0, 40.0), Spot(40.0, 120.0)]);
        spots.push(Spot(40.0, 600.0));
        let items: Vec<_> = spots
            .iter()
            .map(|s| Item {
                of: None,
                spot: Some(*s),
            })
            .collect();
        let layout = arrange(&items, area, 32);
        check(&items, &layout, area);
        let shown = |i| layout.tiles.iter().any(|t| t.what == What::Item(i));
        assert!(shown(1) && shown(2) && shown(3));
        assert!(!shown(0) && !shown(4));
        assert_eq!(layout.tiles.last().unwrap().cell, 3);
    }

    #[test]
    fn new_ones_get_what_is_free() {
        let mut items = by_hand(&[(170.0, 60.0), (60.0, 60.0)], SCREEN);
        items.push(Item::default());
        let layout = arrange(&items, SCREEN, 64);
        let cells: Vec<_> = layout.tiles.iter().map(|t| t.cell).collect();
        assert_eq!(cells, [1, 0, 2]);
        // Two for the same place
        let items = by_hand(&[(60.0, 60.0), (58.0, 59.0)], SCREEN);
        check(&items, &arrange(&items, SCREEN, 64), SCREEN);
    }

    #[test]
    fn moving() {
        let layout = arrange(&plain(5), SCREEN, 64);
        let columns = layout.grid.columns;
        let to = layout.grid.middle(3 * columns + 4);
        // They stay next to each other.
        let moved = layout.moved(&[1, 2], to);
        assert_eq!(moved, [(1, 3 * columns + 4), (2, 3 * columns + 5)]);
        // Nobody has to go because of them.
        let moved = layout.moved(&[0], layout.grid.middle(3));
        assert_ne!(moved[0].1, 3);
        assert_eq!(layout.moved(&[0], layout.grid.middle(0)), [(0, 0)]);
        assert!(layout.moved(&[], to).is_empty());
        assert_eq!(layout.moved(&[4], (9000.0, 9000.0)).len(), 1);
    }

    #[test]
    fn keys() {
        // 11 in the first row, and 2 below
        let layout = arrange(&plain(13), SCREEN, 64);
        assert_eq!(layout.next(0, "ArrowRight"), Some(1));
        assert_eq!(layout.next(0, "ArrowLeft"), None);
        assert_eq!(layout.next(1, "ArrowDown"), Some(12));
        assert_eq!(layout.next(12, "ArrowUp"), Some(1));
        assert_eq!(layout.next(9, "ArrowDown"), Some(12));
        assert_eq!(layout.next(5, "Home"), Some(0));
        assert_eq!(layout.next(5, "End"), Some(12));
        assert_eq!(layout.next(5, "x"), None);
    }
}

//! Which file is where on the map: a rectangle for each, as large as its share of the folder that it is in, and
//! as close to a square as possible (“Squarified Treemaps”, Bruls, Huizing and van Wijk, 2000).
//!
//! Only what can be seen has a place. What is smaller than a few pixels is together in one for its folder, so a
//! map of a million files is no more work than one of what fits on the screen.

use crate::kinds::Kind;
use crate::tree::{Id, Measure, Tree};

/// Less than so many pixels are no place of their own.
const LEAST: f64 = 4.0;
/// Folders so far down have a frame with their name, in all sizes that it fits in.
const FRAMES: u16 = 2;
/// In logical pixels
const FRAME_WIDTH: f32 = 72.0;
const FRAME_HEIGHT: f32 = 44.0;
const HEAD: f32 = 17.0;
const EDGE: f32 = 2.0;

/// How high the cushion of what is directly in a frame is, and how much less each one in it
const HEIGHT: f32 = 0.2;
const FLATTER: f32 = 0.72;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Rect {
    pub fn new(width: f32, height: f32) -> Self {
        Self {
            right: width,
            bottom: height,
            ..Self::default()
        }
    }

    pub fn width(&self) -> f32 {
        self.right - self.left
    }

    pub fn height(&self) -> f32 {
        self.bottom - self.top
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        (self.left..self.right).contains(&x) && (self.top..self.bottom).contains(&y)
    }

    fn middle(&self) -> (f32, f32) {
        (
            (self.left + self.right) / 2.0,
            (self.top + self.bottom) / 2.0,
        )
    }

    fn inset(&self, edge: f32, head: f32) -> Self {
        Self {
            left: self.left + edge,
            top: self.top + head,
            right: self.right - edge,
            bottom: self.bottom - edge,
        }
    }

    /// The same in units that are so many times as large
    pub fn unscaled(&self, scale: f32) -> Self {
        Self {
            left: self.left / scale,
            top: self.top / scale,
            right: self.right / scale,
            bottom: self.bottom / scale,
        }
    }
}

/// The form of a cushion: a parabola in each direction, of which only the slopes matter. Those of all folders
/// that something is in are added up (“Cushion Treemaps”, van Wijk and van de Wetering, 1999).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Cushion {
    /// The slope at `x` is `a * x + b`.
    pub x: (f32, f32),
    pub y: (f32, f32),
}

impl Cushion {
    /// One more on top, whose slope at its edges is four times its height
    fn over(self, rect: &Rect, height: f32) -> Self {
        let add = |(a, b): (f32, f32), from: f32, to: f32| {
            let bend = 4.0 * height / (to - from).max(1.0);
            (a - 2.0 * bend, b + bend * (from + to))
        };
        Self {
            x: add(self.x, rect.left, rect.right),
            y: add(self.y, rect.top, rect.bottom),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// A folder, of which only what is in it can be seen
    Folder,
    /// One with a frame around it, and a place for its name
    Frame,
    File,
    /// What is too small for a place of its own. The `node` is its folder.
    Rest,
}

#[derive(Debug, Clone, Copy)]
pub struct Tile {
    pub node: Id,
    /// Those from the next one up to this are in it.
    pub end: u32,
    pub look: Look,
    pub kind: Kind,
    pub rect: Rect,
    pub cushion: Cushion,
}

/// What to show, and how large that is, in pixels of the screen
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wish {
    pub folder: Id,
    pub width: f32,
    pub height: f32,
    /// How many of them a logical one is
    pub scale: f32,
    pub measure: Measure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Left,
    Right,
    Up,
    Down,
}

/// Folders come before what is in them.
#[derive(Debug, Default)]
pub struct Map {
    pub tiles: Vec<Tile>,
}

struct Builder<'a> {
    tree: &'a Tree,
    wish: Wish,
    tiles: Vec<Tile>,
}

/// Fill a rectangle with others. `sizes` are in pixels, the largest first, and as much as the rectangle has.
fn squarify(sizes: &[f64], area: Rect, mut put: impl FnMut(usize, Rect)) {
    let mut left = area;
    let mut at = 0;
    while at < sizes.len() {
        let (width, height) = (f64::from(left.width()), f64::from(left.height()));
        let side = width.min(height).max(f64::MIN_POSITIVE);
        // As many go into a row as make it better.
        let worst = |sum: f64, smallest: f64| {
            let (sum, side) = (sum * sum, side * side);
            (side * sizes[at] / sum).max(sum / (side * smallest))
        };
        let mut sum = sizes[at];
        let mut end = at + 1;
        while end < sizes.len() {
            let more = sum + sizes[end];
            if worst(more, sizes[end]) > worst(sum, sizes[end - 1]) {
                break;
            }
            sum = more;
            end += 1;
        }
        let is_wide = width >= height;
        let (from, to) = match is_wide {
            true => (left.top, left.bottom),
            false => (left.left, left.right),
        };
        let (start, stop) = match is_wide {
            true => (left.left, left.right),
            false => (left.top, left.bottom),
        };
        // The last ones get all that is left, or there would be a gap.
        let edge = match end == sizes.len() {
            true => stop,
            false => (start + (sum / side) as f32).min(stop),
        };
        let mut before = from;
        let mut done = 0.0;
        for (i, size) in sizes[at..end].iter().enumerate() {
            done += size;
            let next = match at + i + 1 == end {
                true => to,
                false => from + ((to - from) * (done / sum) as f32),
            };
            let rect = match is_wide {
                true => Rect {
                    left: start,
                    right: edge,
                    top: before,
                    bottom: next,
                },
                false => Rect {
                    left: before,
                    right: next,
                    top: start,
                    bottom: edge,
                },
            };
            put(at + i, rect);
            before = next;
        }
        match is_wide {
            true => left.left = edge,
            false => left.top = edge,
        }
        at = end;
    }
}

impl Builder<'_> {
    fn push(&mut self, node: Id, look: Look, kind: Kind, rect: Rect, cushion: Cushion) {
        let end = self.tiles.len() as u32 + 1;
        self.tiles.push(Tile {
            node,
            end,
            look,
            kind,
            rect,
            cushion,
        });
    }

    /// What most of something is, without looking at all of it
    fn main_kind(&self, id: Id) -> Kind {
        let mut at = id;
        for _ in 0..4 {
            if let Some(kind) = self.tree.kind(at) {
                return kind;
            }
            let first = self.tree.children(at).take(64);
            match first.max_by_key(|c| self.tree.size(*c, self.wish.measure)) {
                Some(child) => at = child,
                None => break,
            }
        }
        Kind::Other
    }

    /// `level` is how many cushions there are below this one.
    fn folder(&mut self, id: Id, rect: Rect, below: Cushion, depth: u16, level: u16) {
        let scale = self.wish.scale;
        let has_frame = (1..=FRAMES).contains(&depth)
            && rect.width() >= FRAME_WIDTH * scale
            && rect.height() >= FRAME_HEIGHT * scale;
        let (rect, inside) = match has_frame {
            // A bit of space between frames
            true => {
                let rect = rect.inset(0.5 * scale, 0.5 * scale);
                (rect, rect.inset(EDGE * scale, HEAD * scale))
            }
            false => (rect, rect),
        };
        let pixels = f64::from(inside.width()) * f64::from(inside.height());
        let total = self.tree.size(id, self.wish.measure);
        let is_tiny = rect.width() < 2.0 || rect.height() < 2.0 || pixels < 2.0 * LEAST;
        if is_tiny || total == 0 {
            // Without anything in it, there is nothing to see, unless it is all that there is.
            if total > 0 {
                let kind = self.main_kind(id);
                self.push(id, Look::Rest, kind, rect, below.over(&rect, height(level)));
            }
            return;
        }
        let me = self.tiles.len();
        let look = if has_frame { Look::Frame } else { Look::Folder };
        self.push(id, look, Kind::Other, rect, Cushion::default());
        // What is in a frame begins anew.
        let (below, level) = if has_frame {
            (Cushion::default(), 0)
        } else {
            (below, level)
        };
        let share = pixels / total as f64;
        let mut items = Vec::new();
        let mut rest = (0.0, 0_u64, None);
        for child in self.tree.children(id) {
            let size = self.tree.size(child, self.wish.measure);
            let area = size as f64 * share;
            if area >= LEAST {
                items.push((area, Some(child)));
            } else if size > 0 {
                rest.0 += area;
                if rest.2.is_none() || size > rest.1 {
                    (rest.1, rest.2) = (size, Some(child));
                }
            }
        }
        if rest.0 > 0.0 {
            items.push((rest.0, None));
        }
        items.sort_by(|a, b| b.0.total_cmp(&a.0));
        // A folder with only one thing in it has no cushion of its own.
        let (below, level) = match items.len() {
            1 => (below, level),
            _ => (below.over(&inside, height(level)), level + 1),
        };
        let sizes: Vec<f64> = items.iter().map(|(area, _)| *area).collect();
        let mut places = Vec::with_capacity(sizes.len());
        squarify(&sizes, inside, |i, rect| places.push((items[i].1, rect)));
        for (child, rect) in places {
            match child {
                Some(child) if self.tree.is_folder(child) => {
                    self.folder(child, rect, below, depth + 1, level);
                }
                Some(child) => {
                    let kind = self.tree.kind(child).unwrap_or(Kind::Other);
                    let cushion = below.over(&rect, height(level));
                    self.push(child, Look::File, kind, rect, cushion);
                }
                None => {
                    let kind = rest
                        .2
                        .map_or(Kind::Other, |largest| self.main_kind(largest));
                    // Many small things are flat.
                    self.push(id, Look::Rest, kind, rect, below);
                }
            }
        }
        self.tiles[me].end = self.tiles.len() as u32;
    }
}

fn height(level: u16) -> f32 {
    HEIGHT * FLATTER.powi(i32::from(level.min(20)))
}

impl Map {
    pub fn new(tree: &Tree, wish: Wish) -> Self {
        let mut builder = Builder {
            tree,
            wish,
            tiles: Vec::new(),
        };
        let all = Rect::new(wish.width, wish.height);
        if tree.is_there(wish.folder) {
            builder.folder(wish.folder, all, Cushion::default(), 0, 0);
        }
        Self {
            tiles: builder.tiles,
        }
    }

    /// The smallest that is at a place
    pub fn hit(&self, x: f32, y: f32) -> Option<&Tile> {
        let mut found = None;
        let mut at = 0;
        while let Some(tile) = self.tiles.get(at) {
            if tile.rect.contains(x, y) {
                found = Some(tile);
                at += 1;
            } else {
                at = tile.end as usize;
            }
        }
        found
    }

    /// Where something is, or else the folder that it is in and that has a place
    pub fn place(&self, tree: &Tree, id: Id) -> Option<&Tile> {
        tree.up(id).find_map(|at| {
            let mut tiles = self.tiles.iter();
            tiles.find(|t| t.node == at && (t.look != Look::Rest || at == id))
        })
    }

    /// The closest file in a direction
    pub fn next(&self, from: &Rect, way: Way) -> Option<&Tile> {
        let (x, y) = from.middle();
        let tiles = self.tiles.iter();
        let tiles = tiles.filter(|t| matches!(t.look, Look::File | Look::Rest));
        let far = tiles.filter_map(|tile| {
            let to = tile.rect.middle();
            // Along the way, and how far to the side of it
            let (along, start, end, at) = match way {
                Way::Left => (
                    from.left - tile.rect.right,
                    tile.rect.top,
                    tile.rect.bottom,
                    y,
                ),
                Way::Right => (
                    tile.rect.left - from.right,
                    tile.rect.top,
                    tile.rect.bottom,
                    y,
                ),
                Way::Up => (
                    from.top - tile.rect.bottom,
                    tile.rect.left,
                    tile.rect.right,
                    x,
                ),
                Way::Down => (
                    tile.rect.top - from.bottom,
                    tile.rect.left,
                    tile.rect.right,
                    x,
                ),
            };
            // Edges that touch aren't always exactly the same.
            if along < -0.5 {
                return None;
            }
            let aside = (start - at).max(at - end).max(0.0);
            let middle = match way {
                Way::Left | Way::Right => (to.1 - y).abs(),
                Way::Up | Way::Down => (to.0 - x).abs(),
            };
            Some((along.max(0.0) + 2.0 * aside + 0.01 * middle, tile))
        });
        far.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, tile)| tile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::tests::{add, file};
    use crate::tree::{Entry, ROOT};

    fn wish(width: f32, height: f32) -> Wish {
        Wish {
            folder: ROOT,
            width,
            height,
            scale: 1.0,
            measure: Measure::Allocated,
        }
    }

    fn area(rect: &Rect) -> f32 {
        rect.width() * rect.height()
    }

    #[test]
    fn the_example_of_the_paper() {
        let sizes = [6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0];
        let mut all = Vec::new();
        squarify(&sizes, Rect::new(6.0, 4.0), |i, rect| {
            assert_eq!(i, all.len());
            all.push(rect);
        });
        // The first two are above each other at the left.
        let first = Rect {
            left: 0.0,
            top: 0.0,
            right: 3.0,
            bottom: 2.0,
        };
        assert_eq!(all[0], first);
        assert_eq!((all[1].left, all[1].top, all[1].bottom), (0.0, 2.0, 4.0));
        for (rect, size) in all.iter().zip(sizes) {
            assert!((f64::from(area(rect)) - size).abs() < 0.001, "{rect:?}");
        }
        assert!(all.iter().all(|r| r.right <= 6.0 && r.bottom <= 4.0));
    }

    #[test]
    fn a_map() {
        let mut tree = Tree::new("/x".into());
        let big = |size| file(Kind::Images, size);
        let all = [
            ("a", Entry::folder()),
            ("b", big(5000)),
            ("empty", Entry::folder()),
        ];
        let folders = add(&mut tree, ROOT, &all);
        add(
            &mut tree,
            folders[0],
            &[("c", big(3000)), ("d", big(2000)), ("tiny", big(1))],
        );
        let map = Map::new(&tree, wish(200.0, 100.0));
        let id = |path: &str| tree.find(std::path::Path::new(path)).unwrap();
        // The root, a frame with two and the rest, and a file
        let looks: Vec<_> = map.tiles.iter().map(|t| t.look).collect();
        let frame = looks.iter().filter(|l| **l == Look::Frame).count();
        let files = looks.iter().filter(|l| **l == Look::File).count();
        assert_eq!((looks[0], frame, files), (Look::Folder, 1, 3));
        assert!(!looks[1..].contains(&Look::Folder));
        assert_eq!(map.tiles[0].end as usize, map.tiles.len());
        let b = map.place(&tree, id("/x/b")).unwrap();
        assert!((area(&b.rect) - 10_000.0).abs() < 10.0 && b.kind == Kind::Images);
        let (x, y) = b.rect.middle();
        assert_eq!(map.hit(x, y).unwrap().node, id("/x/b"));
        assert!(map.hit(200.0, 50.0).is_none());
        // Its name is a part of the folder.
        let frame = map.place(&tree, id("/x/a")).unwrap();
        let head = map
            .hit(frame.rect.left + 5.0, frame.rect.top + 5.0)
            .unwrap();
        assert_eq!(head.node, id("/x/a"));
        // What has no place is where its folder is.
        let tiny = map.place(&tree, id("/x/a/tiny")).unwrap();
        assert_eq!(tiny.node, id("/x/a"));
        assert!(
            map.place(&tree, id("/x/empty"))
                .is_some_and(|t| t.node == ROOT)
        );
        let c = map.place(&tree, id("/x/a/c")).unwrap();
        // From one side to the other, and back
        let (there, back) = match c.rect.left > b.rect.right - 1.0 {
            true => (Way::Right, Way::Left),
            false => (Way::Left, Way::Right),
        };
        let next = map.next(&b.rect, there).unwrap();
        assert!(tree.is_inside(next.node, id("/x/a")));
        assert_eq!(map.next(&next.rect, back).map(|t| t.node), Some(id("/x/b")));
        assert!(map.next(&b.rect, Way::Up).is_none());
    }

    #[test]
    fn very_many_are_few() {
        let mut tree = Tree::new("/x".into());
        let entries: Vec<_> = (0..20_000).map(|_| ("f", file(Kind::Code, 1))).collect();
        add(&mut tree, ROOT, &entries);
        let map = Map::new(&tree, wish(100.0, 100.0));
        let looks: Vec<_> = map.tiles.iter().map(|t| (t.look, t.kind)).collect();
        let expected = [(Look::Folder, Kind::Other), (Look::Rest, Kind::Code)];
        assert_eq!(looks, expected);
        // Nothing to see
        assert!(
            Map::new(&Tree::new("/x".into()), wish(100.0, 100.0))
                .tiles
                .is_empty()
        );
        assert!(Map::new(&tree, wish(0.0, 0.0)).tiles.len() <= 1);
    }
}

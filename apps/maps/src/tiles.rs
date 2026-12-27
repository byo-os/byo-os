//! Which pictures the map is made of. Each zoom level has twice as many of them in each direction.

use std::collections::BTreeSet;

use crate::geo::{Camera, Point, SIDE};

/// How many levels down to look for smaller pictures of the same place. There are 4 times as many
/// with each.
const DOWN: u8 = 2;
/// The last level with data. Closer ones are made from the same.
const LAST: u8 = 14;

/// Its column goes on to the left and right of the world, where everything is there again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Tile {
    pub z: u8,
    pub x: i64,
    pub y: i64,
}

impl Tile {
    /// The one that a server has
    pub fn wrapped(self) -> Self {
        Self {
            x: self.x.rem_euclid(1 << self.z),
            ..self
        }
    }

    /// The one with the data that this is drawn from. It is one level up, as it has everything for a picture
    /// that is twice as large as ours, and with that of our own level, there would be far too much on it.
    pub fn source(self) -> Self {
        let z = self.z.saturating_sub(1).min(LAST);
        let up = self.z - z;
        Self {
            z,
            x: self.x >> up,
            y: self.y >> up,
        }
    }

    /// Whether a point of the world is on it
    pub fn has(self, point: Point) -> bool {
        let count = f64::from(self.z).exp2();
        let at = |place: f64| (place * count).floor() as i64;
        (at(point.x), at(point.y)) == (self.x, self.y)
    }

    fn parent(self) -> Option<Self> {
        Some(Self {
            z: self.z.checked_sub(1)?,
            x: self.x.div_euclid(2),
            y: self.y.div_euclid(2),
        })
    }

    fn children(self) -> [Self; 4] {
        [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(x, y)| Self {
            z: self.z + 1,
            x: self.x * 2 + x,
            y: self.y * 2 + y,
        })
    }
}

/// The level with pictures that have the right size, or almost
pub fn level(zoom: f64, most: u8) -> u8 {
    zoom.round().clamp(0.0, f64::from(most)) as u8
}

/// All that can be seen, from the middle to the edges, as that is how they should be loaded
pub fn visible(camera: &Camera, size: (f64, f64), level: u8) -> Vec<Tile> {
    if size.0 < 1.0 || size.1 < 1.0 {
        return Vec::new();
    }
    let count = f64::from(level).exp2();
    let start = camera.to_world((0.0, 0.0), size);
    let end = camera.to_world(size, size);
    let last = |end: f64| (end * count).ceil() as i64 - 1;
    let columns = (start.x * count).floor() as i64..=last(end.x);
    let top = ((start.y * count).floor() as i64).max(0);
    let bottom = last(end.y).min((1 << level) - 1);
    let row = |y| columns.clone().map(move |x| Tile { z: level, x, y });
    let mut all: Vec<Tile> = (top..=bottom).flat_map(row).collect();
    let middle = (camera.x * count - 0.5, camera.y * count - 0.5);
    all.sort_by_key(|t| {
        let (x, y) = (t.x as f64 - middle.0, t.y as f64 - middle.1);
        ((x * x + y * y) * 1000.0) as i64
    });
    all
}

/// What to show for those that can be seen, with what is there: those themselves, or else larger or
/// smaller pictures of the same place until they are.
pub fn shown(visible: &[Tile], is_there: impl Fn(Tile) -> bool) -> BTreeSet<Tile> {
    let mut shown = BTreeSet::new();
    for tile in visible {
        if is_there(*tile) {
            shown.insert(*tile);
            continue;
        }
        let mut above = tile.parent();
        while let Some(one) = above.filter(|t| !is_there(*t)) {
            above = one.parent();
        }
        shown.extend(above);
        let mut below = vec![*tile];
        for _ in 0..DOWN {
            let children = below.iter().flat_map(|t| t.children());
            let (there, rest) = children.partition::<Vec<_>, _>(|t| is_there(*t));
            shown.extend(there);
            below = rest;
        }
    }
    shown
}

/// Where tiles of a level are counted from. Numbers would lose precision if they were as large as
/// the world, so this moves along, but rarely.
pub fn origin(camera: &Camera, level: u8) -> (i64, i64) {
    const EVERY: i64 = 32;
    let count = f64::from(level).exp2();
    let near = |place: f64| (place * count / EVERY as f64).round() as i64 * EVERY;
    (near(camera.x), near(camera.y))
}

/// How a level has to be scaled, and where its origin is on the screen
pub fn placed(
    camera: &Camera,
    size: (f64, f64),
    level: u8,
    origin: (i64, i64),
) -> (f64, (f64, f64)) {
    let scale = (camera.zoom - f64::from(level)).exp2();
    let side = SIDE * scale;
    let count = f64::from(level).exp2();
    let along = |origin: i64, middle: f64, size: f64| {
        let at = (origin as f64 - middle * count) * side + size / 2.0;
        // Between pixels, everything would be blurred.
        if scale == 1.0 { at.round() } else { at }
    };
    let at = (
        along(origin.0, camera.x, size.0),
        along(origin.1, camera.y, size.1),
    );
    (scale, at)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (f64, f64) = (512.0, 256.0);

    fn tile(z: u8, x: i64, y: i64) -> Tile {
        Tile { z, x, y }
    }

    fn camera(x: f64, y: f64, zoom: f64) -> Camera {
        Camera { x, y, zoom }
    }

    #[test]
    fn what_can_be_seen() {
        // Exactly 2 by 1 of them
        let all = visible(&camera(0.5, 0.375, 2.0), SIZE, 2);
        assert_eq!(all, [tile(2, 1, 1), tile(2, 2, 1)]);
        // Half a one further, there are 3.
        let all = visible(&camera(0.625, 0.375, 2.0), SIZE, 2);
        assert_eq!(all[0], tile(2, 2, 1), "the middle is first");
        assert_eq!(all.len(), 3);
        // The world goes on to the left, but not at the top.
        let all = visible(&camera(0.0, 0.0, 2.0), SIZE, 2);
        assert!(all.contains(&tile(2, -1, 0)) && all.iter().all(|t| t.y == 0));
        assert_eq!(tile(2, -1, 0).wrapped(), tile(2, 3, 0));
        assert!(visible(&camera(0.5, 0.5, 2.0), (0.0, 0.0), 2).is_empty());

        // However far one zooms, there are about as many.
        for zoom in 0..190 {
            let zoom = f64::from(zoom) / 10.0;
            let size = (1920.0, 1080.0);
            let all = visible(&camera(0.4, 0.3, zoom), size, level(zoom, 19));
            assert!(all.len() < 110, "{zoom}: {}", all.len());
        }
    }

    #[test]
    fn sources() {
        assert_eq!(tile(0, 0, 0).source(), tile(0, 0, 0));
        assert_eq!(tile(10, 551, 335).source(), tile(9, 275, 167));
        assert_eq!(tile(17, 80, 17).source(), tile(14, 10, 2));
        assert_eq!(tile(3, -1, 0).source(), tile(2, -1, 0));
        let point = Point { x: 0.6, y: 0.1 };
        assert!(tile(2, 2, 0).has(point) && !tile(2, 2, 1).has(point));
    }

    #[test]
    fn levels() {
        assert_eq!(level(3.4, 19), 3);
        assert_eq!(level(3.5, 19), 4);
        assert_eq!(level(25.0, 19), 19);
        assert_eq!(level(-1.0, 19), 0);
    }

    #[test]
    fn others_until_they_are_there() {
        let wanted = [tile(3, 2, 2)];
        let with = |there: &[Tile]| {
            let shown = shown(&wanted, |t| there.contains(&t));
            shown.into_iter().collect::<Vec<_>>()
        };
        assert!(with(&[]).is_empty());
        assert_eq!(with(&[tile(3, 2, 2), tile(2, 1, 1)]), [tile(3, 2, 2)]);
        assert_eq!(with(&[tile(0, 0, 0), tile(1, 0, 0)]), [tile(1, 0, 0)]);
        // Smaller ones are on top of a larger one.
        let there = [tile(0, 0, 0), tile(4, 4, 5), tile(5, 10, 8)];
        assert_eq!(with(&there), there);
        // To the left of the world, too
        let shown = shown(&[tile(3, -1, 0)], |t| t == tile(2, -1, 0));
        assert!(shown.contains(&tile(2, -1, 0)));
    }

    #[test]
    fn places() {
        let camera = camera(0.5, 0.375, 2.0);
        let (scale, at) = placed(&camera, SIZE, 2, (0, 0));
        assert_eq!((scale, at), (1.0, (-256.0, -256.0)));
        let (scale, at) = placed(&camera, SIZE, 1, (0, 0));
        assert_eq!((scale, at), (2.0, (-256.0, -256.0)));
        // Far into the map, it is close.
        let far = Camera {
            x: 0.876_543,
            y: 0.345_678,
            zoom: 18.3,
        };
        let from = origin(&far, 18);
        let (_, at) = placed(&far, SIZE, 18, from);
        assert!(at.0.abs() < 6000.0 && at.1.abs() < 6000.0, "{at:?}");
    }
}

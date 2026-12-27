//! Houses as triangles for the GPU: roofs, and a line for each wall, which the shader makes a wall from.
//!
//! They are in units of a tile and never change, however one looks at them. Only the GPU knows how high they are on the
//! screen.

use crate::mvt::{EXTENT, Shape};
use crate::shapes::House;

/// Whether this isn't really where a house ends, but where the data of a tile does
pub fn is_cut(from: [i16; 2], to: [i16; 2]) -> bool {
    let is_outside = |at: i16| !(0.0..=EXTENT).contains(&f64::from(at));
    (0..2).any(|i| from[i] == to[i] && is_outside(from[i]))
}

/// The lines between the points of a ring, also the one back to its start
pub fn around(ring: &[[i16; 2]]) -> impl Iterator<Item = ([i16; 2], [i16; 2])> {
    let next = ring.iter().cycle().skip(1);
    ring.iter().copied().zip(next.copied())
}

/// How large the pieces of the data are, in bytes. The shader knows what is in them.
pub const CORNER: u64 = 8;
pub const SIDE: u64 = 16;

/// All houses in the data of a tile
#[derive(Debug, Default, PartialEq)]
pub struct Mesh {
    /// Where a corner of a roof is, how high that is in tenths of a meter, and 0
    pub corners: Vec<[i16; 4]>,
    /// Which of those belong together
    pub triangles: Vec<[u32; 3]>,
    /// From where to where a wall goes, with the house to the right of it, where it starts and ends in tenths of a
    /// meter, how large the house is in units, and 0
    pub sides: Vec<[i16; 8]>,
}

impl Mesh {
    pub fn new(houses: &[House]) -> Self {
        let mut mesh = Self::default();
        houses
            .iter()
            .filter(|h| !h.is_outline)
            .for_each(|h| mesh.add(h));
        mesh
    }

    fn add(&mut self, house: &House) {
        let height = |meters: f32| (meters * 10.0).round() as i16;
        let (base, top) = (height(house.base.min(house.top)), height(house.top));
        let shape = &house.piece.shape;
        let first = self.corners.len() as u32;
        let corners = shape.points.iter().map(|[x, y]| [*x, *y, top, 0]);
        self.corners.extend(corners);
        let triangles = triangles(shape).into_iter();
        self.triangles
            .extend(triangles.map(|t| t.map(|i| i + first)));
        let [left, up, right, down] = house.piece.bounds;
        let size = right.saturating_sub(left).max(down.saturating_sub(up));
        for ring in shape.parts() {
            let sides = around(ring).filter(|(a, b)| a != b && !is_cut(*a, *b));
            self.sides
                .extend(sides.map(|([x, y], [u, v])| [x, y, u, v, base, top, size, 0]));
        }
    }
}

/// How large the area to the right of the way from `a` over `b` to `c` is, twice. It is negative to the left.
fn cross(a: [i16; 2], b: [i16; 2], c: [i16; 2]) -> i64 {
    let by = |from: [i16; 2], to: [i16; 2]| [0, 1].map(|i| i64::from(to[i]) - i64::from(from[i]));
    let ([x, y], [u, v]) = (by(a, b), by(a, c));
    x * v - u * y
}

/// Whether two lines cross each other. It doesn't count if they only have an end in common.
fn crosses(a: [i16; 2], b: [i16; 2], c: [i16; 2], d: [i16; 2]) -> bool {
    if [c, d].iter().any(|p| *p == a || *p == b) {
        return false;
    }
    let is_between = |a, b, c, d| cross(a, b, c).signum() * cross(a, b, d).signum() <= 0;
    is_between(a, b, c, d) && is_between(c, d, a, b)
}

/// An area with holes as triangles, by the numbers of its points
pub fn triangles(shape: &Shape) -> Vec<[u32; 3]> {
    let mut first = 0;
    let rings = shape.parts().map(|part| {
        let ring: Vec<u32> = (first..first + part.len() as u32).collect();
        first += part.len() as u32;
        ring
    });
    let mut rings: Vec<Vec<u32>> = rings.filter(|r| r.len() > 2).collect();
    if rings.is_empty() {
        return Vec::new();
    }
    let mut outer = rings.remove(0);
    let points = &shape.points;
    let at = |i: u32| points[i as usize];
    // Each hole is joined with what is around it, the one at the right first, so the ways there don't cross others.
    let right = |ring: &Vec<u32>| ring.iter().map(|i| at(*i)[0]).max();
    rings.sort_by_key(|ring| std::cmp::Reverse(right(ring)));
    while !rings.is_empty() {
        let hole = rings.remove(0);
        outer = join(&outer, &hole, &rings, points);
    }
    clip(&outer, points)
}

/// One ring that goes around the first one, to the hole, around that, and back
fn join(outer: &[u32], hole: &[u32], others: &[Vec<u32>], points: &[[i16; 2]]) -> Vec<u32> {
    let at = |i: u32| points[i as usize];
    let start = (0..hole.len()).max_by_key(|i| at(hole[*i])[0]);
    let start = start.unwrap_or(0);
    let from = at(hole[start]);
    let far = |i: &usize| {
        let to = at(outer[*i]);
        let along = |i: usize| i64::from(to[i]) - i64::from(from[i]);
        along(0).pow(2) + along(1).pow(2)
    };
    let mut near: Vec<usize> = (0..outer.len()).collect();
    near.sort_by_key(far);
    let is_free = |i: &usize| {
        let to = at(outer[*i]);
        let rings = [outer, hole].into_iter();
        let mut rings = rings.chain(others.iter().map(Vec::as_slice));
        !rings.any(|ring| {
            let next = ring.iter().cycle().skip(1);
            let mut sides = ring.iter().zip(next);
            sides.any(|(a, b)| crosses(from, to, at(*a), at(*b)))
        })
    };
    let end = near.iter().copied().find(is_free).unwrap_or(near[0]);
    let there = outer[..=end].iter();
    let around = hole[start..].iter().chain(&hole[..=start]);
    there.chain(around).chain(&outer[end..]).copied().collect()
}

/// Cut off one corner after the other.
fn clip(ring: &[u32], points: &[[i16; 2]]) -> Vec<[u32; 3]> {
    let count = ring.len();
    let at = |i: usize| points[ring[i] as usize];
    let mut next: Vec<usize> = (1..count).chain([0]).collect();
    let mut last: Vec<usize> = [count - 1].into_iter().chain(0..count - 1).collect();
    let mut found = Vec::new();
    let (mut left, mut tip, mut tries) = (count, 0, 0);
    while left > 2 {
        let (before, after) = (last[tip], next[tip]);
        let [a, b, c] = [before, tip, after].map(at);
        let area = cross(a, b, c);
        let is_in = |p: [i16; 2]| {
            ![a, b, c].contains(&p)
                && cross(a, b, p) >= 0
                && cross(b, c, p) >= 0
                && cross(c, a, p) >= 0
        };
        let has_others = || {
            let mut i = next[after];
            while i != before {
                if is_in(at(i)) {
                    return true;
                }
                i = next[i];
            }
            false
        };
        // If none can be cut off, the shape is broken, and something is better than nothing.
        if area == 0 || tries > left || area > 0 && !has_others() {
            if area > 0 {
                found.push([before, tip, after].map(|i| ring[i]));
            }
            next[before] = after;
            last[after] = before;
            left -= 1;
            tries = 0;
            tip = next[after];
        } else {
            tries += 1;
            tip = after;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes::tests::shapes;

    fn square([left, top, right, bottom]: [i16; 4]) -> [[i16; 2]; 4] {
        [[left, top], [right, top], [right, bottom], [left, bottom]]
    }

    fn hole(sides: [i16; 4]) -> [[i16; 2]; 4] {
        let mut hole = square(sides);
        hole.reverse();
        hole
    }

    /// Twice the area of all rings, and that of all triangles
    fn areas(shape: &Shape) -> (i64, i64) {
        let ring =
            |ring: &[[i16; 2]]| -> i64 { around(ring).map(|(a, b)| cross([0, 0], a, b)).sum() };
        let triangles = triangles(shape).into_iter();
        let triangles = triangles.map(|t| {
            let [a, b, c] = t.map(|i| shape.points[i as usize]);
            assert!(cross(a, b, c) > 0);
            cross(a, b, c)
        });
        (shape.parts().map(ring).sum(), triangles.sum())
    }

    #[test]
    fn simple_ones() {
        let shape = Shape::of(&[&square([0, 0, 10, 10])]);
        assert_eq!(triangles(&shape).len(), 2);
        assert_eq!(areas(&shape), (200, 200));
        // Like an L, with a point too much
        let corner = [[0, 0], [10, 0], [10, 4], [4, 4], [4, 7], [4, 10], [0, 10]];
        let shape = Shape::of(&[&corner]);
        assert_eq!(areas(&shape), (128, 128));
    }

    #[test]
    fn courtyards() {
        let all = [
            square([0, 0, 100, 50]),
            hole([10, 10, 30, 40]),
            hole([40, 10, 60, 40]),
            hole([70, 20, 90, 30]),
        ];
        let parts: Vec<&[[i16; 2]]> = all.iter().map(<[_; 4]>::as_slice).collect();
        let shape = Shape::of(&parts);
        let (rings, triangles) = areas(&shape);
        assert_eq!((rings, triangles), (10_000 - 1200 - 1200 - 400, rings));
    }

    #[test]
    fn a_village() {
        for house in shapes().houses {
            let (rings, triangles) = areas(&house.piece.shape);
            assert_eq!(rings, triangles, "{house:?}");
        }
    }

    #[test]
    fn broken_ones() {
        let line: [[i16; 2]; 4] = [[0, 0], [10, 10], [0, 0], [10, 10]];
        assert!(triangles(&Shape::of(&[&line])).is_empty());
        let knot: [[i16; 2]; 4] = [[0, 0], [10, 10], [10, 0], [0, 10]];
        assert!(triangles(&Shape::of(&[&knot])).len() <= 2);
        assert!(triangles(&Shape::of(&[&[[0, 0], [1, 1]]])).is_empty());
        assert!(triangles(&Shape::default()).is_empty());
    }

    #[test]
    fn meshes() {
        let house = |sides, is_outline| House {
            piece: Shape::of(&[&square(sides)]).into(),
            top: 12.5,
            base: 0.0,
            is_outline,
        };
        let mesh = Mesh::new(&[
            house([0, 0, 10, 20], false),
            house([0, 0, 100, 200], true),
            house([4000, 0, 4160, 10], false),
        ]);
        assert_eq!(mesh.corners.len(), 8, "without the outline");
        assert_eq!(mesh.corners[1], [10, 0, 125, 0]);
        assert!(mesh.triangles[2].iter().all(|i| *i >= 4));
        assert_eq!(mesh.sides[0], [0, 0, 10, 0, 0, 125, 20, 0]);
        assert_eq!(mesh.sides.len(), 7, "the tile isn't the end of the house");
    }
}

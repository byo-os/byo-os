//! Our logo as a neon sign on a wall of bricks. The light of the tubes is worked out for the wall, so it lights edges of bricks from
//! the side that a tube is on.

use crate::draw::{Color, Ink, Sheet, curve, mix, open, rows, scale, smooth};
use crate::logo;
use crate::noise::{at, rough, soft};
use crate::solid::{V3, along, dot, flat, unit};
use crate::walls::Ask;

type Point = (f32, f32);

/// How far tubes are from the wall, and how thick, if letters are 1 high
const AWAY: f32 = 0.10;
const THICK: f32 = 0.034;

struct Tube {
    points: Vec<Point>,
    letter: usize,
}

/// Points at even distances along a ring of lines, and corners that are a bit round, as glass can't be bent sharply
fn even(ring: &[Point], step: f32) -> Vec<Point> {
    let far = |a: Point, b: Point| (b.0 - a.0).hypot(b.1 - a.1);
    let next = |i: usize| ring[(i + 1) % ring.len()];
    let whole: f32 = (0..ring.len()).map(|i| far(ring[i], next(i))).sum();
    let count = (whole / step).round().max(12.0) as usize;
    let (mut made, mut i, mut from) = (Vec::with_capacity(count), 0, 0.0);
    for n in 0..count {
        let want = whole * n as f32 / count as f32;
        while i + 1 < ring.len() && from + far(ring[i], next(i)) < want {
            from += far(ring[i], next(i));
            i += 1;
        }
        let t = (want - from) / far(ring[i], next(i)).max(1e-9);
        let (a, b) = (ring[i], next(i));
        made.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
    }
    for _ in 0..7 {
        let of = |i: usize| {
            let (a, b, c) = (
                made[(i + count - 1) % count],
                made[i],
                made[(i + 1) % count],
            );
            ((a.0 + b.0 * 2.0 + c.0) / 4.0, (a.1 + b.1 * 2.0 + c.1) / 4.0)
        };
        made = (0..count).map(of).collect();
    }
    made
}

/// The tubes of all letters: a bit inside of their outlines, and open at the bottom
fn tubes() -> Vec<Tube> {
    let mut all = Vec::new();
    for (letter, path) in logo::letters().iter().enumerate() {
        let mut rings: Vec<Vec<Point>> = Vec::new();
        let mut last = None;
        for (a, b) in flat(path) {
            match rings.last_mut() {
                Some(ring) if last == Some(a) => ring.push(a),
                _ => rings.push(vec![a]),
            }
            last = Some(b);
        }
        for ring in rings {
            let points = even(&ring, 0.018);
            let count = points.len();
            let space: f32 = (0..count)
                .map(|i| (points[i], points[(i + 1) % count]))
                .map(|(a, b)| a.0 * b.1 - b.0 * a.1)
                .sum();
            // Into the letter, also from holes, which are the other way around
            let side = 0.036
                * space.signum()
                * if ring_is_hole(&points, path) {
                    -1.0
                } else {
                    1.0
                };
            let moved: Vec<Point> = (0..count)
                .map(|i| {
                    let (a, b) = (points[(i + count - 1) % count], points[(i + 1) % count]);
                    let way = (b.0 - a.0, b.1 - a.1);
                    let long = way.0.hypot(way.1).max(1e-9);
                    (
                        points[i].0 - way.1 / long * side,
                        points[i].1 + way.0 / long * side,
                    )
                })
                .collect();
            // In corners, it would cross itself.
            let is_free = |p: &&Point| points.iter().all(|q| far(**p, *q) > side.abs() * 0.98);
            let kept: Vec<Point> = moved.iter().filter(is_free).copied().collect();
            let round = even(&kept, 0.018);
            // It begins at the bottom, where one notices it least.
            let middle = round.iter().map(|p| p.0).sum::<f32>() / round.len() as f32;
            let place = |p: &Point| p.1 - (p.0 - middle).abs() * 0.05;
            let start =
                (0..round.len()).max_by(|a, b| place(&round[*a]).total_cmp(&place(&round[*b])));
            let start = start.unwrap_or(0);
            let points = (2..round.len() - 1).map(|k| round[(start + k) % round.len()]);
            all.push(Tube {
                points: points.collect(),
                letter,
            });
        }
    }
    all
}

fn far(a: Point, b: Point) -> f32 {
    (b.0 - a.0).hypot(b.1 - a.1)
}

/// Whether another ring of the letter is around this one
fn ring_is_hole(points: &[Point], path: &tiny_skia::Path) -> bool {
    let (left, top) = points
        .iter()
        .fold((f32::MAX, f32::MAX), |m, p| (m.0.min(p.0), m.1.min(p.1)));
    let all = path.bounds();
    (left - all.left()).max(top - all.top()) > 0.05
}

/// Light that gets to places of the wall from all sides: for each letter how much, in which direction
struct Field {
    wide: usize,
    step: f32,
    all: Vec<[V3; 3]>,
}

impl Field {
    /// `corner` is the upper left one of the picture, and all is measured in heights of letters.
    fn new(tubes: &[Tube], corner: Point, size: Point) -> Self {
        let step = 0.022;
        let wide = (size.0 / step) as usize + 3;
        let high = (size.1 / step) as usize + 3;
        let mut all = vec![[[0.0; 3]; 3]; wide * high];
        rows(&mut all, wide, |j, row| {
            for (i, sum) in row.iter_mut().enumerate() {
                let (x, y) = (corner.0 + i as f32 * step, corner.1 + j as f32 * step);
                for tube in tubes {
                    for p in &tube.points {
                        let to = [p.0 - x, p.1 - y, AWAY];
                        let near = 1.0 / dot(to, to);
                        sum[tube.letter] = along(sum[tube.letter], to, near * near.sqrt() * 0.018);
                    }
                }
            }
        });
        Self { wide, step, all }
    }

    /// At a place that is so far from the corner
    fn at(&self, x: f32, y: f32) -> [V3; 3] {
        let (x, y) = (x / self.step, y / self.step);
        let (i, j) = (x as usize, y as usize);
        let (s, t) = (x.fract(), y.fract());
        let of = |i: usize, j: usize| &self.all[j * self.wide + i];
        let (a, b, c, d) = (of(i, j), of(i + 1, j), of(i, j + 1), of(i + 1, j + 1));
        let share = [(1.0 - s) * (1.0 - t), s * (1.0 - t), (1.0 - s) * t, s * t];
        [0, 1, 2].map(|n| {
            [0, 1, 2].map(|k| {
                a[n][k] * share[0] + b[n][k] * share[1] + c[n][k] * share[2] + d[n][k] * share[3]
            })
        })
    }
}

/// How far a place of the wall comes out, and how much of it is brick instead of mortar
fn wall(x: f32, y: f32) -> (f32, f32, (i32, i32)) {
    const BRICK: Point = (0.345, 0.118);
    const GAP: f32 = 0.0085;
    let row = (y / BRICK.1).floor();
    let x0 = x + if row as i32 % 2 == 0 {
        0.0
    } else {
        BRICK.0 / 2.0
    };
    let col = (x0 / BRICK.0).floor();
    let which = (col as i32, row as i32);
    // No two are laid in the same way, and their edges are worn.
    let own = |seed: u32| at(which.0, which.1, seed) - 0.5;
    let wave =
        (soft(x * 17.0, y * 17.0, 21) - 0.5) * 0.011 + (soft(x * 60.0, y * 60.0, 22) - 0.5) * 0.005;
    let fx = (x0 - col * BRICK.0 - BRICK.0 / 2.0 - own(1) * 0.008).abs() + wave;
    let fy = (y - row * BRICK.1 - BRICK.1 / 2.0 - own(2) * 0.004).abs() + wave * 0.8;
    let (ex, ey) = (BRICK.0 / 2.0 - GAP - fx, BRICK.1 / 2.0 - GAP - fy);
    let corner = 0.014;
    let (cx, cy) = ((corner - ex).max(0.0), (corner - ey).max(0.0));
    let inside = corner - cx.hypot(cy);
    let brick = smooth(-0.003, 0.004, inside);
    let round = smooth(-0.003, 0.013, inside);
    let lean = own(3) * (x0 - col * BRICK.0 - BRICK.0 / 2.0) * 0.05 + own(4) * 0.004;
    let grain = rough(x * 42.0, y * 42.0, 4, 23) * 0.0075;
    // Holes where a bit has broken off
    let holes = smooth(0.66, 0.80, rough(x * 24.0, y * 24.0, 2, 24)) * 0.006;
    let mortar = rough(x * 90.0, y * 90.0, 2, 25) * 0.005;
    (
        round * (0.017 + lean) + brick * (grain - holes) + (1.0 - brick) * mortar,
        brick,
        which,
    )
}

fn light(color: Color) -> Color {
    color.map(|c| c.powf(2.2))
}

/// From light to what screens show, without cutting off what is bright
fn shown(light: Color) -> Color {
    let most = light.iter().copied().fold(0.0, f32::max);
    let level = if most > 0.5 {
        0.5 + 0.5 * (1.0 - (-(most - 0.5) / 0.9).exp())
    } else {
        most
    };
    light.map(|c| (c / most.max(1e-5) * level).max(0.0).powf(1.0 / 2.2))
}

pub fn neon(sheet: &mut Sheet, ask: &Ask) {
    let (w, h) = sheet.size();
    let (night, brick) = (light(ask.color(0)), light(ask.color(1)));
    let mortar = mix(brick, [0.42, 0.40, 0.38], 0.55);
    let size = (h * 0.42).min(w * 0.27);
    let corner = (-(w / size - logo::WIDTH) / 2.0, -(h * 0.47 / size - 0.5));
    let tubes = tubes();
    let field = Field::new(&tubes, corner, (w / size, h / size));
    // What neon really shines with is a bit softer than our colors.
    let gas = logo::COLORS.map(|c| add_white(light(c), 0.02));
    let pixel = (1.0 / size).max(0.0016);
    sheet.shade(|x, y| {
        let (x, y) = (x / size, y / size);
        // Far from 0, so that bricks go on to all sides
        let (bx, by) = (x + corner.0 + 69.07, y + corner.1 + 47.24);
        let (high, much, which) = wall(bx, by);
        let (right, ..) = wall(bx + pixel, by);
        let (down, ..) = wall(bx, by + pixel);
        let slope = 0.8 / pixel;
        let normal = unit([(high - right) * slope, (high - down) * slope, 1.0]);
        let tone = 0.55 + 0.75 * at(which.0, which.1, 9);
        let dirt = 0.55 + 0.75 * rough(bx * 6.0, by * 6.0, 4, 26);
        let warm = at(which.0, which.1, 10) - 0.5;
        let own = [
            brick[0] * (1.0 + warm * 0.5),
            brick[1],
            brick[2] * (1.0 - warm * 0.4),
        ];
        let color = scale(mix(mortar, own, much), (0.6 + (tone - 0.6) * much) * dirt);
        // Less light gets into the gaps.
        let open = 0.30 + 0.70 * smooth(-0.002, 0.018, high);
        let mut sum = [0, 1, 2].map(|k| night[k] * color[k] * 2.0 * open);
        for (from, gas) in field.at(x, y).iter().zip(&gas) {
            let front = dot(*from, normal).max(0.0);
            let long = dot(*from, *from).sqrt().max(1e-6);
            // Bricks shine a bit if they are lit from the side that is turned away.
            let half = unit(along([0.0, 0.0, 1.0], *from, 1.0 / long));
            let spot = dot(half, normal).max(0.0).powi(24) * 0.02 * much;
            for k in 0..3 {
                let much = front * color[k] * 0.62 + spot * long;
                sum[k] += gas[k] * (much * open + long * long * 0.00075);
            }
        }
        shown(sum)
    });

    let to = |p: Point| ((p.0 - corner.0) * size, (p.1 - corner.1) * size);
    cables(sheet, &tubes, size, &to);
    for tube in &tubes {
        let color = logo::COLORS[tube.letter];
        let points: Vec<Point> = tube.points.iter().map(|p| to(*p)).collect();
        let Some(path) = curve(&points, false) else {
            continue;
        };
        // The air around it, and the picture of a lens
        for (wide, much) in [(0.075, 0.10), (0.060, 0.14), (0.048, 0.22)] {
            sheet.stroke(&path, &Ink::plain(color, much).lit(), size * wide);
        }
        // Glass: its own color at the edges, where there is more of it, and almost white in the middle
        sheet.stroke(&path, &Ink::plain(scale(color, 0.80), 1.0), size * THICK);
        for (wide, pale) in [
            (0.86, 0.10),
            (0.72, 0.26),
            (0.58, 0.42),
            (0.42, 0.56),
            (0.26, 0.66),
        ] {
            sheet.stroke(
                &path,
                &Ink::plain(mix(color, [1.0; 3], pale), 0.75),
                size * THICK * wide,
            );
        }
        // Both ends are painted black and go into the wall.
        let last = points.len() - 1;
        for (end, near) in [(0, 2), (last, last - 2)] {
            let (a, b) = (points[end], points[near]);
            let paint = [a, ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)];
            if let Some(path) = open(&paint) {
                sheet.stroke(&path, &Ink::plain([0.03; 3], 1.0), size * THICK * 1.12);
                sheet.stroke(
                    &path,
                    &Ink::plain(mix([0.1; 3], color, 0.25), 0.7),
                    size * THICK * 0.35,
                );
            }
        }
        // Clips of wire that hold it
        let count = if points.len() > 90 { 4 } else { 2 };
        for k in 1..=count {
            let i = points.len() * k / (count + 1);
            let (a, b) = (points[i - 1], points[i + 1]);
            let long = far(a, b).max(1e-6);
            let side = ((b.1 - a.1) / long, -(b.0 - a.0) / long);
            let reach = size * THICK * 0.62;
            let at = |much: f32| (points[i].0 + side.0 * much, points[i].1 + side.1 * much);
            let ink = Ink::plain(mix([0.20; 3], color, 0.35), 0.9);
            sheet.line(at(-reach), at(reach), size * 0.006, &ink);
        }
    }
}

/// From one letter to the next, and down to where the power is
fn cables(sheet: &mut Sheet, tubes: &[Tube], size: f32, to: &impl Fn(Point) -> Point) {
    // Those of holes go into the wall.
    let outer = (0..3).filter_map(|n| tubes.iter().find(|t| t.letter == n));
    let ends: Vec<(Point, Point)> = outer
        .map(|t| (to(t.points[0]), to(t.points[t.points.len() - 1])))
        .collect();
    let mut all: Vec<Vec<Point>> = Vec::new();
    for pair in ends.windows(2) {
        let (a, b) = (pair[0].1, pair[1].0);
        let down = size * (0.07 + 0.05 * far(a, b) / size);
        all.push(vec![
            a,
            ((a.0 * 2.0 + b.0) / 3.0, a.1.max(b.1) + down),
            ((a.0 + b.0 * 2.0) / 3.0, a.1.max(b.1) + down),
            b,
        ]);
    }
    if let Some((_, end)) = ends.last() {
        let h = sheet.height();
        let (x, y) = *end;
        all.push(vec![
            (x, y),
            (x + size * 0.03, y + size * 0.14),
            (x + size * 0.26, y + size * 0.42),
            (x + size * 0.24, h + size * 0.1),
        ]);
    }
    for points in &all {
        // Its shadow, which is soft, as light comes from above
        let below: Vec<Point> = points.iter().map(|p| (p.0, p.1 + size * 0.016)).collect();
        if let Some(path) = curve(&below, false) {
            for wide in [0.034, 0.024, 0.014] {
                sheet.stroke(&path, &Ink::plain([0.0; 3], 0.22), size * wide);
            }
        }
        if let Some(path) = curve(points, false) {
            sheet.stroke(&path, &Ink::plain([0.018, 0.016, 0.02], 1.0), size * 0.014);
            sheet.stroke(&path, &Ink::plain([0.16, 0.15, 0.17], 0.5), size * 0.003);
        }
    }
}

fn add_white(color: Color, much: f32) -> Color {
    color.map(|c| c * (1.0 - much) + much)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tubes_are_in_their_letters() {
        let all = tubes();
        // B has two holes, and O one
        let of = |n| all.iter().filter(|t| t.letter == n).count();
        assert_eq!([of(0), of(1), of(2)], [3, 1, 2]);
        for tube in &all {
            let is_in = |p: &Point| (0.0..logo::WIDTH).contains(&p.0) && (0.0..1.01).contains(&p.1);
            assert!(tube.points.iter().all(is_in));
            let steps = tube.points.windows(2).map(|p| far(p[0], p[1]));
            assert!(steps.fold(0.0, f32::max) < 0.04);
        }
    }
}

//! What has to be worked out before GSK can draw something

use byo_compositor::engine::Rgba;

/// `x y width height`
pub type Area = [f32; 4];

/// Colors along a gradient. The places of the stops are from 0 to 1, between `first` and `last` of its shape.
#[derive(Clone, Debug, PartialEq)]
pub struct Stops {
    pub first: f32,
    pub last: f32,
    pub stops: Vec<(f32, Rgba)>,
}

/// GSK only takes stops from 0 to 1, at least two of them, and mixes colors that are multiplied with their alpha. Ours can be anywhere, and
/// aren't multiplied.
pub fn stops(all: &[(f32, Rgba)]) -> Option<Stops> {
    let (first, from) = *all.first()?;
    let (last, to) = *all.last()?;
    if last - first < 1e-4 {
        let stops = vec![(0.0, from), (1.0, to)];
        return Some(Stops {
            first,
            last: first + 1e-4,
            stops,
        });
    }
    let place = |at: f32| ((at - first) / (last - first)).clamp(0.0, 1.0);
    let stops = mixed(all).into_iter().map(|(at, color)| (place(at), color));
    Some(Stops {
        first,
        last,
        stops: stops.collect(),
    })
}

/// The same for one around a center, where nothing is before 0
pub fn stops_around(all: &[(f32, Rgba)]) -> Option<Stops> {
    let after = all.iter().position(|s| s.0 >= 0.0);
    let Some(after) = after else {
        let last = all.last()?.1;
        return stops(&[(0.0, last), (1.0, last)]);
    };
    if after == 0 {
        return stops(all);
    }
    let (a, b) = (all[after - 1], all[after]);
    let part = -a.0 / (b.0 - a.0).max(1e-6);
    let mut new = vec![(0.0, mix(a.1, b.1, part))];
    new.extend_from_slice(&all[after..]);
    stops(&new)
}

fn mix(a: Rgba, b: Rgba, part: f32) -> Rgba {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * part)
}

/// Where both the color and the alpha change, more stops between them make it look as if it wasn't multiplied.
fn mixed(all: &[(f32, Rgba)]) -> Vec<(f32, Rgba)> {
    const STEPS: usize = 4;
    let mut new = Vec::new();
    for pair in all.windows(2) {
        let ((from, a), (to, b)) = (pair[0], pair[1]);
        let is_plain = a[3] == b[3] || a[..3] == b[..3] || to <= from;
        for i in 0..if is_plain { 1 } else { STEPS } {
            let part = i as f32 / STEPS as f32;
            new.push((from + (to - from) * part, mix(a, b, part)));
        }
    }
    new.extend(all.last());
    new
}

/// Something that is turned and so on, as GSK has it: turned first, then skewed to the side, then scaled
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    /// Both in degrees
    pub angle: f32,
    pub skew: f32,
    pub scale: [f32; 2],
}

/// `None` if nothing is left of it
pub fn turn([a, b, c, d]: [f32; 4]) -> Option<Turn> {
    let wide = a.hypot(b);
    let high = (a * d - b * c) / wide.max(1e-6);
    if wide < 1e-4 || high.abs() < 1e-4 {
        return None;
    }
    let aside = (a * c + b * d) / wide;
    Some(Turn {
        angle: b.atan2(a).to_degrees(),
        skew: (aside / high).atan().to_degrees(),
        scale: [wide, high],
    })
}

/// Where a part of a picture goes
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    /// Where the whole picture would be, from the corner of the part. What isn't in the part is cut off.
    pub whole: Area,
    pub flips: [bool; 2],
}

/// `from` is in pixels of the picture, and `to` in the box. It is flipped if its width or height are negative.
pub fn placed(from: Area, to: Area, size: [f32; 2]) -> Option<Placed> {
    let mut whole = [0.0; 4];
    let mut flips = [false; 2];
    for i in 0..2 {
        let (start, length) = (from[i].min(from[i] + from[i + 2]), from[i + 2].abs());
        if length <= 0.0 || to[i + 2] <= 0.0 {
            return None;
        }
        let scale = to[i + 2] / length;
        whole[i] = -start * scale;
        whole[i + 2] = size[i] * scale;
        flips[i] = from[i + 2] < 0.0;
    }
    Some(Placed { whole, flips })
}

/// How far from the top, right, bottom and left the lines of `rings` begin, as in `edges.wgsl` of the compositor: inside of the border, unless
/// that is a frame.
pub fn ring_start(border: [f32; 4], count: usize, width: f32) -> [f32; 4] {
    let all = count as f32 * width;
    let is_frame = |b: f32| b > all.min(2.5 * width);
    let has_frame = border.iter().any(|b| *b > 2.5 * width);
    border.map(|b| if has_frame || is_frame(b) { 0.0 } else { b })
}

/// The top and left of a line, and its bottom and right. Where they meet between their two colors, it is the second one's.
pub fn ring([x, y, w, h]: Area, width: f32) -> ([Area; 2], [Area; 2]) {
    let (right, bottom) = (x + w - width, y + h - width);
    let start = [
        [x, y, (w - width).max(0.0), width],
        [x, y + width, width, (h - 2.0 * width).max(0.0)],
    ];
    let end = [
        [right, y, width, h],
        [x, bottom, (w - width).max(0.0), width],
    ];
    (start, end)
}

/// Every other pixel of a line that is as wide as one. `origin` is where they are counted from.
pub fn dots([x, y, w, h]: Area, origin: [f32; 2], width: f32) -> Vec<Area> {
    let count = |length: f32| (length / width).round() as i32;
    let first = [count(x - origin[0]), count(y - origin[1])];
    let mut dots = Vec::new();
    for j in 0..count(h) {
        for i in 0..count(w) {
            if (first[0] + i + first[1] + j) % 2 == 0 {
                dots.push([x + i as f32 * width, y + j as f32 * width, width, width]);
            }
        }
    }
    dots
}

/// The largest picture that is made of a text at once, in pixels
const TILE: [i32; 2] = [2048, 1024];

/// Whole pixels that something is in, in parts that aren't too large
pub fn tiles([left, top, right, bottom]: [f32; 4]) -> Vec<[i32; 4]> {
    if right <= left || bottom <= top {
        return Vec::new();
    }
    let (left, top) = (left.floor() as i32, top.floor() as i32);
    let (right, bottom) = (right.ceil() as i32, bottom.ceil() as i32);
    let mut tiles = Vec::new();
    for y in (top..bottom).step_by(TILE[1] as usize) {
        for x in (left..right).step_by(TILE[0] as usize) {
            tiles.push([x, y, TILE[0].min(right - x), TILE[1].min(bottom - y)]);
        }
    }
    tiles
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Rgba = [1.0, 0.0, 0.0, 1.0];
    const BLUE: Rgba = [0.0, 0.0, 1.0, 1.0];

    #[test]
    fn stops_are_from_0_to_1() {
        let all = stops(&[(-1.0, RED), (0.0, BLUE), (3.0, RED)]).unwrap();
        assert_eq!((all.first, all.last), (-1.0, 3.0));
        assert_eq!(all.stops, [(0.0, RED), (0.25, BLUE), (1.0, RED)]);
        assert_eq!(stops(&[]), None);
        assert_eq!(stops(&[(0.5, RED)]).unwrap().stops.len(), 2);
    }

    #[test]
    fn nothing_is_before_the_center() {
        let all = stops_around(&[(-1.0, RED), (1.0, BLUE)]).unwrap();
        assert_eq!((all.first, all.last), (0.0, 1.0));
        assert_eq!(all.stops[0].1, [0.5, 0.0, 0.5, 1.0]);
        let all = stops_around(&[(-2.0, RED), (-1.0, BLUE)]).unwrap();
        assert_eq!(all.stops, [(0.0, BLUE), (1.0, BLUE)]);
    }

    #[test]
    fn colors_that_fade() {
        let clear = [0.0; 4];
        let all = stops(&[(0.0, RED), (1.0, clear)]).unwrap();
        assert_eq!(all.stops.len(), 5);
        assert_eq!(all.stops[2], (0.5, [0.5, 0.0, 0.0, 0.5]));
        assert_eq!(stops(&[(0.0, RED), (1.0, BLUE)]).unwrap().stops.len(), 2);
    }

    /// What the parts of a turn do to a point
    fn apply(turn: Turn, [x, y]: [f32; 2]) -> [f32; 2] {
        let (x, y) = (x * turn.scale[0], y * turn.scale[1]);
        let x = x + turn.skew.to_radians().tan() * y;
        let (sin, cos) = turn.angle.to_radians().sin_cos();
        [x * cos - y * sin, x * sin + y * cos]
    }

    #[test]
    fn turns() {
        for m in [
            [1.0, 0.0, 0.0, 1.0],
            [0.0, 1.0, -1.0, 0.0],
            [2.0, 0.0, 0.0, -0.5],
            [-1.0, 0.0, 0.0, 1.0],
            [1.0, 0.3, -0.7, 2.0],
        ] {
            let turn = turn(m).unwrap();
            for ([x, y], wanted) in [([1.0, 0.0], [m[0], m[1]]), ([0.0, 1.0], [m[2], m[3]])] {
                let is = apply(turn, [x, y]);
                let off = (is[0] - wanted[0]).abs() + (is[1] - wanted[1]).abs();
                assert!(off < 1e-4, "{m:?} {is:?} {wanted:?}");
            }
        }
        assert_eq!(turn([0.0; 4]), None);
        assert_eq!(turn([1.0, 0.0, 0.0, 0.0]), None);
    }

    #[test]
    fn parts_of_pictures() {
        let whole = placed([0.0, 0.0, 20.0, 10.0], [5.0, 5.0, 40.0, 10.0], [20.0, 10.0]);
        assert_eq!(whole.unwrap().whole, [0.0, 0.0, 40.0, 10.0]);
        let part = placed(
            [10.0, 0.0, -10.0, 10.0],
            [0.0, 0.0, 20.0, 10.0],
            [20.0, 10.0],
        )
        .unwrap();
        assert_eq!(part.whole, [0.0, 0.0, 40.0, 10.0]);
        assert_eq!(part.flips, [true, false]);
        assert_eq!(placed([0.0; 4], [0.0, 0.0, 1.0, 1.0], [1.0, 1.0]), None);
    }

    #[test]
    fn rings_are_in_borders_but_not_in_frames() {
        assert_eq!(ring_start([1.0; 4], 2, 1.0), [1.0; 4]);
        assert_eq!(ring_start([4.0, 1.0, 1.0, 1.0], 2, 1.0), [0.0; 4]);
        assert_eq!(ring_start([2.0, 0.0, 0.0, 0.0], 1, 1.0), [0.0; 4]);
    }

    #[test]
    fn lines_meet_once() {
        let (start, end) = ring([0.0, 0.0, 10.0, 6.0], 1.0);
        let area = |all: &[Area]| all.iter().map(|a| a[2] * a[3]).sum::<f32>();
        assert_eq!(area(&start) + area(&end), 10.0 * 2.0 + 4.0 * 2.0);
        assert_eq!(end[0], [9.0, 0.0, 1.0, 6.0]);
        let right = dots([9.0, 0.0, 1.0, 6.0], [0.0, 0.0], 1.0);
        assert_eq!(
            right.iter().map(|d| d[1]).collect::<Vec<_>>(),
            [1.0, 3.0, 5.0]
        );
    }

    #[test]
    fn tiles_cover_everything() {
        assert!(tiles([f32::MAX, f32::MAX, f32::MIN, f32::MIN]).is_empty());
        assert_eq!(tiles([-0.5, 1.2, 9.5, 3.0]), [[-1, 1, 11, 2]]);
        let all = tiles([0.0, 0.0, 3000.0, 1500.0]);
        assert_eq!(all.len(), 4);
        assert_eq!(all[3], [2048, 1024, 952, 476]);
    }
}

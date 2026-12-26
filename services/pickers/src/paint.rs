//! Marks as pixels, and what is left of a picture where something is hidden.

use byo_kit::icons::Picture;
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

use crate::ink::{self, Shape, Step};
use crate::marks::{Kind, Mark, Rect};

/// Larger pictures than that aren't made for a single mark, but less sharp ones.
const MOST: f64 = 4096.0;

fn path(steps: &[Step]) -> Option<Path> {
    let mut path = PathBuilder::new();
    let f = |(x, y): (f64, f64)| (x as f32, y as f32);
    for step in steps {
        match *step {
            Step::Move(to) => {
                let (x, y) = f(to);
                path.move_to(x, y);
            }
            Step::Line(to) => {
                let (x, y) = f(to);
                path.line_to(x, y);
            }
            Step::Curve(a, b, to) => {
                let ((ax, ay), (bx, by), (x, y)) = (f(a), f(b), f(to));
                path.cubic_to(ax, ay, bx, by, x, y);
            }
            Step::Close => path.close(),
        }
    }
    path.finish()
}

/// Shapes on a picture that has nothing else on it. A point is moved by `from`, and then gets `scale` times larger.
fn draw(
    shapes: &[Shape],
    from: (f64, f64),
    scale: f64,
    (width, height): (u32, u32),
) -> Option<Pixmap> {
    let mut pixels = Pixmap::new(width.max(1), height.max(1))?;
    // Numbers that are close to zero are more exact.
    let transform = Transform::from_scale(scale as f32, scale as f32);
    for shape in shapes {
        let moved = shape.steps.iter();
        let moved: Vec<Step> = moved
            .map(|s| s.map(|(x, y)| (x - from.0, y - from.1)))
            .collect();
        let Some(path) = path(&moved) else {
            continue;
        };
        let mut paint = Paint::default();
        let [r, g, b, a] = shape.color.bytes();
        paint.set_color_rgba8(r, g, b, a);
        paint.anti_alias = true;
        match shape.line {
            None => pixels.fill_path(&path, &paint, FillRule::Winding, transform, None),
            Some(width) => {
                let stroke = Stroke {
                    width: width as f32,
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                };
                pixels.stroke_path(&path, &paint, &stroke, transform, None);
            }
        }
    }
    Some(pixels)
}

fn empty() -> Picture {
    Picture {
        width: 1,
        height: 1,
        rgba: vec![0; 4],
    }
}

/// A rectangle of shapes as a picture of its own, with so many pixels for each unit
pub fn picture(shapes: &[Shape], [left, top, width, height]: Rect, scale: f64) -> Picture {
    let scale = scale.min(MOST / width.max(height).max(1e-6));
    let side = |length: f64| (length * scale).ceil().clamp(1.0, MOST) as u32;
    let size = (side(width), side(height));
    let Some(pixels) = draw(shapes, (left, top), scale, size) else {
        return empty();
    };
    Picture {
        width: size.0,
        height: size.1,
        rgba: pixels.take_demultiplied(),
    }
}

/// How large the blocks are that nothing smaller can be seen in, in pixels of a picture
fn block(part: [usize; 4], picture: &Picture) -> usize {
    let longer = picture.width.max(picture.height) as usize;
    // Small things in large pictures need as much as large ones: letters can be of any size.
    let shorter = part[2].min(part[3]);
    (longer / 80).max(shorter / 6).max(8)
}

/// Which pixels a rectangle covers. Those that it touches count.
fn pixels_in([left, top, width, height]: Rect, scale: f64, picture: &Picture) -> [usize; 4] {
    let edge = |at: f64, all: u32| (at * scale).clamp(0.0, f64::from(all));
    let (x, y) = (
        edge(left, picture.width).floor() as usize,
        edge(top, picture.height).floor() as usize,
    );
    let right = edge(left + width, picture.width).ceil() as usize;
    let bottom = edge(top + height, picture.height).ceil() as usize;
    [x, y, right.saturating_sub(x), bottom.saturating_sub(y)]
}

/// What takes the place of a part of a picture: only the average color of each block is still in it. `scale` is how
/// many pixels a unit has.
pub fn hidden(mark: &Mark, picture: &Picture, scale: f64) -> Option<([usize; 4], Picture)> {
    let part = pixels_in(mark.frame(), scale, picture);
    let [left, top, width, height] = part;
    if width == 0 || height == 0 {
        return None;
    }
    let row = picture.width as usize;
    let result = |rgba| Picture {
        width: width as u32,
        height: height as u32,
        rgba,
    };
    if mark.kind == Kind::Cover {
        return Some((part, result([0, 0, 0, 255].repeat(width * height))));
    }
    let size = block(part, picture);
    let (across, down) = (width.div_ceil(size), height.div_ceil(size));
    let mut blocks = vec![[0_f64; 4]; across * down];
    let mut counts = vec![0_f64; across * down];
    let pixels = picture.rgba.as_chunks::<4>().0;
    for y in 0..height {
        for x in 0..width {
            let to = y / size * across + x / size;
            let color = pixels[(top + y) * row + left + x];
            (0..4).for_each(|c| blocks[to][c] += f64::from(color[c]));
            counts[to] += 1.0;
        }
    }
    for (block, count) in blocks.iter_mut().zip(&counts) {
        block.iter_mut().for_each(|c| *c = (*c / count).round());
    }
    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            if mark.kind == Kind::Pixels {
                rgba.extend(blocks[y / size * across + x / size].map(|c| c as u8));
                continue;
            }
            // From the middle of one block to that of the next
            let place = |at: usize, count: usize| {
                let at = ((at as f64 + 0.5) / size as f64 - 0.5).clamp(0.0, (count - 1) as f64);
                let first = at.floor() as usize;
                let part = at - at.floor();
                // Without edges between them
                let part = part * part * (3.0 - 2.0 * part);
                (first, (first + 1).min(count - 1), part)
            };
            let (x0, x1, px) = place(x, across);
            let (y0, y1, py) = place(y, down);
            let color = [0, 1, 2, 3].map(|c| {
                let of = |x: usize, y: usize| blocks[y * across + x][c];
                let above = of(x0, y0) * (1.0 - px) + of(x1, y0) * px;
                let below = of(x0, y1) * (1.0 - px) + of(x1, y1) * px;
                (above * (1.0 - py) + below * py).round() as u8
            });
            rgba.extend(color);
        }
    }
    Some((part, result(rgba)))
}

/// Put all marks on a picture for good. What is hidden is gone first, whatever the order.
pub fn flatten(picture: &mut Picture, marks: &[Mark], scale: f64) {
    let row = picture.width as usize;
    for mark in marks.iter().filter(|m| m.kind.hides()) {
        let Some(([left, top, width, _], new)) = hidden(mark, picture, scale) else {
            continue;
        };
        for (y, line) in new.rgba.chunks(width * 4).enumerate() {
            let start = ((top + y) * row + left) * 4;
            picture.rgba[start..start + width * 4].copy_from_slice(line);
        }
    }
    let size = (picture.width, picture.height);
    for mark in marks.iter().filter(|m| !m.kind.hides()) {
        // Only the part of the picture that it is on
        let [x, y, width, height] = pixels_in(mark.bounds(), scale, picture);
        if width == 0 || height == 0 {
            continue;
        }
        let from = (x as f64 / scale, y as f64 / scale);
        let shapes = ink::shapes(mark);
        let Some(above) = draw(&shapes, from, scale, (width as u32, height as u32)) else {
            continue;
        };
        debug_assert!(x + width <= size.0 as usize && y + height <= size.1 as usize);
        for (i, new) in above.pixels().iter().enumerate() {
            let alpha = f32::from(new.alpha()) / 255.0;
            if alpha <= 0.0 {
                continue;
            }
            let at = ((y + i / width) * row + x + i % width) * 4;
            let below = f32::from(picture.rgba[at + 3]) / 255.0 * (1.0 - alpha);
            let all = alpha + below;
            for (c, new) in [new.red(), new.green(), new.blue()].into_iter().enumerate() {
                let old = f32::from(picture.rgba[at + c]);
                // The new color is multiplied by its alpha already.
                let color = (f32::from(new) + old * below) / all;
                picture.rgba[at + c] = color.round().min(255.0) as u8;
            }
            picture.rgba[at + 3] = (all * 255.0).round().min(255.0) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::Color;
    use crate::marks::Spot;

    /// Black and white lines, one pixel wide
    fn lines(size: u32) -> Picture {
        let pixel = |i: u32| if i % 2 == 0 { [255; 4] } else { [0, 0, 0, 255] };
        Picture {
            width: size,
            height: size,
            rgba: (0..size * size).flat_map(|i| pixel(i % size)).collect(),
        }
    }

    fn mark(kind: Kind, from: (f64, f64), to: (f64, f64)) -> Mark {
        let spots = [from, to].map(|(x, y)| Spot::new(x, y)).to_vec();
        Mark::new(kind, vec![spots], Color::new(1.0, 0.0, 0.0), 4.0)
    }

    fn at(picture: &Picture, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * picture.width + x) * 4) as usize;
        picture.rgba[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn what_is_hidden_is_gone() {
        for kind in [Kind::Blur, Kind::Pixels, Kind::Cover] {
            let mut picture = lines(200);
            flatten(
                &mut picture,
                &[mark(kind, (50.0, 50.0), (150.0, 150.0))],
                1.0,
            );
            let inside = (50..150).flat_map(|y| (50..150).map(move |x| (x, y)));
            for (x, y) in inside {
                let [r, ..] = at(&picture, x, y);
                let expected = if kind == Kind::Cover { 0 } else { 128 };
                assert!(r.abs_diff(expected) < 12, "{kind:?} {x} {y} {r}");
            }
            // Around it, nothing is different.
            assert_eq!(at(&picture, 49, 60), [0, 0, 0, 255]);
            assert_eq!(at(&picture, 150, 60), [255; 4]);
        }
    }

    #[test]
    fn marks_can_be_on_the_edge() {
        let mut picture = lines(20);
        let marks = [
            mark(Kind::Blur, (-10.0, -10.0), (5.0, 500.0)),
            mark(Kind::Line, (-50.0, 10.0), (50.0, 10.0)),
            mark(Kind::Oval, (500.0, 500.0), (600.0, 600.0)),
            mark(Kind::Pixels, (30.0, 30.0), (40.0, 40.0)),
        ];
        flatten(&mut picture, &marks, 1.0);
        assert_eq!(at(&picture, 11, 10), [255, 0, 0, 255]);
        assert_eq!(at(&picture, 11, 2), [0, 0, 0, 255]);
    }

    #[test]
    fn one_sees_through_markers() {
        let mut picture = lines(20);
        let marks = [mark(Kind::Marker, (0.0, 10.0), (20.0, 10.0))];
        flatten(&mut picture, &marks, 1.0);
        let [r, g, b, a] = at(&picture, 10, 10);
        assert_eq!((r, a), (255, 255));
        assert!(g.abs_diff(153) < 3 && b == g, "{g}");
    }

    #[test]
    fn a_picture_of_one() {
        let mark = mark(Kind::Line, (100.0, 100.0), (120.0, 100.0));
        let shapes = ink::shapes(&mark);
        let small = picture(&shapes, [98.0, 95.0, 24.0, 10.0], 2.0);
        assert_eq!((small.width, small.height), (48, 20));
        assert_eq!(at(&small, 24, 10), [255, 0, 0, 255]);
        assert_eq!(at(&small, 24, 1)[3], 0);
        // However large it is, there is an end to it.
        let large = picture(&shapes, [0.0, 0.0, 1e6, 1.0], 2.0);
        assert!(large.width <= 4096);
    }
}

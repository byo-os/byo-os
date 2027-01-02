//! Blur, and pictures that get smaller.

use glam::{UVec2, Vec2, Vec4, vec2};

use crate::color::Light;
use crate::pixmap::Pixmap;
use crate::region::IRect;

/// How many pixels in a row become one before something is blurred, as one couldn't see them afterwards
pub fn blur_step(blur: f32) -> u32 {
    match blur {
        b if b >= 16.0 => 8,
        b if b >= 8.0 => 4,
        b if b >= 4.0 => 2,
        _ => 1,
    }
}

/// Blur a part of a picture. The result has one pixel for [`blur_step`] of them in each direction. Beyond the edge of the
/// picture, there is the same as at the edge with `goes_on`, and nothing otherwise.
pub fn blur(from: &Pixmap, part: IRect, blur: f32, goes_on: bool) -> Pixmap {
    blur_with(from, part, blur, goes_on, 1)
}

/// Do something with each row, where the first one is `0`, with several threads if there are many pixels.
fn rows<T: Send>(
    all: &mut [T],
    width: usize,
    threads: usize,
    each: impl Fn(usize, &mut [T]) + Sync,
) {
    const LEAST: usize = 1 << 14;
    let width = width.max(1);
    let threads = (all.len() / LEAST).clamp(1, threads.max(1));
    let count = all.len().div_ceil(width).div_ceil(threads).max(1);
    let work = |first: usize, rows: &mut [T]| {
        let rows = rows.chunks_mut(width).enumerate();
        rows.for_each(|(i, row)| each(first + i, row));
    };
    if threads == 1 {
        return work(0, all);
    }
    std::thread::scope(|scope| {
        for (i, rows) in all.chunks_mut(count * width).enumerate() {
            let work = &work;
            scope.spawn(move || work(i * count, rows));
        }
    });
}

/// The same with several threads
pub(crate) fn blur_with(
    from: &Pixmap,
    part: IRect,
    blur: f32,
    goes_on: bool,
    threads: usize,
) -> Pixmap {
    let step = blur_step(blur) as i32;
    let size = UVec2::new(
        (part.width() as u32).div_ceil(step as u32),
        (part.height() as u32).div_ceil(step as u32),
    );
    let (width, height) = (size.x as usize, size.y as usize);
    let sigma = blur / step as f32;
    let soft = Softness::new(sigma);
    let mut small = vec![Vec4::ZERO; width * height];
    rows(&mut small, width, threads, |y, line| {
        shrink(from, part, step, goes_on, y as i32, line);
        soft.soften(line, goes_on);
    });
    let light = Light::get();
    let mut result = Pixmap::new(size);
    if sigma <= 0.05 {
        rows(&mut result.pixels, width, threads, |y, line| {
            let small = small[y * width..].iter();
            line.iter_mut()
                .zip(small)
                .for_each(|(to, c)| *to = light.encode(*c));
        });
        return result;
    }
    // Columns are rows of the picture on its side.
    let mut turned = vec![Vec4::ZERO; small.len()];
    rows(&mut turned, height * TURNED, threads, |x, lines| {
        turn(&small, width, x * TURNED, lines, height, |c| c);
        for line in lines.chunks_exact_mut(height) {
            soft.soften(line, goes_on);
        }
    });
    rows(&mut result.pixels, width * TURNED, threads, |y, lines| {
        turn(&turned, height, y * TURNED, lines, width, |c| {
            light.encode(c)
        });
    });
    result
}

/// As many columns are read at once, as what is next to each other in memory is there at once, too.
const TURNED: usize = 8;

/// Makes rows `to` of the columns of `from`, beginning with the one at `first`. Both have a width.
fn turn<T>(
    from: &[Vec4],
    width: usize,
    first: usize,
    to: &mut [T],
    to_width: usize,
    make: impl Fn(Vec4) -> T,
) {
    let count = to.len() / to_width.max(1);
    for (place, row) in from.chunks_exact(width).enumerate() {
        for (i, color) in row[first..first + count].iter().enumerate() {
            to[i * to_width + place] = make(*color);
        }
    }
}

/// A row of a picture that is smaller, where each pixel is the mean of some
fn shrink(from: &Pixmap, part: IRect, step: i32, goes_on: bool, y: i32, line: &mut [Vec4]) {
    let light = Light::get();
    let all = from.rect();
    if all.is_empty() {
        return;
    }
    let share = 1.0 / (step * step) as f32;
    for in_step in 0..step {
        let y = part.y0 + y * step + in_step;
        if !goes_on && (y < 0 || y >= all.y1) {
            continue;
        }
        let row = from.row(y.clamp(0, all.y1 - 1) as u32);
        for (x, to) in line.iter_mut().enumerate() {
            let start = part.x0 + x as i32 * step;
            for x in start..start + step {
                if goes_on || (x >= 0 && x < all.x1) {
                    *to += light.decode(row[x.clamp(0, all.x1 - 1) as usize]);
                }
            }
        }
    }
    line.iter_mut().for_each(|c| *c *= share);
}

/// How to blur a row of pixels
enum Softness {
    Not,
    /// How much of those around it a pixel gets
    Weights(Vec<f32>),
    /// Three means in a row are nearly the same, and take as long for any blur. This is how many it has on each side.
    Means(f32),
}

impl Softness {
    /// With this standard deviation
    fn new(sigma: f32) -> Self {
        if sigma <= 0.05 {
            return Self::Not;
        }
        if sigma >= 2.0 {
            return Self::Means(((4.0 * sigma * sigma + 1.0).sqrt() - 1.0) / 2.0);
        }
        let reach = (2.5 * sigma).ceil() as i32;
        let weight = |i: i32| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp();
        let sum: f32 = (-reach..=reach).map(weight).sum();
        Self::Weights((-reach..=reach).map(|i| weight(i) / sum).collect())
    }

    fn soften(&self, line: &mut [Vec4], goes_on: bool) {
        match self {
            Self::Not => {}
            Self::Weights(weights) => {
                // With what is beyond both ends, so that nobody has to ask for each pixel
                let reach = weights.len() / 2;
                let ends = match (line.first(), line.last()) {
                    (Some(first), Some(last)) if goes_on => (*first, *last),
                    _ => (Vec4::ZERO, Vec4::ZERO),
                };
                let mut old = Vec::with_capacity(line.len() + 2 * reach);
                old.resize(reach, ends.0);
                old.extend_from_slice(line);
                old.resize(line.len() + 2 * reach, ends.1);
                for (to, old) in line.iter_mut().zip(old.windows(weights.len())) {
                    *to = old.iter().zip(weights).map(|(c, w)| *c * *w).sum();
                }
            }
            Self::Means(radius) => {
                let (whole, rest) = (radius.floor() as i32, radius.fract());
                let share = 1.0 / (2.0 * radius + 1.0);
                // With what is beyond both ends, as above
                let (reach, width) = (whole as usize + 1, line.len());
                let mut old = Vec::with_capacity(width + 2 * reach);
                for _ in 0..3 {
                    let ends = match (line.first(), line.last()) {
                        (Some(first), Some(last)) if goes_on => (*first, *last),
                        _ => (Vec4::ZERO, Vec4::ZERO),
                    };
                    old.clear();
                    old.resize(reach, ends.0);
                    old.extend_from_slice(line);
                    old.resize(width + 2 * reach, ends.1);
                    let mut sum: Vec4 = old[1..2 * reach].iter().sum();
                    let around = old.iter().zip(&old[1..]).zip(&old[2 * reach..]);
                    for (to, ((before, first), next)) in line.iter_mut().zip(around) {
                        *to = (sum + (*before + *next) * rest) * share;
                        sum += *next - *first;
                    }
                }
            }
        }
    }
}

/// Make a picture smaller (or cut something out of it): the first pixel begins at `offset`, and each is the mean of all
/// that it covers, which is `ratio` of them in each direction. `to` says which pixels.
pub fn reduce(from: &Pixmap, offset: Vec2, ratio: f32, result: &mut Pixmap, to: IRect) {
    let light = Light::get();
    let to = to.intersect(&result.rect());
    let all = from.rect();
    let is_exact = (ratio - 1.0).abs() < 1e-4 && offset.fract_gl().abs_diff_eq(Vec2::ZERO, 1e-3);
    if is_exact {
        let by = offset.round().as_ivec2();
        for y in to.y0..to.y1 {
            let row = result.row_mut(y as u32);
            row[to.x0 as usize..to.x1 as usize].fill(0);
            let from_y = y + by.y;
            let (x0, x1) = (to.x0.max(-by.x), to.x1.min(all.x1 - by.x));
            if from_y < 0 || from_y >= all.y1 || x0 >= x1 {
                continue;
            }
            let old = &from.row(from_y as u32)[(x0 + by.x) as usize..(x1 + by.x) as usize];
            row[x0 as usize..x1 as usize].copy_from_slice(old);
        }
        return;
    }
    if ratio < 1.0 {
        return enlarge(from, offset, ratio, result, to);
    }
    // How much of each pixel counts
    let parts = |start: f32, end: f32, most: i32| {
        let first = (start.floor() as i32).clamp(0, most);
        let last = (end.ceil() as i32).clamp(0, most);
        (first..last).map(move |i| {
            let part = (i as f32 + 1.0).min(end) - (i as f32).max(start);
            (i as u32, part.max(0.0))
        })
    };
    let span = |i: i32, offset: f32| {
        let middle = offset + (i as f32 + 0.5) * ratio;
        (middle - ratio / 2.0, middle + ratio / 2.0)
    };
    let columns: Vec<Vec<(u32, f32)>> = (to.x0..to.x1)
        .map(|x| {
            let (start, end) = span(x, offset.x);
            parts(start, end, all.x1).collect()
        })
        .collect();
    let share = 1.0 / (ratio * ratio);
    let mut line = vec![Vec4::ZERO; columns.len()];
    for y in to.y0..to.y1 {
        line.fill(Vec4::ZERO);
        let (start, end) = span(y, offset.y);
        for (row, down) in parts(start, end, all.y1) {
            let row = from.row(row);
            for (sum, column) in line.iter_mut().zip(&columns) {
                for (x, along) in column {
                    *sum += light.decode(row[*x as usize]) * (*along * down);
                }
            }
        }
        let row = &mut result.row_mut(y as u32)[to.x0 as usize..to.x1 as usize];
        for (pixel, sum) in row.iter_mut().zip(&line) {
            *pixel = light.encode(*sum * share);
        }
    }
}

/// The same with a `ratio` below 1: each pixel is the closest one, so they are squares.
fn enlarge(from: &Pixmap, offset: Vec2, ratio: f32, result: &mut Pixmap, to: IRect) {
    let size = from.size();
    let place = |i: i32, offset: f32, size: u32| {
        let at = (offset + (i as f32 + 0.5) * ratio).floor();
        (at >= 0.0 && at < size as f32).then_some(at as usize)
    };
    let columns: Vec<_> = (to.x0..to.x1).map(|x| place(x, offset.x, size.x)).collect();
    let mut last = None;
    let mut line = vec![0; columns.len()];
    for y in to.y0..to.y1 {
        let row = place(y, offset.y, size.y);
        // Most rows are the same as the one above.
        if last != Some(row) {
            last = Some(row);
            let row = row.map(|row| from.row(row as u32));
            for (pixel, x) in line.iter_mut().zip(&columns) {
                *pixel = row.zip(*x).map_or(0, |(row, x)| row[x]);
            }
        }
        result.row_mut(y as u32)[to.x0 as usize..to.x1 as usize].copy_from_slice(&line);
    }
}

/// The same, but colors flow into each other. What is beyond the picture is like its edge.
pub fn enlarge_smoothly(from: &Pixmap, offset: Vec2, ratio: f32, result: &mut Pixmap, to: IRect) {
    let light = Light::get();
    let to = to.intersect(&result.rect());
    let size = from.size();
    if to.is_empty() || size.min_element() == 0 {
        return;
    }
    let place = |i: i32, offset: f32, size: u32| {
        let most = size as f32 - 1.0;
        let at = (offset + (i as f32 + 0.5) * ratio - 0.5).clamp(0.0, most);
        let first = at.floor();
        let next = (first + 1.0).min(most);
        (first as usize, next as usize, at - first)
    };
    let columns: Vec<_> = (to.x0..to.x1).map(|x| place(x, offset.x, size.x)).collect();
    // A row of the picture is needed for several of the result.
    let mut rows: [(usize, Vec<Vec4>); 2] = [(usize::MAX, Vec::new()), (usize::MAX, Vec::new())];
    let wide = |y: usize| -> Vec<Vec4> {
        let row = from.row(y as u32);
        let mix = |(a, b, part): &(usize, usize, f32)| {
            light.decode(row[*a]).lerp(light.decode(row[*b]), *part)
        };
        columns.iter().map(mix).collect()
    };
    for y in to.y0..to.y1 {
        let (first, next, part) = place(y, offset.y, size.y);
        if rows[0].0 != first {
            rows.swap(0, 1);
            if rows[0].0 != first {
                rows[0] = (first, wide(first));
            }
        }
        if rows[1].0 != next {
            rows[1] = (next, wide(next));
        }
        let row = &mut result.row_mut(y as u32)[to.x0 as usize..to.x1 as usize];
        for (pixel, (a, b)) in row.iter_mut().zip(rows[0].1.iter().zip(&rows[1].1)) {
            *pixel = light.encode(a.lerp(*b, part));
        }
    }
}

/// Where a place of something is in a blurred picture of it
pub(crate) fn in_blurred(at: Vec2, size: Vec2, image: &Pixmap) -> Vec2 {
    at / size.max(Vec2::splat(1e-6)) * vec2(image.size().x as f32, image.size().y as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::decode;

    fn square() -> Pixmap {
        let mut image = Pixmap::new(UVec2::splat(128));
        for y in 40..88 {
            image.row_mut(y)[40..88].fill(0xffff_ffff);
        }
        image
    }

    #[test]
    fn larger_pictures_have_colors_in_between() {
        let image = Pixmap::from_pixels(UVec2::new(2, 1), vec![0xff00_0000, 0xffff_ffff]);
        let mut large = Pixmap::new(UVec2::new(8, 2));
        let all = large.rect();
        enlarge_smoothly(&image, Vec2::ZERO, 0.25, &mut large, all);
        let row = large.row(0);
        assert_eq!((row[0], row[7]), (0xff00_0000, 0xffff_ffff));
        assert!(row.windows(2).all(|w| w[0] <= w[1]) && row[3] != row[4]);
        assert_eq!(row, large.row(1));
        // A part of it is the same.
        let mut part = Pixmap::new(large.size());
        enlarge_smoothly(&image, Vec2::ZERO, 0.25, &mut part, IRect::new(3, 1, 6, 2));
        assert_eq!(part.row(1)[3..6], large.row(1)[3..6]);
    }

    #[test]
    fn blur_keeps_how_much_there_is() {
        let image = square();
        let light = |image: &Pixmap| -> f32 { image.pixels.iter().map(|p| decode(*p).w).sum() };
        for sigma in [0.5, 1.5, 3.0, 5.0, 12.0] {
            let blurred = blur(&image, image.rect(), sigma, false);
            let step = blur_step(sigma) as f32;
            let all = light(&blurred) * step * step / (48.0 * 48.0);
            assert!((all - 1.0).abs() < 0.03, "{sigma}: {all}");
            let edge = (40.0 / step) as i32;
            let middle = blurred.size().y as i32 / 2;
            let edge = decode(blurred.get(edge, middle).unwrap()).w;
            assert!((edge - 0.5).abs() < 0.41, "{sigma}: {edge}");
        }
    }

    #[test]
    fn what_goes_on_has_no_dark_edge() {
        let image = Pixmap::from_pixels(UVec2::splat(32), vec![0xff80_8080; 1024]);
        let blurred = blur(&image, IRect::new(-20, -20, 44, 44), 6.0, true);
        assert!(blurred.pixels.iter().all(|p| *p == 0xff80_8080));
    }

    #[test]
    fn smaller_pictures_are_means() {
        let image = square();
        let mut half = Pixmap::new(UVec2::splat(32));
        let all = half.rect();
        reduce(&image, Vec2::ZERO, 4.0, &mut half, all);
        assert_eq!(half.get(10, 10), Some(0xffff_ffff));
        assert_eq!(half.get(9, 10), Some(0));
        let mut cut = Pixmap::new(UVec2::splat(4));
        reduce(
            &image,
            vec2(38.0, 38.0),
            1.0,
            &mut cut,
            IRect::new(0, 0, 4, 4),
        );
        assert_eq!((cut.get(1, 2), cut.get(2, 2)), (Some(0), Some(0xffff_ffff)));
        // A pixel that covers two halves
        reduce(
            &image,
            vec2(39.0, 50.0),
            2.0,
            &mut cut,
            IRect::new(0, 0, 4, 4),
        );
        let mixed = decode(cut.get(0, 0).unwrap());
        assert!((mixed.w - 0.5).abs() < 0.01 && (mixed.x - 0.5).abs() < 0.01);
    }
}

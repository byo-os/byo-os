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
    let step = blur_step(blur) as i32;
    let size = UVec2::new(
        (part.width() as u32).div_ceil(step as u32),
        (part.height() as u32).div_ceil(step as u32),
    );
    let mut small = small(from, part, step, size, goes_on);
    let sigma = blur / step as f32;
    if sigma > 0.05 {
        let (width, height) = (size.x as usize, size.y as usize);
        let mut row = Vec::new();
        for line in small.chunks_exact_mut(width.max(1)) {
            soften(line, sigma, goes_on, &mut row);
        }
        // Columns are rows of the picture on its side.
        let mut turned = vec![Vec4::ZERO; small.len()];
        for y in 0..height {
            for x in 0..width {
                turned[x * height + y] = small[y * width + x];
            }
        }
        for line in turned.chunks_exact_mut(height.max(1)) {
            soften(line, sigma, goes_on, &mut row);
        }
        for y in 0..height {
            for x in 0..width {
                small[y * width + x] = turned[x * height + y];
            }
        }
    }
    let light = Light::get();
    let pixels = small.into_iter().map(|c| light.encode(c)).collect();
    Pixmap::from_pixels(size, pixels)
}

fn small(from: &Pixmap, part: IRect, step: i32, size: UVec2, goes_on: bool) -> Vec<Vec4> {
    let light = Light::get();
    let all = from.rect();
    let share = 1.0 / (step * step) as f32;
    let mut small = vec![Vec4::ZERO; size.x as usize * size.y as usize];
    if all.is_empty() || size.x == 0 {
        return small;
    }
    for (y, line) in small.chunks_exact_mut(size.x as usize).enumerate() {
        for in_step in 0..step {
            let y = part.y0 + y as i32 * step + in_step;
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
    small
}

/// Blur a row of pixels with this standard deviation.
fn soften(line: &mut [Vec4], sigma: f32, goes_on: bool, old: &mut Vec<Vec4>) {
    if sigma < 2.0 {
        let reach = (2.5 * sigma).ceil() as i32;
        let weight = |i: i32| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp();
        let sum: f32 = (-reach..=reach).map(weight).sum();
        let weights: Vec<f32> = (-reach..=reach).map(|i| weight(i) / sum).collect();
        old.clear();
        old.extend_from_slice(line);
        for (x, to) in line.iter_mut().enumerate() {
            let pixels = weights.iter().zip(-reach..);
            *to = pixels
                .map(|(w, i)| at(old, x as i32 + i, goes_on) * *w)
                .sum();
        }
        return;
    }
    // Three means in a row are nearly the same, and take as long for any blur.
    let radius = ((4.0 * sigma * sigma + 1.0).sqrt() - 1.0) / 2.0;
    let (whole, rest) = (radius.floor() as i32, radius.fract());
    let share = 1.0 / (2.0 * radius + 1.0);
    for _ in 0..3 {
        old.clear();
        old.extend_from_slice(line);
        let mut sum: Vec4 = (-whole..=whole).map(|i| at(old, i, goes_on)).sum();
        for (x, to) in line.iter_mut().enumerate() {
            let x = x as i32;
            let ends = at(old, x - whole - 1, goes_on) + at(old, x + whole + 1, goes_on);
            *to = (sum + ends * rest) * share;
            sum += at(old, x + whole + 1, goes_on) - at(old, x - whole, goes_on);
        }
    }
}

#[inline(always)]
fn at(line: &[Vec4], x: i32, goes_on: bool) -> Vec4 {
    let last = line.len() as i32 - 1;
    if !goes_on && (x < 0 || x > last) {
        return Vec4::ZERO;
    }
    line[x.clamp(0, last) as usize]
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
    // How much of each pixel counts
    let parts = |start: f32, end: f32, most: i32| {
        let first = (start.floor() as i32).clamp(0, most);
        let last = (end.ceil() as i32).clamp(0, most);
        (first..last).map(move |i| {
            let part = (i as f32 + 1.0).min(end) - (i as f32).max(start);
            (i as u32, part.max(0.0))
        })
    };
    // With less than one, the closest one counts as a whole.
    let wide = ratio.max(1.0);
    let span = |i: i32, offset: f32| {
        let middle = offset + (i as f32 + 0.5) * ratio;
        match ratio < 1.0 {
            true => (middle.floor(), middle.floor() + 1.0),
            false => (middle - wide / 2.0, middle + wide / 2.0),
        }
    };
    let columns: Vec<Vec<(u32, f32)>> = (to.x0..to.x1)
        .map(|x| {
            let (start, end) = span(x, offset.x);
            parts(start, end, all.x1).collect()
        })
        .collect();
    let share = 1.0 / (wide * wide);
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

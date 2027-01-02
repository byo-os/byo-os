//! Small pictures that are moved around, such as emoji. Their colors are multiplied with their alpha.

use tiny_skia::{Pixmap, PixmapPaint, Transform};

use crate::draw::{Color, Sheet, rows};

/// Makes it smaller without losing anything. It is never made larger.
pub fn sized(from: &Pixmap, high: f32) -> Pixmap {
    let (w, h) = (from.width(), from.height());
    let high = (high.round() as u32).clamp(1, h);
    let wide = ((w * high) as f32 / h as f32).round().max(1.0) as u32;
    let Some(mut to) = Pixmap::new(wide, high).filter(|_| high < h) else {
        return from.clone();
    };
    let (step_x, step_y) = (w as f32 / wide as f32, h as f32 / high as f32);
    let data = from.data();
    // How much of each pixel is in a range
    let parts = |from: f32, to: f32, end: u32| {
        let all = from as u32..(to.ceil() as u32).min(end);
        all.map(move |i| (i, (to.min(i as f32 + 1.0) - from.max(i as f32)).max(0.0)))
    };
    rows(to.data_mut(), wide as usize * 4, |y, row| {
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (mut sum, mut all) = ([0.0; 4], 0.0);
            let (left, top) = (x as f32 * step_x, y as f32 * step_y);
            for (py, a) in parts(top, top + step_y, h) {
                for (px, b) in parts(left, left + step_x, w) {
                    let p = &data[((py * w + px) * 4) as usize..][..4];
                    sum = [0, 1, 2, 3].map(|i| sum[i] + f32::from(p[i]) * a * b);
                    all += a * b;
                }
            }
            *pixel = sum.map(|c| (c / all.max(1e-6)).round() as u8);
        }
    });
    to
}

/// Changes its colors. The function gets them as they look.
pub fn change(map: &mut Pixmap, f: impl Fn(Color) -> Color + Sync) {
    let wide = map.width() as usize * 4;
    rows(map.data_mut(), wide, |_, row| {
        for pixel in row.as_chunks_mut::<4>().0 {
            let alpha = f32::from(pixel[3]);
            if alpha > 0.0 {
                let color = f([0, 1, 2].map(|i| f32::from(pixel[i]) / alpha));
                let color = color.map(|c| (c.clamp(0.0, 1.0) * alpha).round() as u8);
                pixel[..3].copy_from_slice(&color);
            }
        }
    });
}

/// Turns all colors around the gray ones, by parts of a whole turn
pub fn turned(color: Color, by: f32) -> Color {
    let (sin, cos) = (by * std::f32::consts::TAU).sin_cos();
    let middle = (color[0] + color[1] + color[2]) / 3.0 * (1.0 - cos);
    let root = sin / 3.0_f32.sqrt();
    [0, 1, 2].map(|i| middle + color[i] * cos + (color[(i + 1) % 3] - color[(i + 2) % 3]) * root)
}

/// Puts it on a sheet, where its middle is at 0 and it is 1 high
pub fn place(sheet: &mut Sheet, map: &Pixmap, to: Transform) {
    let (w, h) = (map.width() as f32, map.height() as f32);
    let to = to
        .pre_scale(1.0 / h, 1.0 / h)
        .pre_translate(-w / 2.0, -h / 2.0);
    let paint = PixmapPaint {
        quality: tiny_skia::FilterQuality::Bilinear,
        ..PixmapPaint::default()
    };
    sheet.map.draw_pixmap(0, 0, map.as_ref(), &paint, to, None);
}

/// Puts it on a sheet with its middle somewhere, bent: the function says for a part of its width and height which one is there.
pub fn bent(
    sheet: &mut Sheet,
    map: &Pixmap,
    (x, y): (f32, f32),
    f: impl Fn(f32, f32) -> (f32, f32),
) {
    let (w, h) = (map.width() as i32, map.height() as i32);
    // It can be a bit larger than it was.
    let more = h / 6 + 1;
    let (left, top) = ((x - w as f32 / 2.0) as i32, (y - h as f32 / 2.0) as i32);
    let (wide, high) = (sheet.map.width() as i32, sheet.map.height() as i32);
    let data = map.data();
    let get = |x: i32, y: i32| match (0..w).contains(&x) && (0..h).contains(&y) {
        true => {
            let p = &data[((y * w + x) * 4) as usize..][..4];
            [0, 1, 2, 3].map(|i| f32::from(p[i]))
        }
        false => [0.0; 4],
    };
    for py in (top - more).max(0)..(top + h + more).min(high) {
        for px in (left - more).max(0)..(left + w + more).min(wide) {
            let u = (px - left) as f32 / w as f32;
            let v = (py - top) as f32 / h as f32;
            let (u, v) = f(u, v);
            let (sx, sy) = (u * w as f32, v * h as f32);
            let (fx, fy) = (sx.floor(), sy.floor());
            let (ix, iy, a, b) = (fx as i32, fy as i32, sx - fx, sy - fy);
            let four = [
                (get(ix, iy), (1.0 - a) * (1.0 - b)),
                (get(ix + 1, iy), a * (1.0 - b)),
                (get(ix, iy + 1), (1.0 - a) * b),
                (get(ix + 1, iy + 1), a * b),
            ];
            let of = |i: usize| four.iter().map(|(p, share)| p[i] * share).sum::<f32>();
            let keep = 1.0 - of(3) / 255.0;
            if keep < 1.0 {
                let to = &mut sheet.map.data_mut()[((py * wide + px) * 4) as usize..][..3];
                for (i, c) in to.iter_mut().enumerate() {
                    *c = (f32::from(*c) * keep + of(i)).min(255.0) as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smaller_and_bent() {
        let mut map = Pixmap::new(20, 40).unwrap();
        map.data_mut()
            .as_chunks_mut::<4>()
            .0
            .fill([100, 50, 0, 200]);
        let small = sized(&map, 10.0);
        assert_eq!((small.width(), small.height()), (5, 10));
        assert!(
            small
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [100, 50, 0, 200])
        );
        assert_eq!(sized(&map, 90.0), map);
        change(&mut map, |c| turned(c, 1.0));
        assert_eq!(map.data()[..4], [100, 50, 0, 200]);
        let mut sheet = Sheet::new(30, 30);
        bent(&mut sheet, &small, (15.0, 15.0), |u, v| (u, v));
        assert_eq!(sheet.map.data()[(15 * 30 + 15) * 4], 100);
        bent(&mut sheet, &small, (-90.0, 15.0), |u, v| (u, v));
    }
}

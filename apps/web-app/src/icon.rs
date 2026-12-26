//! Icons of websites, in the shape that ours have: a square with round corners, and some space around it.

use byo_kit::icons::{Picture, decode};

/// How large they are in the end
pub const SIZE: u32 = 512;
/// How large the square is in that, and how round
const INSIDE: u32 = 412;
const RADIUS: f32 = 92.0;
/// Those that are smaller than this look bad on their own.
const SMALL: u32 = 96;

/// How much of a pixel is inside of the square, from 0 to 1
fn inside(x: u32, y: u32) -> f32 {
    let half = INSIDE as f32 / 2.0 - RADIUS;
    let from_center = |at: u32| ((at as f32 + 0.5 - SIZE as f32 / 2.0).abs() - half).max(0.0);
    (RADIUS - from_center(x).hypot(from_center(y)) + 0.5).clamp(0.0, 1.0)
}

/// The color at a place between pixels, multiplied with its alpha
fn sample(picture: &Picture, x: f32, y: f32) -> [f32; 4] {
    let at = |x: f32, y: f32| {
        let side = |at: f32, size: u32| (at.max(0.0) as u32).min(size - 1) as usize;
        let start = (side(y, picture.height) * picture.width as usize + side(x, picture.width)) * 4;
        let pixel = &picture.rgba[start..start + 4];
        let alpha = f32::from(pixel[3]) / 255.0;
        [
            f32::from(pixel[0]) * alpha,
            f32::from(pixel[1]) * alpha,
            f32::from(pixel[2]) * alpha,
            alpha,
        ]
    };
    let (x, y) = (x - 0.5, y - 0.5);
    let (left, top) = (x.floor(), y.floor());
    let mix = |a: [f32; 4], b: [f32; 4], part: f32| -> [f32; 4] {
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * part)
    };
    let above = mix(at(left, top), at(left + 1.0, top), x - left);
    let below = mix(at(left, top + 1.0), at(left + 1.0, top + 1.0), x - left);
    mix(above, below, y - top)
}

/// Draw `picture` into the middle, `side` pixels large, on a square of that color if there is one.
fn compose(picture: &Picture, side: u32, plate: Option<u32>) -> Picture {
    let scale = picture.width.max(picture.height) as f32 / side as f32;
    let left = (SIZE as f32 - picture.width as f32 / scale) / 2.0;
    let top = (SIZE as f32 - picture.height as f32 / scale) / 2.0;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let at = |at: u32, start: f32| (at as f32 + 0.5 - start) * scale;
            let (from_x, from_y) = (at(x, left), at(y, top));
            let is_there = (0.0..picture.width as f32).contains(&from_x)
                && (0.0..picture.height as f32).contains(&from_y);
            let mut pixel = match is_there {
                true => sample(picture, from_x, from_y),
                false => [0.0; 4],
            };
            if let Some(color) = plate {
                let (rest, shape) = (1.0 - pixel[3], inside(x, y));
                for (i, part) in pixel.iter_mut().enumerate() {
                    let below = match i {
                        3 => 1.0,
                        _ => (color >> (16 - 8 * i) & 0xff) as f32,
                    };
                    *part = (*part + below * rest) * shape;
                }
            }
            let alpha = pixel[3];
            let straight = |part: f32| match alpha > 0.0 {
                true => (part / alpha).round().clamp(0.0, 255.0) as u8,
                false => 0,
            };
            rgba.extend([straight(pixel[0]), straight(pixel[1]), straight(pixel[2])]);
            rgba.push((alpha * 255.0).round() as u8);
        }
    }
    Picture {
        width: SIZE,
        height: SIZE,
        rgba,
    }
}

/// A PNG file of an icon in a file of any kind. `None` if it can't be read.
pub fn draw(data: &[u8], is_maskable: bool, background: Option<u32>) -> Option<Vec<u8>> {
    let picture = decode(data, if is_maskable { INSIDE } else { SIZE })?;
    if picture.width == 0 || picture.height == 0 {
        return None;
    }
    let size = picture.width.max(picture.height);
    let white = Some(background.unwrap_or(0xff_ffff));
    let drawn = match () {
        // It fills our square, whatever it has at its corners.
        () if is_maskable => compose(&picture, INSIDE, white),
        // Not much larger than it is, as it would be blurred
        () if size < SMALL => compose(&picture, size * 4, white),
        () => compose(&picture, SIZE * 7 / 8, None),
    };
    drawn.to_png()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(size: u32, color: [u8; 4]) -> Vec<u8> {
        let rgba = color.repeat((size * size) as usize);
        let picture = Picture {
            width: size,
            height: size,
            rgba,
        };
        picture.to_png().unwrap()
    }

    fn pixel(png: &[u8], x: u32, y: u32) -> [u8; 4] {
        let picture = decode(png, SIZE).unwrap();
        assert_eq!((picture.width, picture.height), (SIZE, SIZE));
        let at = ((y * SIZE + x) * 4) as usize;
        picture.rgba[at..at + 4].try_into().unwrap()
    }

    #[test]
    fn they_get_our_shape() {
        let red = [255, 0, 0, 255];
        let middle = SIZE / 2;
        let edge = (SIZE - INSIDE) / 2;
        let cut = draw(&file(192, red), true, None).unwrap();
        assert_eq!(pixel(&cut, middle, middle), red);
        assert_eq!(pixel(&cut, middle, edge + 2), red);
        // The corners are round, and there is space around it.
        assert_eq!(pixel(&cut, edge + 2, edge + 2)[3], 0);
        assert_eq!(pixel(&cut, middle, edge - 3)[3], 0);

        // One that has a shape of its own keeps it.
        let own = draw(&file(256, red), false, None).unwrap();
        assert_eq!(pixel(&own, SIZE / 16 + 3, SIZE / 16 + 3), red);
        // A small one is on a square.
        let small = draw(&file(16, red), false, Some(0x00_00ff)).unwrap();
        assert_eq!(pixel(&small, middle, middle), red);
        assert_eq!(pixel(&small, middle, edge + 5), [0, 0, 255, 255]);
        assert_eq!(draw(b"nothing", false, None), None);
    }
}

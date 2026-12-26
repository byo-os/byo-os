//! Photos of people, which are square, and not larger than anyone needs.

use byo_kit::icons::{self, Picture};
use image::ExtendedColorType;
use image::codecs::jpeg::JpegEncoder;

/// How wide those are that we put into files. Everyone who synchronizes them has to copy them.
const KEPT: u32 = 512;

/// The middle of a picture, at most this wide
pub fn square(data: &[u8], size: u32) -> Option<Picture> {
    // The longer side is what it is made smaller by, so there has to be enough left of the other.
    let picture = icons::decode(data, size.saturating_mul(3))?;
    let (width, height) = (picture.width, picture.height);
    let side = width.min(height);
    if side == 0 {
        return None;
    }
    let (left, top) = ((width - side) / 2, (height - side) / 2);
    let mut rgba = Vec::with_capacity(side as usize * side as usize * 4);
    for y in top..top + side {
        let start = (y as usize * width as usize + left as usize) * 4;
        rgba.extend_from_slice(picture.rgba.get(start..start + side as usize * 4)?);
    }
    let square = Picture {
        width: side,
        height: side,
        rgba,
    };
    Some(square.shrink(size))
}

/// A picture that someone has chosen, as a JPEG, which is what other programs know
pub fn to_keep(data: &[u8]) -> Option<Vec<u8>> {
    let picture = square(data, KEPT)?;
    let on_white = |c: u8, a: u8| {
        let a = u32::from(a);
        ((u32::from(c) * a + 255 * (255 - a)) / 255) as u8
    };
    let pixels = picture.rgba.chunks_exact(4);
    let rgb: Vec<u8> = pixels
        .flat_map(|p| [p[0], p[1], p[2]].map(|c| on_white(c, p[3])))
        .collect();
    let mut out = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut out, 85);
    encoder
        .encode(&rgb, picture.width, picture.height, ExtendedColorType::Rgb8)
        .ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_middle_of_a_photo() {
        // Red, with a blue square in the middle, twice as wide as it is high
        let pixel = |i: usize| match (50..150).contains(&(i % 200)) {
            true => [0, 0, 255, 255],
            false => [255, 0, 0, 255],
        };
        let wide = Picture {
            width: 200,
            height: 100,
            rgba: (0..200 * 100).flat_map(pixel).collect(),
        };
        let data = wide.to_png().unwrap();
        let kept = to_keep(&data).unwrap();
        assert!(kept.starts_with(&[0xff, 0xd8]));
        let small = square(&kept, 32).unwrap();
        assert_eq!((small.width, small.height), (32, 32));
        let blue = small
            .rgba
            .chunks_exact(4)
            .filter(|p| p[2] > 200 && p[0] < 60);
        assert_eq!(blue.count(), 32 * 32);
        assert!(to_keep(b"not a picture").is_none());
    }
}

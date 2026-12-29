//! Parts of a picture as they are, for text and everything flat: a list of colors, or how each pixel is different from what is
//! next to it. What this makes is then compressed together with everything else in the frame.
//!
//! The highest byte of a pixel is how transparent it is: 0 is opaque, so that most pictures have nothing there. It is sent apart
//! from the colors, and only if there is something.

use std::borrow::Cow;

use crate::bytes::{Broken, Put, Reader};

pub const SOLID: u8 = 0;
pub const PALETTE: u8 = 2;
pub const PREDICTED: u8 = 3;

/// Added to any of these if the transparency comes after the colors
pub const ALPHA: u8 = 0x80;

const COLOR: u32 = 0x00ff_ffff;

/// Up to 256 colors, in the order in which they appear, and which one each pixel has
struct Palette {
    colors: Vec<u32>,
    indices: Vec<u8>,
}

/// Places for finding a color. It is a power of two, and at least twice as much as there are colors.
const PLACES: usize = 1024;

impl Palette {
    fn of(pixels: &[u32]) -> Option<Self> {
        let mut places = [u16::MAX; PLACES];
        let mut colors: Vec<u32> = Vec::new();
        let mut indices = Vec::with_capacity(pixels.len());
        // Most pixels are like the one before.
        let mut last = (u32::MAX, 0);
        for color in pixels {
            if *color != last.0 {
                let mut place = (color.wrapping_mul(0x9e37_79b1) >> 22) as usize;
                let index = loop {
                    match places[place] {
                        u16::MAX if colors.len() == 256 => return None,
                        u16::MAX => {
                            places[place] = colors.len() as u16;
                            colors.push(*color);
                            break colors.len() - 1;
                        }
                        index if colors[usize::from(index)] == *color => break index.into(),
                        _ => place = (place + 1) % PLACES,
                    }
                };
                last = (*color, index as u8);
            }
            indices.push(last.1);
        }
        Some(Self { colors, indices })
    }

    fn bits(count: usize) -> usize {
        match count {
            0..=2 => 1,
            3..=4 => 2,
            5..=16 => 4,
            _ => 8,
        }
    }

    fn write(&self, width: usize, out: &mut Vec<u8>) {
        out.put_u8((self.colors.len() - 1) as u8);
        for color in &self.colors {
            put_color(*color, out);
        }
        let bits = Self::bits(self.colors.len());
        for row in self.indices.chunks(width) {
            for part in row.chunks(8 / bits) {
                let add = |byte: u8, (i, index): (usize, &u8)| byte | index << (i * bits);
                out.put_u8(part.iter().enumerate().fold(0, add));
            }
        }
    }

    fn read(reader: &mut Reader, width: usize, height: usize) -> Result<Vec<u32>, Broken> {
        let count = usize::from(reader.u8()?) + 1;
        let colors: Result<Vec<u32>, _> = (0..count).map(|_| color(reader)).collect();
        let colors = colors?;
        let bits = Self::bits(count);
        let mask = (255_u16 >> (8 - bits)) as u8;
        let mut pixels = Vec::with_capacity(width * height);
        for _ in 0..height {
            let row = reader.take((width * bits).div_ceil(8))?;
            for x in 0..width {
                let index = row[x * bits / 8] >> (x * bits % 8) & mask;
                let color = colors.get(usize::from(index));
                pixels.push(*color.ok_or(Broken("there is no such color"))?);
            }
        }
        Ok(pixels)
    }
}

fn put_color(color: u32, out: &mut Vec<u8>) {
    out.put(&color.to_le_bytes()[..3]);
}

fn color(reader: &mut Reader) -> Result<u32, Broken> {
    let [b, g, r] = [reader.u8()?, reader.u8()?, reader.u8()?];
    Ok(u32::from_le_bytes([b, g, r, 0]))
}

/// Whether it is like a photo: many colors, that change from one pixel to the next
pub fn is_natural(pixels: &[u32], width: usize) -> bool {
    if pixels.len() < 64 {
        return false;
    }
    let changes = pixels
        .chunks(width)
        .flat_map(|row| row.windows(2))
        .filter(|pair| pair[0] != pair[1])
        .count();
    changes * 2 > pixels.len() && Palette::of(pixels).is_none_or(|p| p.colors.len() > 64)
}

/// What the pixel should be, from those at the left, above and in the corner between them: LOCO-I
fn guess(left: u8, above: u8, corner: u8) -> u8 {
    let (low, high) = (left.min(above), left.max(above));
    if corner >= high {
        low
    } else if corner <= low {
        high
    } else {
        // It is between the two then.
        (i16::from(left) + i16::from(above) - i16::from(corner)) as u8
    }
}

fn guess_at(plane: &[u8], width: usize, at: usize) -> u8 {
    match (at % width, at / width) {
        (0, 0) => 0,
        (_, 0) => plane[at - 1],
        (0, _) => plane[at - width],
        _ => guess(plane[at - 1], plane[at - width], plane[at - width - 1]),
    }
}

fn put_plane(plane: &[u8], width: usize, out: &mut Vec<u8>) {
    out.extend((0..plane.len()).map(|i| plane[i].wrapping_sub(guess_at(plane, width, i))));
}

fn get_plane(reader: &mut Reader, width: usize, count: usize) -> Result<Vec<u8>, Broken> {
    let rest = reader.take(count)?;
    let mut plane: Vec<u8> = Vec::with_capacity(count);
    for (i, more) in rest.iter().enumerate() {
        let guess = guess_at(&plane, width, i);
        plane.push(guess.wrapping_add(*more));
    }
    Ok(plane)
}

pub fn has_alpha(pixels: &[u32]) -> bool {
    pixels.iter().any(|p| *p > COLOR)
}

/// Without transparency
pub fn colors(pixels: &[u32]) -> Cow<'_, [u32]> {
    match has_alpha(pixels) {
        true => pixels.iter().map(|p| cleaned(*p)).collect(),
        false => pixels.into(),
    }
}

/// Only how transparent they are: one number for all, or one for each
pub fn write_alpha(pixels: &[u32], width: usize, out: &mut Vec<u8>) {
    let plane: Vec<u8> = pixels.iter().map(|p| (p >> 24) as u8).collect();
    let first = plane.first().copied().unwrap_or(0);
    if plane.iter().all(|a| *a == first) {
        out.put(&[0, first]);
    } else {
        out.put_u8(1);
        put_plane(&plane, width, out);
    }
}

/// Add it to colors that were read before.
pub fn read_alpha(reader: &mut Reader, width: usize, pixels: &mut [u32]) -> Result<(), Broken> {
    let plane = match reader.u8()? {
        0 => vec![reader.u8()?; pixels.len()],
        1 => get_plane(reader, width, pixels.len())?,
        _ => return Err(Broken("there is no such transparency")),
    };
    for (pixel, alpha) in pixels.iter_mut().zip(plane) {
        *pixel = cleaned(*pixel) | u32::from(alpha) << 24;
    }
    Ok(())
}

/// Green, and how much red and blue are different from it
fn planes(pixels: &[u32]) -> [Vec<u8>; 3] {
    let plane = |f: fn([u8; 4]) -> u8| pixels.iter().map(|p| f(p.to_le_bytes())).collect();
    [
        plane(|[_, g, _, _]| g),
        plane(|[_, g, r, _]| r.wrapping_sub(g)),
        plane(|[b, g, _, _]| b.wrapping_sub(g)),
    ]
}

/// Write what kind it is, and then that.
pub fn write(pixels: &[u32], width: usize, out: &mut Vec<u8>) {
    let start = out.len();
    write_colors(&colors(pixels), width, out);
    if has_alpha(pixels) {
        out[start] |= ALPHA;
        write_alpha(pixels, width, out);
    }
}

fn write_colors(pixels: &[u32], width: usize, out: &mut Vec<u8>) {
    match Palette::of(pixels) {
        Some(palette) if palette.colors.len() == 1 => {
            out.put_u8(SOLID);
            put_color(palette.colors[0], out);
        }
        // With many colors, a small part is shorter without a list of them.
        Some(palette) if palette.colors.len() * 3 < pixels.len() * 2 => {
            out.put_u8(PALETTE);
            palette.write(width, out);
        }
        _ => {
            out.put_u8(PREDICTED);
            for plane in planes(pixels) {
                put_plane(&plane, width, out);
            }
        }
    }
}

pub fn read(
    kind: u8,
    reader: &mut Reader,
    width: usize,
    height: usize,
) -> Result<Vec<u32>, Broken> {
    let mut pixels = read_colors(kind & !ALPHA, reader, width, height)?;
    if kind & ALPHA != 0 {
        read_alpha(reader, width, &mut pixels)?;
    }
    Ok(pixels)
}

fn read_colors(
    kind: u8,
    reader: &mut Reader,
    width: usize,
    height: usize,
) -> Result<Vec<u32>, Broken> {
    let count = width * height;
    match kind {
        SOLID => Ok(vec![color(reader)?; count]),
        PALETTE => Palette::read(reader, width, height),
        PREDICTED => {
            let mut plane = || get_plane(reader, width, count);
            let (green, red, blue) = (plane()?, plane()?, plane()?);
            let pixels = green.iter().zip(&red).zip(&blue).map(|((g, r), b)| {
                let all = [b.wrapping_add(*g), *g, r.wrapping_add(*g), 0];
                u32::from_le_bytes(all)
            });
            Ok(pixels.collect())
        }
        _ => Err(Broken("there is no such kind of tile")),
    }
}

/// What each pixel is before anything is drawn: transparent, or else black
pub fn nothing(has_alpha: bool) -> u32 {
    if has_alpha { !COLOR } else { 0 }
}

/// Without what isn't a color, so that it is opaque
pub fn cleaned(pixel: u32) -> u32 {
    pixel & COLOR
}

#[cfg(test)]
mod tests {
    use super::*;

    fn there_and_back(pixels: &[u32], width: usize) -> (u8, usize) {
        let mut data = Vec::new();
        write(pixels, width, &mut data);
        let mut reader = Reader::new(&data);
        let kind = reader.u8().unwrap();
        let back = read(kind, &mut reader, width, pixels.len() / width).unwrap();
        assert!(back == pixels && reader.is_empty());
        (kind, data.len())
    }

    #[test]
    fn each_kind() {
        assert_eq!(there_and_back(&[0x123456; 64], 8), (SOLID, 4));
        let two: Vec<u32> = (0..15).map(|i| (i % 2) * 0xffffff).collect();
        // Rows start with a new byte.
        assert_eq!(there_and_back(&two, 5), (PALETTE, 1 + 1 + 6 + 3));
        for colors in [3, 4, 5, 16, 17, 256] {
            let many: Vec<u32> = (0..4096).map(|i| i * 7 % colors * 1000).collect();
            assert_eq!(there_and_back(&many, 64).0, PALETTE);
        }
        let all: Vec<u32> = (0..4096_u32)
            .map(|i| i.wrapping_mul(0x9e37_79b1) & COLOR)
            .collect();
        assert_eq!(there_and_back(&all, 64), (PREDICTED, 1 + 3 * 4096));
        assert_eq!(there_and_back(&all[..7], 7).0, PREDICTED);
    }

    #[test]
    fn transparency() {
        // A shadow at the side of something with text
        let shadow = |i: u32| {
            if i % 16 < 8 {
                (255 - i % 16 * 9) << 24
            } else {
                i % 3 * 99
            }
        };
        let pixels: Vec<u32> = (0..256).map(shadow).collect();
        assert_eq!(there_and_back(&pixels, 16).0, PALETTE | ALPHA);
        // Half of it everywhere
        assert_eq!(
            there_and_back(&[0x8012_3456; 64], 8),
            (SOLID | ALPHA, 4 + 2)
        );
        assert!(!has_alpha(&colors(&pixels)));
        let read = |data: &[u8]| read(SOLID | ALPHA, &mut Reader::new(data), 2, 1);
        assert!(read(&[1, 2, 3, 0, 9]).is_ok());
        assert!(read(&[1, 2, 3, 2, 9]).is_err() && read(&[1, 2, 3, 1, 9]).is_err());
    }

    #[test]
    fn slopes_are_easy_to_guess() {
        let pixels: Vec<u32> = (0..4096_u32)
            .map(|i| (i % 64 + i / 64) * 0x010101)
            .collect();
        let mut data = Vec::new();
        for plane in planes(&pixels) {
            data.extend((0..4096).map(|i| plane[i].wrapping_sub(guess_at(&plane, 64, i))));
        }
        assert!(data.iter().all(|b| *b <= 1));
    }

    #[test]
    fn photos_and_text() {
        let noise: Vec<u32> = (0..4096_u32)
            .map(|i| i.wrapping_mul(i).wrapping_mul(0x9e37_79b1) & COLOR)
            .collect();
        assert!(is_natural(&noise, 64));
        let text: Vec<u32> = (0..4096_u32)
            .map(|i| {
                if i % 9 < 2 {
                    i % 5 * 0x202020
                } else {
                    0xffffff
                }
            })
            .collect();
        assert!(!is_natural(&text, 64));
    }

    #[test]
    fn colors_that_are_not_there() {
        // Three colors, and an index of 3
        let data = [2, 0, 0, 0, 1, 1, 1, 2, 2, 2, 0b11];
        let read = |data: &[u8]| read(PALETTE, &mut Reader::new(data), 1, 1);
        assert!(read(&data).is_err());
        assert!(read(&data[..5]).is_err());
    }
}

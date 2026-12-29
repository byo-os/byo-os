//! Photos and videos, with small differences that one hardly sees: like JPEG, but without tables, and with whole numbers only, so
//! that both sides get exactly the same.

use std::sync::LazyLock;

use crate::bytes::{Broken, Put, Reader};
use crate::exact;

/// How coarse it can be. The lowest is hardly different from the original.
pub const FINEST: u8 = 1;
pub const COARSEST: u8 = 40;

/// Cosines times 4096, which is `sqrt(1/4) * 8192`. The first row is for the average.
const WAVES: [[i32; 8]; 8] = [
    [2896, 2896, 2896, 2896, 2896, 2896, 2896, 2896],
    [4017, 3406, 2276, 799, -799, -2276, -3406, -4017],
    [3784, 1567, -1567, -3784, -3784, -1567, 1567, 3784],
    [3406, -799, -4017, -2276, 2276, 4017, 799, -3406],
    [2896, -2896, -2896, 2896, 2896, -2896, -2896, 2896],
    [2276, -4017, 799, 3406, -3406, -799, 4017, -2276],
    [1567, -3784, 3784, -1567, -1567, 3784, -3784, 1567],
    [799, -2276, 3406, -4017, 4017, -3406, 2276, -799],
];

type Block = [i32; 64];

fn forward(block: &Block) -> Block {
    let mut rows = [0; 64];
    for y in 0..8 {
        for (u, wave) in WAVES.iter().enumerate() {
            let sum: i32 = (0..8).map(|x| block[y * 8 + x] * wave[x]).sum();
            rows[y * 8 + u] = (sum + 512) >> 10;
        }
    }
    let mut out = [0; 64];
    for (v, wave) in WAVES.iter().enumerate() {
        for u in 0..8 {
            let sum: i32 = (0..8).map(|y| rows[y * 8 + u] * wave[y]).sum();
            out[v * 8 + u] = (sum + 32_768) >> 16;
        }
    }
    out
}

/// More than any picture has, and small enough that nothing below gets too large
const LARGEST: i32 = 2047;

/// `is_used` says in which rows there is something else than 0.
fn backward(block: &Block, is_used: [bool; 8]) -> Block {
    if !is_used[1..].contains(&true) && block[1..8].iter().all(|c| *c == 0) {
        // Only the average, which is so everywhere
        let row = (block[0] * WAVES[0][0] + 512) >> 10;
        return [(row * WAVES[0][0] + 32_768) >> 16; 64];
    }
    let mut columns = [0; 64];
    for (v, wave) in WAVES.iter().enumerate() {
        if !is_used[v] {
            continue;
        }
        for y in 0..8 {
            for u in 0..8 {
                columns[y * 8 + u] += block[v * 8 + u] * wave[y];
            }
        }
    }
    for sum in &mut columns {
        *sum = (*sum + 512) >> 10;
    }
    let mut out = [0; 64];
    for y in 0..8 {
        for (u, wave) in WAVES.iter().enumerate() {
            let part = columns[y * 8 + u];
            for x in 0..8 {
                out[y * 8 + x] += part * wave[x];
            }
        }
    }
    for sum in &mut out {
        *sum = (*sum + 32_768) >> 16;
    }
    out
}

/// From the average to the finest waves
static ORDER: LazyLock<[usize; 64]> = LazyLock::new(|| {
    let mut order: [usize; 64] = std::array::from_fn(|i| i);
    // Diagonals, that go up and down by turns
    order.sort_by_key(|i| {
        let (y, x) = (i / 8, i % 8);
        (x + y, if (x + y) % 2 == 0 { x } else { y })
    });
    order
});

/// How exact each of the 64 numbers is. Fine waves matter less, and so do colors.
fn steps(coarseness: u8, is_color: bool) -> Block {
    let coarseness = i32::from(coarseness.clamp(FINEST, COARSEST));
    let factor = if is_color { 12 } else { 8 };
    std::array::from_fn(|i| {
        let wave = (i / 8 + i % 8) as i32;
        ((8 + 5 * wave) * coarseness * factor / 64).max(1)
    })
}

const LONG: u8 = 15;

fn write_block(block: &Block, steps: &Block, last: &mut i32, out: &mut Vec<u8>) {
    let level = |i: usize| {
        let (value, step) = (block[i], steps[i]);
        let half = step / 2;
        (value + if value < 0 { -half } else { half }) / step
    };
    let average = level(0);
    let more = average - *last;
    *last = average;
    // Small ones are small numbers, whatever their sign.
    out.put_small(((more << 1) ^ (more >> 31)) as u32);
    let mut zeros = 0;
    for i in &ORDER[1..] {
        let level = level(*i);
        if level == 0 {
            zeros += 1;
            continue;
        }
        while zeros >= 15 {
            out.put_u8(15 << 4);
            zeros -= 15;
        }
        match level {
            1..=7 => out.put_u8(zeros << 4 | level as u8),
            -7..=-1 => out.put_u8(zeros << 4 | (7 - level) as u8),
            _ => {
                out.put_u8(zeros << 4 | LONG);
                out.put_u16(level as i16 as u16);
            }
        }
        zeros = 0;
    }
    out.put_u8(0);
}

fn read_block(reader: &mut Reader, steps: &Block, last: &mut i32) -> Result<Block, Broken> {
    let more = reader.small()?;
    let more = (more >> 1) as i32 ^ -((more & 1) as i32);
    *last = (*last).saturating_add(more).clamp(-LARGEST, LARGEST);
    let value = |level: i32, i: usize| (level * steps[i]).clamp(-LARGEST, LARGEST);
    let mut block = [0; 64];
    let mut is_used = [false; 8];
    block[0] = value(*last, 0);
    is_used[0] = true;
    let mut at = 1;
    loop {
        let byte = reader.u8()?;
        if byte == 0 {
            break;
        }
        at += usize::from(byte >> 4);
        let level = match byte & 15 {
            // Only more zeros
            0 => continue,
            LONG => i32::from(reader.u16()? as i16),
            small @ 1..=7 => i32::from(small),
            small => 7 - i32::from(small),
        };
        let i = *ORDER.get(at).ok_or(Broken("the block is too long"))?;
        block[i] = value(level, i);
        is_used[i / 8] = true;
        at += 1;
    }
    Ok(backward(&block, is_used))
}

/// One number for each pixel, or for four of them
struct Plane {
    width: usize,
    height: usize,
    values: Vec<i32>,
}

impl Plane {
    fn blocks(&self) -> impl Iterator<Item = (usize, usize)> + use<> {
        let (width, height) = (self.width, self.height);
        (0..height)
            .step_by(8)
            .flat_map(move |y| (0..width).step_by(8).map(move |x| (x, y)))
    }

    /// Beyond its edges, it goes on like there.
    fn block(&self, (x, y): (usize, usize)) -> Block {
        std::array::from_fn(|i| {
            let x = (x + i % 8).min(self.width - 1);
            let y = (y + i / 8).min(self.height - 1);
            self.values[y * self.width + x]
        })
    }

    fn write(&self, steps: &Block, out: &mut Vec<u8>) {
        let mut last = 0;
        for place in self.blocks() {
            write_block(&forward(&self.block(place)), steps, &mut last, out);
        }
    }

    fn read(
        reader: &mut Reader,
        steps: &Block,
        width: usize,
        height: usize,
    ) -> Result<Self, Broken> {
        let mut plane = Self {
            width,
            height,
            values: vec![0; width * height],
        };
        let mut last = 0;
        for (left, top) in plane.blocks() {
            let block = read_block(reader, steps, &mut last)?;
            let count = (width - left).min(8);
            for y in top..(top + 8).min(height) {
                let from = (y - top) * 8;
                let to = y * width + left;
                plane.values[to..to + count].copy_from_slice(&block[from..from + count]);
            }
        }
        Ok(plane)
    }
}

pub fn write(pixels: &[u32], width: usize, coarseness: u8, out: &mut Vec<u8>) {
    let height = pixels.len() / width;
    let parts = |pixel: &u32| {
        let [b, g, r, _] = pixel.to_le_bytes().map(i32::from);
        [
            ((77 * r + 150 * g + 29 * b + 128) >> 8) - 128,
            (-43 * r - 85 * g + 128 * b + 128) >> 8,
            (128 * r - 107 * g - 21 * b + 128) >> 8,
        ]
    };
    let all: Vec<[i32; 3]> = pixels.iter().map(parts).collect();
    let light = Plane {
        width,
        height,
        values: all.iter().map(|p| p[0]).collect(),
    };
    // One color for each four pixels
    let color = |part: usize| {
        let (small_width, small_height) = (width.div_ceil(2), height.div_ceil(2));
        let at = |x: usize, y: usize| all[y.min(height - 1) * width + x.min(width - 1)][part];
        let value = |i: usize| {
            let (x, y) = (i % small_width * 2, i / small_width * 2);
            (at(x, y) + at(x + 1, y) + at(x, y + 1) + at(x + 1, y + 1) + 2) >> 2
        };
        Plane {
            width: small_width,
            height: small_height,
            values: (0..small_width * small_height).map(value).collect(),
        }
    };
    out.put_u8(coarseness);
    light.write(&steps(coarseness, false), out);
    let steps = steps(coarseness, true);
    color(1).write(&steps, out);
    color(2).write(&steps, out);
}

pub fn read(reader: &mut Reader, width: usize, height: usize) -> Result<Vec<u32>, Broken> {
    let coarseness = reader.u8()?;
    let light = Plane::read(reader, &steps(coarseness, false), width, height)?;
    let steps = steps(coarseness, true);
    let (small_width, small_height) = (width.div_ceil(2), height.div_ceil(2));
    let blue = Plane::read(reader, &steps, small_width, small_height)?;
    let red = Plane::read(reader, &steps, small_width, small_height)?;
    let pixel = |i: usize| {
        let (x, y) = (i % width, i / width);
        let small = y / 2 * small_width + x / 2;
        let (light, blue, red) = (light.values[i] + 128, blue.values[small], red.values[small]);
        let color = |value: i32| value.clamp(0, 255) as u8;
        u32::from_le_bytes([
            color(light + ((454 * blue + 128) >> 8)),
            color(light - ((88 * blue + 183 * red + 128) >> 8)),
            color(light + ((359 * red + 128) >> 8)),
            0,
        ])
    };
    Ok((0..width * height).map(pixel).collect())
}

/// With the transparency after it, if there is some, which is exact. Returns whether there is.
pub fn write_all(pixels: &[u32], width: usize, coarseness: u8, out: &mut Vec<u8>) -> bool {
    write(&exact::colors(pixels), width, coarseness, out);
    let has_alpha = exact::has_alpha(pixels);
    if has_alpha {
        exact::write_alpha(pixels, width, out);
    }
    has_alpha
}

pub fn read_all(
    reader: &mut Reader,
    has_alpha: bool,
    width: usize,
    height: usize,
) -> Result<Vec<u32>, Broken> {
    let mut pixels = read(reader, width, height)?;
    if has_alpha {
        exact::read_alpha(reader, width, &mut pixels)?;
        for pixel in &mut pixels {
            // Colors are multiplied with how opaque they are, so more than that would shine.
            let [b, g, r, a] = pixel.to_le_bytes();
            let most = 255 - a;
            *pixel = u32::from_le_bytes([b.min(most), g.min(most), r.min(most), a]);
        }
    }
    Ok(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Something with slopes and a bit of noise
    fn photo(width: usize, height: usize) -> Vec<u32> {
        let pixel = |i: usize| {
            let (x, y) = ((i % width) as u32, (i / width) as u32);
            let noise = (i as u32).wrapping_mul(0x9e37_79b1) >> 30;
            let (r, g, b) = (x * 3 + noise, 40 + y * 2 + noise, 200 - x - y + noise);
            r.min(255) << 16 | g.min(255) << 8 | b.min(255)
        };
        (0..width * height).map(pixel).collect()
    }

    /// The average difference
    fn error(a: &[u32], b: &[u32]) -> f64 {
        let one = |(a, b): (&u32, &u32)| {
            let (a, b) = (a.to_le_bytes(), b.to_le_bytes());
            let all = a.iter().zip(b).map(|(a, b)| u32::from(a.abs_diff(b)));
            all.sum::<u32>()
        };
        let sum: u32 = a.iter().zip(b).map(one).sum();
        f64::from(sum) / (a.len() * 3) as f64
    }

    #[test]
    fn close_to_what_it_was() {
        for (width, height) in [(64, 64), (13, 64), (64, 1), (1, 1), (9, 17)] {
            let pixels = photo(width, height);
            let mut sizes = Vec::new();
            for (coarseness, most) in [(1, 2.5), (8, 4.0), (24, 9.0)] {
                let mut data = Vec::new();
                write(&pixels, width, coarseness, &mut data);
                let mut reader = Reader::new(&data);
                let back = read(&mut reader, width, height).unwrap();
                assert!(reader.is_empty());
                let error = error(&pixels, &back);
                assert!(error < most, "{width}x{height}, {coarseness}: {error}");
                sizes.push(data.len());
            }
            assert!(sizes[0] >= sizes[2]);
        }
    }

    #[test]
    fn transparent_photos() {
        let fade = |(i, p): (usize, u32)| {
            let alpha = (i % 64) as u32 * 4;
            let [b, g, r, _] = p
                .to_le_bytes()
                .map(|c| (u32::from(c) * (255 - alpha) / 255) as u8);
            u32::from_le_bytes([b, g, r, alpha as u8])
        };
        let pixels: Vec<u32> = photo(64, 64).into_iter().enumerate().map(fade).collect();
        let mut data = Vec::new();
        assert!(write_all(&pixels, 64, 8, &mut data));
        let back = read_all(&mut Reader::new(&data), true, 64, 64).unwrap();
        for (a, b) in pixels.iter().zip(&back) {
            assert_eq!(a >> 24, b >> 24);
            let most = 255 - b.to_le_bytes()[3];
            assert!(b.to_le_bytes()[..3].iter().all(|c| *c <= most));
        }
    }

    #[test]
    fn numbers_never_get_too_large() {
        // The worst that the other side could send. This would panic in debug builds.
        for block in [[LARGEST; 64], [-LARGEST; 64]] {
            backward(&block, [true; 8]);
        }
        let signs: Block = std::array::from_fn(|i| if i % 2 == 0 { LARGEST } else { -LARGEST });
        backward(&signs, [true; 8]);
        let block = forward(&std::array::from_fn(
            |i| if i % 3 == 0 { 255 } else { -255 },
        ));
        assert!(block.iter().all(|c| c.abs() <= LARGEST));
    }

    #[test]
    fn the_order_is_that_of_a_zigzag() {
        assert_eq!(ORDER[..6], [0, 1, 8, 16, 9, 2]);
        assert_eq!(ORDER[63], 63);
    }
}

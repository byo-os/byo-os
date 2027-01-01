//! Pixels as a screen has them in its memory, if it has fewer colors than we do.
//!
//! This is the simple way: a palette that is always the same, and a small pattern of dots for what is in between.

use super::output::Format;

/// How much each pixel of a pattern is lighter or darker, in 16 steps
const DOTS: [[i32; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// How many steps of red, green and blue there are among 256 colors. Those that are left are grays.
const CUBE: i32 = 6;
const GRAYS: i32 = 40;

/// The 16 colors that VGA cards have had since the beginning
const VGA: [u32; 16] = [
    0x00_0000, 0x00_00aa, 0x00_aa00, 0x00_aaaa, 0xaa_0000, 0xaa_00aa, 0xaa_5500, 0xaa_aaaa,
    0x55_5555, 0x55_55ff, 0x55_ff55, 0x55_ffff, 0xff_5555, 0xff_55ff, 0xff_ff55, 0xff_ffff,
];

/// The colors for a screen that has a palette
pub fn palette(format: Format) -> Option<Vec<u32>> {
    let gray = |v: i32| (v as u32) * 0x1_0101;
    Some(match format.colors()? {
        256 => {
            let step = |v: i32| (v * 255 / (CUBE - 1)) as u32;
            let color = |i: i32| {
                let (r, g, b) = (i / CUBE / CUBE, i / CUBE % CUBE, i % CUBE);
                step(r) << 16 | step(g) << 8 | step(b)
            };
            let grays = (1..=GRAYS).map(|i| gray(i * 255 / (GRAYS + 1)));
            (0..CUBE.pow(3)).map(color).chain(grays).collect()
        }
        16 => VGA.to_vec(),
        count => (0..count as i32)
            .map(|i| gray(i * 255 / (count as i32 - 1)))
            .collect(),
    })
}

/// The closest of so many steps from 0 to 255, where dots make up for what is in between
fn step(value: u32, steps: i32, dot: i32) -> i32 {
    let value = (value & 0xff) as i32 * (steps - 1) * 16 + dot * 255 + 127;
    (value / (255 * 16)).min(steps - 1)
}

fn parts(pixel: u32) -> [u32; 3] {
    [pixel >> 16 & 0xff, pixel >> 8 & 0xff, pixel & 0xff]
}

/// How light it is, from 0 to 255
fn light(pixel: u32) -> u32 {
    let [r, g, b] = parts(pixel);
    (r * 54 + g * 183 + b * 19) >> 8
}

fn is_gray(pixel: u32) -> bool {
    let [r, g, b] = parts(pixel);
    r.abs_diff(g).max(g.abs_diff(b)).max(r.abs_diff(b)) < 6
}

/// The number of a color in the [`palette`]
fn number(pixel: u32, format: Format, dot: i32) -> u8 {
    let [r, g, b] = parts(pixel);
    match format.colors() {
        Some(256) if is_gray(pixel) => match step(light(pixel), GRAYS + 2, dot) {
            0 => 0,
            gray if gray > GRAYS => (CUBE.pow(3) - 1) as u8,
            gray => (CUBE.pow(3) + gray - 1) as u8,
        },
        Some(256) => {
            let [r, g, b] = [r, g, b].map(|v| step(v, CUBE, dot));
            (r * CUBE * CUBE + g * CUBE + b) as u8
        }
        Some(16) => {
            let is_it = |color: &u32| {
                let each = parts(*color).into_iter().zip([r, g, b]);
                each.map(|(a, b)| a.abs_diff(b)).sum::<u32>() < 12
            };
            if let Some(own) = VGA.iter().position(is_it) {
                return own as u8;
            }
            // Somewhere around the color, so that several of them make it up together
            let around = |v: u32| (v as i32 + (dot - 8) * 6).clamp(0, 255);
            let wanted = [r, g, b].map(around);
            let far = |color: &u32| {
                let each = parts(*color).into_iter().zip(wanted);
                each.map(|(a, b)| (a as i32 - b).pow(2)).sum::<i32>()
            };
            let all = VGA.iter().enumerate();
            all.min_by_key(|(_, c)| far(c)).map_or(0, |(i, _)| i as u8)
        }
        Some(count) => step(light(pixel), count as i32, dot) as u8,
        None => light(pixel) as u8,
    }
}

/// Write pixels into a row of a screen, from column `x` on.
pub fn store(pixels: &[u32], x: usize, y: usize, format: Format, to: &mut [u8]) {
    let dot = |i: usize| DOTS[y % 4][(x + i) % 4];
    let all = pixels.iter().copied().enumerate();
    match format {
        Format::Xrgb8888 => {
            let to = to[x * 4..].as_chunks_mut::<4>().0;
            for (to, pixel) in to.iter_mut().zip(pixels) {
                *to = (pixel & 0x00ff_ffff).to_le_bytes();
            }
        }
        Format::Rgb888 => {
            let to = to[x * 3..].as_chunks_mut::<3>().0;
            for (to, pixel) in to.iter_mut().zip(pixels) {
                let [b, g, r, _] = pixel.to_le_bytes();
                *to = [b, g, r];
            }
        }
        Format::Rgb565 | Format::Xrgb1555 => {
            let greens = if format == Format::Rgb565 { 6 } else { 5 };
            let to = to[x * 2..].as_chunks_mut::<2>().0;
            for (to, (i, pixel)) in to.iter_mut().zip(all) {
                let ([r, g, b], dot) = (parts(pixel), dot(i));
                let (r, b) = (step(r, 32, dot), step(b, 32, dot));
                let g = step(g, 1 << greens, dot);
                *to = ((r << (5 + greens) | g << 5 | b) as u16).to_le_bytes();
            }
        }
        _ => {
            let numbers = all.map(|(i, pixel)| number(pixel, format, dot(i)));
            put(numbers, x, format, to);
        }
    }
}

/// The same with the numbers of colors, for formats that have these
pub fn put(numbers: impl Iterator<Item = u8>, x: usize, format: Format, to: &mut [u8]) {
    match format {
        Format::Packed {
            bits,
            is_high_first,
        } => {
            let bits = usize::from(bits);
            for (i, number) in numbers.enumerate() {
                let at = (x + i) * bits;
                let shift = match is_high_first {
                    true => 8 - bits - at % 8,
                    false => at % 8,
                };
                let mask = (1_u8 << bits) - 1;
                let byte = &mut to[at / 8];
                *byte = *byte & !(mask << shift) | number << shift;
            }
        }
        Format::Planar4 => {
            let plane = to.len() / 4;
            for (i, number) in numbers.enumerate() {
                let (at, bit) = ((x + i) / 8, 0x80 >> ((x + i) % 8));
                for n in 0..4 {
                    let byte = &mut to[n * plane + at];
                    *byte = match number >> n & 1 {
                        0 => *byte & !bit,
                        _ => *byte | bit,
                    };
                }
            }
        }
        _ => to[x..].iter_mut().zip(numbers).for_each(|(to, n)| *to = n),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Format; 10] = [
        Format::Xrgb8888,
        Format::Rgb888,
        Format::Rgb565,
        Format::Xrgb1555,
        Format::Indexed8,
        Format::Gray8,
        Format::Planar4,
        Format::Packed {
            bits: 1,
            is_high_first: true,
        },
        Format::Packed {
            bits: 2,
            is_high_first: false,
        },
        Format::Packed {
            bits: 4,
            is_high_first: true,
        },
    ];

    /// What a screen shows of a row
    fn seen(row: &[u8], x: usize, format: Format) -> u32 {
        let colors = palette(format);
        let of = |number: usize| {
            colors
                .as_ref()
                .map_or(number as u32 * 0x1_0101, |c| c[number])
        };
        match format {
            Format::Xrgb8888 => u32::from_le_bytes(row[x * 4..x * 4 + 4].try_into().unwrap()),
            Format::Rgb888 => {
                let [b, g, r] = row[x * 3..x * 3 + 3].try_into().unwrap();
                u32::from_le_bytes([b, g, r, 0])
            }
            Format::Rgb565 | Format::Xrgb1555 => {
                let greens = if format == Format::Rgb565 { 6 } else { 5 };
                let value = u16::from_le_bytes(row[x * 2..x * 2 + 2].try_into().unwrap());
                let part = |shift: u32, bits: u32| {
                    let most = (1 << bits) - 1;
                    u32::from(value >> shift) % (most + 1) * 255 / most
                };
                part(5 + greens, 5) << 16 | part(5, greens) << 8 | part(0, 5)
            }
            Format::Indexed8 | Format::Gray8 => of(row[x].into()),
            Format::Packed {
                bits,
                is_high_first,
            } => {
                let at = x * usize::from(bits);
                let shift = match is_high_first {
                    true => 8 - usize::from(bits) - at % 8,
                    false => at % 8,
                };
                of((row[at / 8] >> shift) as usize % (1 << bits))
            }
            Format::Planar4 => {
                let plane = row.len() / 4;
                let bit = |n: usize| usize::from(row[n * plane + x / 8] >> (7 - x % 8) & 1);
                of((0..4).map(|n| bit(n) << n).sum())
            }
        }
    }

    #[test]
    fn dots_make_up_the_color() {
        for format in ALL {
            let is_gray = matches!(format, Format::Gray8 | Format::Packed { bits: 1 | 2, .. });
            for color in [0xff_ffff, 0, 0x80_8080, 0x3b_82f6, 0xef_4444, 0x12_3456] {
                let pixels = [color; 16];
                let mut sum = [0; 3];
                for y in 0..4 {
                    let mut row = [0; 64];
                    store(&pixels, 0, y, format, &mut row);
                    for x in 0..16 {
                        let parts = parts(seen(&row, x, format));
                        (sum.iter_mut().zip(parts)).for_each(|(a, b)| *a += b);
                    }
                }
                let wanted = match is_gray {
                    true => [light(color); 3],
                    false => parts(color),
                };
                // The 16 colors of a VGA card don't reach all others.
                let by = match format.colors() {
                    Some(16) => 60,
                    Some(_) => 10,
                    None => 5,
                };
                for (sum, wanted) in sum.into_iter().zip(wanted) {
                    let mean = sum / 64;
                    assert!(
                        mean.abs_diff(wanted) <= by,
                        "{format:?} {color:06x}: {mean} {wanted}"
                    );
                }
            }
        }
    }

    #[test]
    fn others_stay_as_they_are() {
        for format in ALL {
            let mut row = [0; 64];
            store(&[0xff_ffff; 16], 0, 0, format, &mut row);
            store(&[0; 3], 5, 0, format, &mut row);
            for x in 0..16 {
                let wanted = if (5..8).contains(&x) { 0 } else { 0xff_ffff };
                assert_eq!(seen(&row, x, format) & 0xff_ffff, wanted, "{format:?} {x}");
            }
        }
    }
}

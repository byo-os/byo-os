//! Which colors the formats of screens have, and where their bits are in memory. `byo-raster` does the rest: [`Paper`] makes
//! pictures with these colors, and [`Layout`] writes them.

use byo_raster::{Inks, Layout, Paper, Planes, Screen};

use super::output::Format;

/// The colors of a screen with that format, if these are only a few
pub fn screen_of(format: Format) -> Option<Screen> {
    Some(match format {
        Format::Xrgb8888 | Format::Rgb888 => return None,
        Format::Rgb565 => Screen::Bits(5, 6, 5),
        Format::Xrgb1555 => Screen::Bits(5, 5, 5),
        Format::Indexed8 => Screen::Indexed,
        Format::Gray8 => Screen::Gray(64),
        Format::Planar4 | Format::Packed { bits: 3.., .. } => Screen::Inks(Inks::vga()),
        Format::Packed { bits: 2, .. } => Screen::Gray(4),
        Format::Packed { .. } => Screen::Mono,
    })
}

/// Where the bits are, if it is so many bytes from one row to the next
pub fn layout(format: Format, stride: usize) -> Layout {
    let layout = Layout {
        stride,
        ..Layout::packed(format.bits() as u8, 0, 1)
    };
    match format {
        Format::Planar4 => Layout {
            planes: Planes::Bits,
            plane_size: stride / 4,
            ..layout
        },
        Format::Packed { is_high_first, .. } => Layout {
            is_low_first: !is_high_first,
            ..layout
        },
        _ => layout,
    }
}

/// The colors for the palette of a screen, if it has one. `paper` is what makes pictures for it.
pub fn palette(format: Format, paper: Option<&Paper>) -> Option<Vec<u32>> {
    let count = format.colors()?;
    let without_alpha = |color: u32| color & 0x00ff_ffff;
    if let Some(palette) = paper.and_then(Paper::palette) {
        return Some(palette.colors().map(without_alpha).collect());
    }
    Some(match screen_of(format)? {
        Screen::Inks(inks) => {
            let all = inks.all().iter();
            all.map(|ink| without_alpha(ink.seen)).collect()
        }
        _ => {
            let most = count as u32 - 1;
            (0..=most).map(|i| i * 255 / most * 0x01_0101).collect()
        }
    })
}

/// How different two colors are
fn away(a: u32, b: u32) -> u32 {
    let part = |shift: u32| (a >> shift & 0xff).abs_diff(b >> shift & 0xff).pow(2);
    part(16) * 2 + part(8) * 4 + part(0) * 3
}

/// The number that a color has in memory. `colors` is the [`palette`]. Edges of a pointer can have some that the screen doesn't,
/// and get the closest one.
pub fn number(color: u32, format: Format, paper: Option<&Paper>, colors: &[u32]) -> u32 {
    let color = color | 0xff00_0000;
    match format {
        Format::Xrgb8888 | Format::Rgb888 => color & 0x00ff_ffff,
        Format::Rgb565 => byo_raster::bits(color, (5, 6, 5)),
        Format::Xrgb1555 => byo_raster::bits(color, (5, 5, 5)),
        Format::Gray8 => color >> 8 & 0xff,
        Format::Indexed8 if let Some(palette) = paper.and_then(Paper::palette) => {
            palette.index(color).into()
        }
        _ => {
            let all = colors.iter().enumerate();
            let best = all.min_by_key(|(_, c)| away(**c, color));
            best.map_or(0, |(i, _)| i as u32)
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::math::UVec2;
    use byo_raster::{IRect, Pixmap};

    use super::*;

    const ALL: [Format; 9] = [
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
            bits: 4,
            is_high_first: false,
        },
    ];

    /// What a screen shows of a row
    fn seen(row: &[u8], x: usize, format: Format, colors: &[u32]) -> u32 {
        let bits = format.bits() as usize;
        match format {
            Format::Planar4 => {
                let plane = row.len() / 4;
                let bit = |n: usize| usize::from(row[n * plane + x / 8] >> (7 - x % 8) & 1);
                colors[(0..4).map(|n| bit(n) << n).sum::<usize>()]
            }
            Format::Packed { is_high_first, .. } => {
                let at = x * bits;
                let shift = match is_high_first {
                    true => 8 - bits - at % 8,
                    false => at % 8,
                };
                colors[(row[at / 8] >> shift) as usize % (1 << bits)]
            }
            _ => {
                let bytes = bits / 8;
                let value = row[x * bytes..(x + 1) * bytes].iter().rev();
                let value = value.fold(0_u32, |all, byte| all << 8 | u32::from(*byte));
                let part = |shift: u32, bits: u32| {
                    let most = (1 << bits) - 1;
                    (value >> shift & most) * 255 / most
                };
                match format {
                    Format::Rgb565 => part(11, 5) << 16 | part(5, 6) << 8 | part(0, 5),
                    Format::Xrgb1555 => part(10, 5) << 16 | part(5, 5) << 8 | part(0, 5),
                    Format::Indexed8 => colors[value as usize],
                    Format::Gray8 => value * 0x01_0101,
                    _ => value,
                }
            }
        }
    }

    #[test]
    fn screens_show_what_was_drawn() {
        let size = UVec2::new(32, 8);
        let gray = |c: u32| ((c >> 16 & 0xff) * 54 + (c >> 8 & 0xff) * 183 + (c & 0xff) * 19) >> 8;
        for format in ALL {
            let paper = screen_of(format).map(Paper::new);
            let colors = palette(format, paper.as_ref()).unwrap_or_default();
            assert_eq!(colors.len(), format.colors().unwrap_or(0), "{format:?}");
            for color in [0xffff_ffff, 0xff00_0000, 0xff80_8080, 0xff3b_82f6] {
                let all = Pixmap::from_pixels(size, vec![color; 32 * 8]);
                let mut shown = Pixmap::new(size);
                match &paper {
                    Some(paper) => drop(paper.show(&all, &mut shown, all.rect(), &[])),
                    None => shown = all,
                }
                // Each row has some more bytes than it needs.
                let stride = 32 * 4 + 8;
                let mut memory = vec![0; stride * 8];
                let part = IRect::new(0, 0, 32, 8);
                layout(format, stride).write(&shown, part, &mut memory, |c| {
                    number(c, format, paper.as_ref(), &colors)
                });
                let mut sum = 0;
                for (y, row) in memory.chunks(stride).enumerate() {
                    for x in 0..32 {
                        let seen = seen(row, x, format, &colors);
                        let drawn = shown.get(x as i32, y as i32).unwrap() & 0x00ff_ffff;
                        assert!(away(seen, drawn) < 30, "{format:?}: {seen:06x} {drawn:06x}");
                        sum += gray(seen);
                    }
                }
                let (mean, wanted) = (sum / (32 * 8), gray(color));
                // Dots are mixed as light, which is darker as the average of numbers.
                assert!(mean.abs_diff(wanted) < 75, "{format:?}: {mean} {wanted}");
            }
        }
    }

    #[test]
    fn a_color_that_there_is_not() {
        let format = Format::Planar4;
        let colors = palette(format, None).unwrap();
        let of = |color| colors[number(color, format, None, &colors) as usize];
        assert_eq!(of(0xfff0_f0f0), 0xff_ffff);
        assert_eq!(of(0xff10_0000), 0);
        assert_eq!(of(0xffc1_c0bf), 0xc0_c0c0);
    }
}

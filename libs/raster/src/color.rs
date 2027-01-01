//! Pixels are 32 bits, `0xAARRGGBB`, with sRGB colors. Everything is mixed as light, as GPUs do it with such textures, so
//! colors are linear in between, and multiplied by their alpha.

use std::sync::LazyLock;

use glam::Vec4;

/// As many steps between black and white as it takes to get each of the 256 values of sRGB right
const STEPS: f32 = 8191.0;

struct Tables {
    decode: [f32; 256],
    encode: [u8; 8192],
}

static TABLES: LazyLock<Box<Tables>> = LazyLock::new(|| {
    let mut tables = Box::new(Tables {
        decode: [0.0; 256],
        encode: [0; 8192],
    });
    for (i, v) in tables.decode.iter_mut().enumerate() {
        *v = from_srgb(i as f32 / 255.0);
    }
    for (i, v) in tables.encode.iter_mut().enumerate() {
        *v = (to_srgb(i as f32 / STEPS) * 255.0).round() as u8;
    }
    tables
});

/// A number of sRGB as light
pub fn from_srgb(v: f32) -> f32 {
    match v <= 0.04045 {
        true => v / 12.92,
        false => ((v + 0.055) / 1.055).powf(2.4),
    }
}

/// Light as a number of sRGB
pub fn to_srgb(v: f32) -> f32 {
    match v <= 0.003_130_8 {
        true => v * 12.92,
        false => 1.055 * v.powf(1.0 / 2.4) - 0.055,
    }
}

/// To look up many pixels without asking each time whether the tables are there
#[derive(Clone, Copy)]
pub(crate) struct Light(&'static Tables);

impl Light {
    pub fn get() -> Self {
        Self(&TABLES)
    }

    #[inline(always)]
    pub fn decode(self, pixel: u32) -> Vec4 {
        let [b, g, r, a] = pixel.to_le_bytes();
        let table = &self.0.decode;
        Vec4::new(
            table[r as usize],
            table[g as usize],
            table[b as usize],
            f32::from(a) * (1.0 / 255.0),
        )
    }

    #[inline(always)]
    pub fn encode(self, color: Vec4) -> u32 {
        let table = &self.0.encode;
        // This is 0 for what isn't a number, and the highest for what is too much.
        let index = |v: f32| table[((v * STEPS + 0.5) as usize).min(8191)];
        let alpha = (color.w * 255.0 + 0.5) as u8;
        u32::from_le_bytes([index(color.z), index(color.y), index(color.x), alpha])
    }

    /// Put a color on top of a pixel.
    #[inline(always)]
    pub fn over(self, pixel: u32, color: Vec4) -> u32 {
        if color.w >= 0.999 {
            return self.encode(color);
        }
        self.encode(color + self.decode(pixel) * (1.0 - color.w))
    }

    /// The same with another share of the color for each of red, green and blue
    #[inline(always)]
    pub fn over_thirds(self, pixel: u32, color: Vec4, shares: [u8; 3]) -> u32 {
        let [r, g, b] = shares.map(|share| f32::from(share) * (1.0 / 255.0));
        let mean = (r + g + b) * (1.0 / 3.0);
        // There is only one alpha, so this only works on top of something opaque.
        if pixel < 0xff00_0000 {
            return self.over(pixel, color * mean);
        }
        let shares = Vec4::new(r, g, b, mean);
        self.encode(color * shares + self.decode(pixel) * (1.0 - shares * color.w))
    }

    /// The same for a row of them
    pub fn fill(self, row: &mut [u32], color: Vec4) {
        if color.w >= 0.999 {
            row.fill(self.encode(color));
            return;
        }
        if color == Vec4::ZERO {
            return;
        }
        // Most are the same as the one before.
        let (mut last, mut result) = (0, self.over(0, color));
        for pixel in row {
            if *pixel != last {
                last = *pixel;
                result = self.over(last, color);
            }
            *pixel = result;
        }
    }
}

/// The opposite of a color, which one can always tell from it. With `is_hard`, that is black or white. Otherwise, the
/// opposite of that is exactly the first one again, so drawing it a second time removes it.
pub(crate) fn inverted(pixel: u32, is_hard: bool) -> u32 {
    let [b, g, r, alpha] = pixel.to_le_bytes();
    if alpha < 255 {
        // As much of it as there is, which is nothing if there is nothing
        let of = |v: u8| alpha.saturating_sub(v);
        return u32::from_le_bytes([of(b), of(g), of(r), alpha]);
    }
    if is_hard {
        let light = 2 * u32::from(r) + 5 * u32::from(g) + u32::from(b);
        return if light < 8 * 128 {
            u32::MAX
        } else {
            0xff00_0000
        };
    }
    // The opposite of a gray in the middle would be nearly the same, so 40 to 7f and 80 to bf are exchanged. See also
    // `opposite` in `group.wesl`.
    let is_middle = [r, g, b].iter().all(|v| (0x40..0xc0).contains(v));
    pixel ^ if is_middle { 0x00c0_c0c0 } else { 0x00ff_ffff }
}

/// A pixel as light
pub fn decode(pixel: u32) -> Vec4 {
    Light::get().decode(pixel)
}

/// Light, multiplied by its alpha, as a pixel
pub fn encode(color: Vec4) -> u32 {
    Light::get().encode(color)
}

/// What a pixel is with a color on top of it
pub fn over(pixel: u32, color: Vec4) -> u32 {
    Light::get().over(pixel, color)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixels_stay_as_they_are() {
        for v in 0..=255_u32 {
            let pixel = 0xff00_0000 | v << 16 | v << 8 | v;
            assert_eq!(encode(decode(pixel)), pixel);
        }
    }

    #[test]
    fn opposites_are_easy_to_tell_apart() {
        for v in 0..=255_u32 {
            let pixel = 0xff00_0000 | v << 16 | v << 8 | v;
            let other = inverted(pixel, false) & 0xff;
            assert!(other.abs_diff(v) >= 64, "{v}: {other}");
            assert_eq!(inverted(inverted(pixel, false), false), pixel);
        }
        assert_eq!(inverted(0xff00_8080, false), 0xffff_7f7f);
        assert_eq!(inverted(0xffc0_c0c0, true), 0xff00_0000);
        assert_eq!(inverted(0xff00_0000, true), 0xffff_ffff);
        // There is nothing to invert where nothing is.
        assert_eq!([inverted(0, true), inverted(0, false)], [0, 0]);
    }

    #[test]
    fn colors_are_mixed_as_light() {
        let half_white = Vec4::splat(0.5);
        // 188 and not 128, as half of the light looks brighter than the middle of sRGB
        assert_eq!(over(0xff00_0000, half_white), 0xffbc_bcbc);
        let mut row = [0xff00_0000, 0xff00_0000, 0xffff_ffff];
        Light::get().fill(&mut row, half_white);
        assert_eq!(row, [0xffbc_bcbc, 0xffbc_bcbc, 0xffff_ffff]);
    }
}

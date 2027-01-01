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
    fn colors_are_mixed_as_light() {
        let half_white = Vec4::splat(0.5);
        // 188 and not 128, as half of the light looks brighter than the middle of sRGB
        assert_eq!(over(0xff00_0000, half_white), 0xffbc_bcbc);
        let mut row = [0xff00_0000, 0xff00_0000, 0xffff_ffff];
        Light::get().fill(&mut row, half_white);
        assert_eq!(row, [0xffbc_bcbc, 0xffbc_bcbc, 0xffff_ffff]);
    }
}

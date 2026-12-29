//! Colors as videos have them: how light a pixel is, and one color for four of them. All with whole numbers.

/// What the numbers stand for, in 256ths
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Matrix {
    /// The number for black
    black: i32,
    light: i32,
    red: i32,
    green: (i32, i32),
    blue: i32,
}

impl Matrix {
    /// What our own videos have
    pub const BT709: Self = Self::new(16, 298, (459, 55, 136, 541));

    const fn new(black: i32, light: i32, colors: (i32, i32, i32, i32)) -> Self {
        Self {
            black,
            light,
            red: colors.0,
            green: (colors.1, colors.2),
            blue: colors.3,
        }
    }

    /// As in the props of a `buffer`: `bt601`, `bt709` or `bt2020`
    pub fn of(name: &str, is_full: bool) -> Option<Self> {
        Some(match (name, is_full) {
            ("bt601", false) => Self::new(16, 298, (409, 100, 208, 516)),
            ("bt601", true) => Self::new(0, 256, (359, 88, 183, 454)),
            ("bt709", false) => Self::BT709,
            ("bt709", true) => Self::new(0, 256, (403, 48, 120, 475)),
            ("bt2020", false) => Self::new(16, 298, (430, 48, 166, 548)),
            ("bt2020", true) => Self::new(0, 256, (377, 42, 146, 482)),
            _ => return None,
        })
    }

    /// Red, green and blue, as `0x00RRGGBB`
    pub fn color(&self, light: u8, blue: u8, red: u8) -> u32 {
        let light = (i32::from(light) - self.black) * self.light + 128;
        let (u, v) = (i32::from(blue) - 128, i32::from(red) - 128);
        let color = |sum: i32| (sum >> 8).clamp(0, 255) as u32;
        color(light + self.red * v) << 16
            | color(light - self.green.0 * u - self.green.1 * v) << 8
            | color(light + self.blue * u)
    }
}

/// How many bytes an `nv12` picture has. Both sides are even.
pub fn nv12_length(width: usize, height: usize) -> usize {
    width * height / 2 * 3
}

/// Pixels of a decoded picture, or `None` if it has another size
pub fn from_nv12(data: &[u8], width: usize, height: usize) -> Option<Vec<u32>> {
    let is_even = width.is_multiple_of(2) && height.is_multiple_of(2) && width > 0;
    if !is_even || data.len() != nv12_length(width, height) {
        return None;
    }
    let (light, colors) = data.split_at(width * height);
    let mut pixels = Vec::with_capacity(width * height);
    for (y, row) in light.chunks_exact(width).enumerate() {
        let colors = &colors[y / 2 * width..][..width];
        for (pair, color) in row.as_chunks::<2>().0.iter().zip(colors.as_chunks::<2>().0) {
            let [blue, red] = *color;
            pixels.extend(pair.map(|light| Matrix::BT709.color(light, blue, red)));
        }
    }
    Some(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_colors() {
        let bt709 = Matrix::BT709;
        assert_eq!(bt709.color(16, 128, 128), 0);
        assert_eq!(bt709.color(235, 128, 128), 0xffffff);
        // Pure red, green and blue, as others calculate them
        let close = |a: u32, b: u32| {
            let (a, b) = (a.to_le_bytes(), b.to_le_bytes());
            a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2)
        };
        assert!(close(bt709.color(63, 102, 240), 0xff0000));
        assert!(close(bt709.color(173, 42, 26), 0x00ff00));
        assert!(close(bt709.color(32, 240, 118), 0x0000ff));
        let bt601 = Matrix::of("bt601", true).unwrap();
        assert!(close(bt601.color(76, 85, 255), 0xff0000));
        assert_eq!(Matrix::of("bt709", false), Some(bt709));
        assert!(Matrix::of("other", false).is_none());
    }

    #[test]
    fn sizes() {
        let gray = vec![128; nv12_length(4, 2)];
        assert_eq!(gray.len(), 12);
        let pixels = from_nv12(&gray, 4, 2).unwrap();
        assert!(pixels.len() == 8 && pixels.iter().all(|p| *p == 0x828282));
        assert!(from_nv12(&gray, 2, 4).is_some() && from_nv12(&gray, 3, 2).is_none());
        assert!(from_nv12(&gray[1..], 4, 2).is_none() && from_nv12(&[], 0, 0).is_none());
    }
}

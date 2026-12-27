//! Colors as numbers. All of them are sRGB.

/// Parts from 0 to 1
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

/// Hue in degrees, saturation and brightness from 0 to 1
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Hsb {
    pub h: f64,
    pub s: f64,
    pub b: f64,
}

/// Cyan, magenta, yellow and black from 0 to 1. It is only arithmetic, and doesn't know any printer.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Cmyk {
    pub c: f64,
    pub m: f64,
    pub y: f64,
    pub k: f64,
}

fn byte(part: f64) -> u8 {
    (part.clamp(0.0, 1.0) * 255.0).round() as u8
}

impl Color {
    pub const BLACK: Self = Self::new(0.0, 0.0, 0.0);
    pub const WHITE: Self = Self::new(1.0, 1.0, 1.0);

    pub const fn new(r: f64, g: f64, b: f64) -> Self {
        Self { r, g, b, a: 1.0 }
    }

    pub fn from_bytes([r, g, b, a]: [u8; 4]) -> Self {
        let [r, g, b, a] = [r, g, b, a].map(|c| f64::from(c) / 255.0);
        Self { r, g, b, a }
    }

    pub fn bytes(self) -> [u8; 4] {
        [self.r, self.g, self.b, self.a].map(byte)
    }

    pub fn with_alpha(self, a: f64) -> Self {
        Self { a, ..self }
    }

    /// `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`, also without the `#`
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let digits = text.strip_prefix('#').unwrap_or(text);
        let digits: Vec<u8> = digits
            .chars()
            .map(|c| c.to_digit(16).map(|d| d as u8))
            .collect::<Option<_>>()?;
        let bytes: Vec<u8> = match digits.len() {
            3 | 4 => digits.iter().map(|d| d * 17).collect(),
            6 | 8 => digits.chunks(2).map(|d| d[0] * 16 + d[1]).collect(),
            _ => return None,
        };
        let alpha = bytes.get(3).copied().unwrap_or(255);
        Some(Self::from_bytes([bytes[0], bytes[1], bytes[2], alpha]))
    }

    /// `#rrggbb`, and with two more digits if one sees through it
    pub fn hex(self) -> String {
        let [r, g, b, a] = self.bytes();
        match a {
            255 => format!("#{r:02x}{g:02x}{b:02x}"),
            a => format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),
        }
    }

    pub fn hsb(self) -> Hsb {
        let most = self.r.max(self.g).max(self.b);
        let range = most - self.r.min(self.g).min(self.b);
        let h = if range <= 0.0 {
            0.0
        } else if most == self.r {
            60.0 * ((self.g - self.b) / range).rem_euclid(6.0)
        } else if most == self.g {
            60.0 * ((self.b - self.r) / range + 2.0)
        } else {
            60.0 * ((self.r - self.g) / range + 4.0)
        };
        let s = if most > 0.0 { range / most } else { 0.0 };
        Hsb { h, s, b: most }
    }

    pub fn cmyk(self) -> Cmyk {
        let k = 1.0 - self.r.max(self.g).max(self.b);
        if k >= 1.0 {
            return Cmyk {
                k: 1.0,
                ..Cmyk::default()
            };
        }
        let part = |c: f64| (1.0 - c - k) / (1.0 - k);
        Cmyk {
            c: part(self.r),
            m: part(self.g),
            y: part(self.b),
            k,
        }
    }

    /// How light it looks, from 0 to 1, as a gray of sRGB
    pub fn gray(self) -> f64 {
        let to_linear = |c: f64| match c {
            c if c <= 0.04045 => c / 12.92,
            c => ((c + 0.055) / 1.055).powf(2.4),
        };
        let light =
            0.2126 * to_linear(self.r) + 0.7152 * to_linear(self.g) + 0.0722 * to_linear(self.b);
        match light {
            l if l <= 0.003_130_8 => l * 12.92,
            l => 1.055 * l.powf(1.0 / 2.4) - 0.055,
        }
    }

    /// What one sees if it is on top of another
    #[cfg(test)]
    pub fn over(self, below: Self) -> Self {
        let mix = |above: f64, below: f64| above * self.a + below * (1.0 - self.a);
        Self::new(
            mix(self.r, below.r),
            mix(self.g, below.g),
            mix(self.b, below.b),
        )
    }
}

impl Hsb {
    pub fn color(self) -> Color {
        let part = |n: f64| {
            let k = (n + self.h.rem_euclid(360.0) / 60.0) % 6.0;
            self.b - self.b * self.s * k.min(4.0 - k).clamp(0.0, 1.0)
        };
        Color::new(part(5.0), part(3.0), part(1.0))
    }
}

impl Cmyk {
    pub fn color(self) -> Color {
        let part = |c: f64| (1.0 - c) * (1.0 - self.k);
        Color::new(part(self.c), part(self.m), part(self.y))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_with_digits() {
        let read = |text| Color::parse(text).map(Color::hex);
        assert_eq!(read("#3b82f6").as_deref(), Some("#3b82f6"));
        assert_eq!(read(" F80 ").as_deref(), Some("#ff8800"));
        assert_eq!(read("#f808").as_deref(), Some("#ff880088"));
        assert_eq!(read("11223344").as_deref(), Some("#11223344"));
        for wrong in ["", "#", "#12", "#12345", "#ggg", "ü12", "#1234567"] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn there_and_back() {
        for r in (0..=255).step_by(15) {
            for g in (0..=255).step_by(15) {
                for b in (0..=255).step_by(15) {
                    let bytes = [r as u8, g as u8, b as u8, 255];
                    let color = Color::from_bytes(bytes);
                    assert_eq!(color.hsb().color().bytes(), bytes);
                    assert_eq!(color.cmyk().color().bytes(), bytes);
                }
            }
        }
    }

    #[test]
    fn known_ones() {
        let hsb = Color::parse("#ff8000").unwrap().hsb();
        assert!((hsb.h - 30.1).abs() < 0.1 && hsb.s == 1.0 && hsb.b == 1.0);
        assert_eq!(Color::new(0.0, 0.0, 1.0).hsb().h, 240.0);
        assert_eq!(Color::new(1.0, 0.0, 1.0).hsb().h, 300.0);
        let cmyk = Color::new(1.0, 1.0, 0.0).cmyk();
        assert_eq!((cmyk.c, cmyk.m, cmyk.y, cmyk.k), (0.0, 0.0, 1.0, 0.0));
        assert_eq!(Color::BLACK.cmyk().k, 1.0);
        assert!((Color::WHITE.gray() - 1.0).abs() < 1e-6);
        assert!((Color::new(0.5, 0.5, 0.5).gray() - 0.5).abs() < 1e-6);
        assert!(Color::new(0.0, 1.0, 0.0).gray() > Color::new(1.0, 0.0, 0.0).gray());
        let half = Color::BLACK.with_alpha(0.5).over(Color::WHITE);
        assert_eq!(half, Color::new(0.5, 0.5, 0.5));
    }
}

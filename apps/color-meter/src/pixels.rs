//! The square of pixels around the pointer, as the capture daemon says it.

use byo::Prop;
use byo_kit::icons::Picture;
use byo_kit::props::{get, number};

use crate::notation::Color;

/// How many are shown in each direction. All of the largest aperture has to be on it, and what is around it.
pub const SIZE: u32 = 17;

/// How large one is shown, in logical pixels
pub const ENLARGED: u32 = 8;

/// How many pixels a color can be the average of, in each direction
pub const APERTURES: [u32; 8] = [1, 3, 5, 7, 9, 11, 13, 15];

#[derive(Debug, Clone, PartialEq)]
pub struct Square {
    /// Row by row. Nothing is beyond the edge of the screen.
    pixels: Vec<Option<[u8; 3]>>,
    /// The one in the middle, on the screen
    pub at: (i64, i64),
    /// How many there are for a logical one
    pub scale: f64,
}

fn pixel(digits: &[u8]) -> Option<[u8; 3]> {
    let digits = std::str::from_utf8(digits).ok()?;
    let code = u32::from_str_radix(digits, 16).ok()?;
    let [_, r, g, b] = code.to_be_bytes();
    Some([r, g, b])
}

impl Square {
    /// What the answer to `?pixels` says, if it makes sense
    pub fn parse(props: &[Prop]) -> Option<Self> {
        let text = get(props, "pixels")?.as_bytes();
        let pixels: Vec<_> = text.chunks(6).map(pixel).collect();
        let is_whole = pixels.len() == (SIZE * SIZE) as usize;
        is_whole.then_some(Self {
            pixels,
            at: (number(props, "x")? as i64, number(props, "y")? as i64),
            scale: number(props, "scale").unwrap_or(1.0),
        })
    }

    /// The color of so many of them around the middle, in each direction. Light is added up, not the numbers that stand
    /// for it, so it is what one sees from far away.
    pub fn average(&self, aperture: u32) -> Option<Color> {
        let from = SIZE.saturating_sub(aperture) / 2;
        let is_in = |i: &u32| (from..from + aperture).contains(i);
        let places = (0..SIZE).filter(is_in).flat_map(|row| {
            let columns = (0..SIZE).filter(is_in);
            columns.map(move |column| (row * SIZE + column) as usize)
        });
        let found: Vec<[u8; 3]> = places.filter_map(|i| self.pixels[i]).collect();
        if let [[r, g, b]] = found[..] {
            return Some([r, g, b, 255]);
        }
        if found.is_empty() {
            return None;
        }
        let part = |c: usize| {
            let sum: f64 = found.iter().map(|p| to_light(p[c])).sum();
            from_light(sum / found.len() as f64)
        };
        Some([part(0), part(1), part(2), 255])
    }

    /// Each pixel as a small square, with a line around those that count
    pub fn picture(&self, aperture: u32, scale: u32) -> Picture {
        let each = ENLARGED * scale;
        let side = SIZE * each;
        let from = SIZE.saturating_sub(aperture) / 2 * each;
        let to = from + aperture * each - 1;
        // Outside of it, so that one still sees a single one.
        let (from, to) = (from - scale, to + scale);
        let middle = self.average(aperture).unwrap_or([128; 4]);
        let is_light = middle[..3].iter().map(|c| u32::from(*c)).sum::<u32>() > 380;
        let line = if is_light { [0; 3] } else { [255; 3] };
        let color = |i: u32| {
            let (x, y) = (i % side, i / side);
            let is_in = |at: u32| (from..=to).contains(&at);
            let is_edge = |at: u32| at < from + scale || at > to - scale;
            if is_in(x) && is_in(y) && (is_edge(x) || is_edge(y)) {
                return line;
            }
            let at = (y / each * SIZE + x / each) as usize;
            self.pixels[at].unwrap_or([128; 3])
        };
        Picture {
            width: side,
            height: side,
            rgba: (0..side * side)
                .map(color)
                .flat_map(|[r, g, b]| [r, g, b, 255])
                .collect(),
        }
    }
}

fn to_light(c: u8) -> f64 {
    match f64::from(c) / 255.0 {
        c if c <= 0.04045 => c / 12.92,
        c => ((c + 0.055) / 1.055).powf(2.4),
    }
}

fn from_light(light: f64) -> u8 {
    let c = match light {
        l if l <= 0.003_130_8 => l * 12.92,
        l => 1.055 * l.powf(1.0 / 2.4) - 0.055,
    };
    (c * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_kit::out::val;

    /// All black but for one white pixel to the left of the middle
    fn props() -> Vec<Prop> {
        let middle = (SIZE * SIZE / 2) as usize;
        let mut all = vec!["000000"; (SIZE * SIZE) as usize];
        all[middle - 1] = "ffffff";
        all[0] = "......";
        vec![
            val("x", "7"),
            val("y", "9"),
            val("scale", "2"),
            val("pixels", all.concat()),
        ]
    }

    #[test]
    fn the_average_of_light() {
        let square = Square::parse(&props()).unwrap();
        assert_eq!((square.at, square.scale), ((7, 9), 2.0));
        assert_eq!(square.average(1), Some([0, 0, 0, 255]));
        // A ninth of the light looks brighter than a ninth of 255.
        let [r, g, b, _] = square.average(3).unwrap();
        assert!(r == g && g == b && (90..100).contains(&r), "{r}");
        assert!(Square::parse(&props()[..3]).is_none());
        let short = [val("x", "1"), val("y", "1"), val("pixels", "ffffff")];
        assert!(Square::parse(&short).is_none());
        for i in 0..=255 {
            assert_eq!(from_light(to_light(i)), i);
        }
    }

    #[test]
    fn a_line_around_those_that_count() {
        let square = Square::parse(&props()).unwrap();
        for scale in [1, 2] {
            for aperture in APERTURES {
                let picture = square.picture(aperture, scale);
                assert_eq!(picture.width, SIZE * ENLARGED * scale);
                assert_eq!(picture.rgba.len() as u32, picture.width.pow(2) * 4);
            }
        }
        let picture = square.picture(1, 1);
        let at = |x: u32, y: u32| picture.rgba[((y * picture.width + x) * 4) as usize];
        // The left upper corner of the pixel in the middle, and next to it the line
        assert_eq!((at(64, 64), at(63, 64), at(63, 63)), (0, 255, 255));
        assert_eq!(at(0, 0), 128, "beyond the screen");
    }
}

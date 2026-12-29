//! QR codes, for screens and paper.

use qrcode::{Color, EcLevel, QrCode};

use crate::icons::Picture;

/// Pixels for each square. There are more than on any screen, and twice or four times as many on most, so edges are sharp.
const PIXELS: usize = 8;
/// How much light there has to be around it, in squares. Cameras need that.
const QUIET: usize = 4;
/// Longer ones have such small squares that a camera can't read them from a screen.
const LONGEST: usize = 600;

#[derive(Debug, Clone, PartialEq)]
pub struct Code {
    /// So many squares are next to each other.
    pub side: usize,
    /// Which are dark, row after row
    pub dark: Vec<bool>,
}

/// `None` if there is nothing, or too much for one
pub fn code(text: &str) -> Option<Code> {
    if text.is_empty() || text.len() > LONGEST {
        return None;
    }
    let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M).ok()?;
    let side = code.width();
    let dark = code.into_colors().into_iter().map(|c| c == Color::Dark);
    let dark = dark.collect();
    Some(Code { side, dark })
}

impl Code {
    /// With what has to be around it
    fn all(&self) -> usize {
        self.side + 2 * QUIET
    }

    fn is_dark(&self, x: usize, y: usize) -> bool {
        let (Some(x), Some(y)) = (x.checked_sub(QUIET), y.checked_sub(QUIET)) else {
            return false;
        };
        x < self.side && y < self.side && self.dark[y * self.side + x]
    }

    /// For the screen. It is always dark on light, also in a dark window, as many cameras can't read it otherwise.
    pub fn picture(&self) -> Picture {
        let side = self.all() * PIXELS;
        let mut rgba = Vec::with_capacity(side * side * 4);
        for y in 0..side {
            for x in 0..side {
                let is_dark = self.is_dark(x / PIXELS, y / PIXELS);
                let light = if is_dark { 0 } else { 255 };
                rgba.extend([light, light, light, 255]);
            }
        }
        // The largest there are have 177 squares.
        let side = side as u32;
        Picture {
            width: side,
            height: side,
            rgba,
        }
    }

    /// How wide the picture should be on the screen, so that each square is a whole number of pixels: about `width`, or more if a
    /// camera couldn't read it then
    pub fn width(&self, width: usize) -> usize {
        self.all() * (width / self.all()).clamp(3, 6)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_on_light_with_space_around() {
        let code = code("byo1:abc").unwrap();
        let picture = code.picture();
        let side = picture.width as usize;
        assert_eq!(picture.rgba.len(), side * side * 4);
        let light = |x: usize, y: usize| picture.rgba[(y * PIXELS * side + x * PIXELS) * 4];
        let all = side / PIXELS;
        for i in 0..all {
            for j in 0..QUIET {
                let edges = [light(i, j), light(j, i), light(i, all - 1 - j)];
                assert_eq!(edges, [255; 3]);
            }
        }
        // The corner of the first large square
        assert_eq!((light(QUIET, QUIET), light(QUIET + 1, QUIET + 1)), (0, 255));
        for width in [200, 264] {
            assert_eq!(code.width(width) % all, 0);
            assert!(code.width(width) <= width);
        }
    }

    #[test]
    fn not_everything_fits() {
        assert!(code("").is_none());
        assert!(code(&"a".repeat(LONGEST)).is_some());
        assert!(code(&"a".repeat(LONGEST + 1)).is_none());
    }
}

//! QR codes, as pictures.

use byo_kit::icons::Picture;
use qrcode::{Color, EcLevel, QrCode};

/// Pixels for each square. There are more than on any screen, and twice or four times as many on most, so edges are sharp.
const PIXELS: usize = 8;
/// How much light there has to be around it, in squares. Cameras need that.
const QUIET: usize = 4;
/// Longer ones have such small squares that a camera can't read them from a screen.
const LONGEST: usize = 600;
/// About how wide it is on the screen
const WIDTH: usize = 264;

pub struct Code {
    pub picture: Picture,
    /// How wide it should be on the screen, so that each square is a whole number of pixels
    pub width: usize,
}

/// How many squares are next to each other, and which are dark, row after row
pub fn squares(text: &str) -> Option<(usize, Vec<bool>)> {
    if text.is_empty() || text.len() > LONGEST {
        return None;
    }
    let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M).ok()?;
    let dark = code.to_colors().into_iter().map(|c| c == Color::Dark);
    Some((code.width(), dark.collect()))
}

/// It is always dark on light, also in a dark window, as many cameras can't read it otherwise.
pub fn draw(text: &str) -> Option<Code> {
    let (squares, dark) = squares(text)?;
    let all = squares + 2 * QUIET;
    let is_dark = |x: usize, y: usize| {
        let (Some(x), Some(y)) = (x.checked_sub(QUIET), y.checked_sub(QUIET)) else {
            return false;
        };
        x < squares && y < squares && dark[y * squares + x]
    };
    let side = all * PIXELS;
    let mut rgba = Vec::with_capacity(side * side * 4);
    for y in 0..side {
        for x in 0..side {
            let light = if is_dark(x / PIXELS, y / PIXELS) {
                0
            } else {
                255
            };
            rgba.extend([light, light, light, 255]);
        }
    }
    let side = u32::try_from(side).ok()?;
    Some(Code {
        picture: Picture {
            width: side,
            height: side,
            rgba,
        },
        width: all * (WIDTH / all).clamp(3, 6),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_on_light_with_space_around() {
        let code = draw("byo1:abc").unwrap();
        let side = code.picture.width as usize;
        assert_eq!(code.picture.rgba.len(), side * side * 4);
        let light = |x: usize, y: usize| code.picture.rgba[(y * PIXELS * side + x * PIXELS) * 4];
        let all = side / PIXELS;
        for i in 0..all {
            for j in 0..QUIET {
                let edges = [light(i, j), light(j, i), light(i, all - 1 - j)];
                assert_eq!(edges, [255; 3]);
            }
        }
        // The corner of the first large square
        assert_eq!((light(QUIET, QUIET), light(QUIET + 1, QUIET + 1)), (0, 255));
        assert_eq!(code.width % all, 0);
        assert!(code.width <= WIDTH);
    }

    #[test]
    fn not_everything_fits() {
        assert!(draw("").is_none());
        assert!(draw(&"a".repeat(LONGEST)).is_some());
        assert!(draw(&"a".repeat(LONGEST + 1)).is_none());
    }
}

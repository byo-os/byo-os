//! Squares behind pictures that one can see through, and which pictures need them.
//!
//! They are a small tile that is repeated by the compositor, over a color of the theme. So they cost
//! nothing, however large the picture is, and fit light and dark.

use byo::Prop;

use crate::icons::Picture;
use crate::out::{Image, SharedOut, val};

/// The color below them. The tile only makes it darker or lighter.
pub const CLASS: &str = "bg-control";

/// Pixels of a square of the tile. As there are more than on the screen, they are sharp on any.
const SQUARE: u32 = 32;

/// How much gray is on one square, and on the next one. Neither is white, or white pictures couldn't be seen.
const GRAY: [u8; 2] = [24, 76];

/// How many pixels are looked at to find out how well a thumbnail can be seen
const SAMPLES: usize = 16 * 1024;

/// Below this, all that is there are some lines.
const LITTLE: f64 = 0.2;

/// Above this, it is a shape such as that of an icon, whose edge one sees even if most of it is as dark as what is behind.
const MUCH: f64 = 0.5;

/// The tile, which has to be uploaded only once
pub fn tile() -> Picture {
    let side = 2 * SQUARE;
    let pixels = (0..side).flat_map(|y| (0..side).map(move |x| (x / SQUARE + y / SQUARE) % 2));
    Picture {
        width: side,
        height: side,
        rgba: pixels
            .flat_map(|odd| [128, 128, 128, GRAY[odd as usize]])
            .collect(),
    }
}

/// The tile of a program that shows such pictures, once it needs it
#[derive(Default)]
pub struct Checks(Option<Image>);

impl Checks {
    /// How a view shows squares that are `side` wide, on all of it
    pub fn props(&mut self, out: &SharedOut, side: f64) -> [Prop; 2] {
        let image = self.0.get_or_insert_with(|| out.lock().upload(&tile()));
        let density = f64::from(SQUARE) / side.max(0.1);
        [
            image.dense_prop("background-image", density),
            val("background-image-repeat", "tile"),
        ]
    }
}

/// Whether one can see through more than a few pixels at the edge of a picture
pub fn is_see_through(picture: &Picture) -> bool {
    let pixels = picture.rgba.as_chunks::<4>().0;
    let count = pixels.iter().filter(|p| p[3] < 250).count();
    count * 1000 > pixels.len()
}

/// Whether hardly anything of a small picture could be seen on something light or something dark: it is
/// mostly transparent, or all that there is has nearly the same color as that.
pub fn is_hard_to_see(picture: &Picture) -> bool {
    let pixels = picture.rgba.as_chunks::<4>().0;
    // Odd, so that it isn't always the same columns
    let step = (pixels.len() / SAMPLES) | 1;
    let (mut all, mut covered, mut on_light, mut on_dark) = (0.0, 0.0, 0.0, 0.0);
    for [r, g, b, alpha] in pixels.iter().step_by(step) {
        let part = f64::from(*alpha) / 255.0;
        all += 1.0;
        covered += part;
        if *r.min(g).min(b) < 190 {
            on_light += part;
        }
        if *r.max(g).max(b) > 90 {
            on_dark += part;
        }
    }
    if all == 0.0 || covered >= 0.98 * all {
        return false;
    }
    let seen = f64::min(on_light, on_dark) / f64::max(covered, 0.001);
    match covered / all {
        ..LITTLE => true,
        ..MUCH => seen < 0.25,
        _ => seen < 0.03,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 100 by 100 pixels, of which the first ones have a color, and the next ones another one
    fn picture(parts: &[(usize, [u8; 4])]) -> Picture {
        let pixels = parts.iter().flat_map(|(count, color)| vec![*color; *count]);
        let mut rgba: Vec<u8> = pixels.flatten().collect();
        rgba.resize(100 * 100 * 4, 0);
        Picture {
            width: 100,
            height: 100,
            rgba,
        }
    }

    const WHITE: [u8; 4] = [255; 4];
    const BLACK: [u8; 4] = [0, 0, 0, 255];
    const BLUE: [u8; 4] = [20, 60, 230, 255];

    #[test]
    fn which_pictures_are_hard_to_see() {
        // Thin lines
        assert!(is_hard_to_see(&picture(&[(1200, BLUE)])));
        assert!(is_hard_to_see(&picture(&[])));
        // Logos that are white or black
        assert!(is_hard_to_see(&picture(&[(4000, WHITE)])));
        assert!(is_hard_to_see(&picture(&[(4000, BLACK)])));
        assert!(is_hard_to_see(&picture(&[(7800, WHITE)])));
        // Icons, also dark ones with something light in them
        assert!(!is_hard_to_see(&picture(&[(4000, BLUE)])));
        assert!(!is_hard_to_see(&picture(&[(7000, BLACK), (800, WHITE)])));
        // Photos
        assert!(!is_hard_to_see(&picture(&[(10_000, WHITE)])));
        assert!(!is_hard_to_see(&picture(&[(10_000, BLACK)])));
    }

    #[test]
    fn what_one_can_see_through() {
        assert!(!is_see_through(&picture(&[(10_000, WHITE)])));
        assert!(!is_see_through(&picture(&[(9_995, WHITE)])));
        assert!(is_see_through(&picture(&[(9_000, WHITE)])));
        assert!(is_see_through(&picture(&[(10_000, [9, 9, 9, 128])])));
    }

    #[test]
    fn squares_have_the_size_that_was_asked_for() {
        let (out, take) = crate::out::test_out();
        let mut checks = Checks::default();
        let props = checks.props(&out, 8.0);
        assert_eq!(props[0], val("background-image", "$img(1 @4.000x)"));
        assert!(take().contains("s=64,v=64"));
        let props = checks.props(&out, 4.0);
        assert_eq!(props[0], val("background-image", "$img(1 @8.000x)"));
        assert_eq!(take(), "");
    }
}

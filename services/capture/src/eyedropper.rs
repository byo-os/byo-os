//! Taking a color from the screen, for `?color`. Whoever asks gets that color, and nothing else of the picture.

use byo_kit::icons::Picture;

use crate::geometry::{Point, Rect};
use crate::picture::Shared;

/// How many pixels the magnifier shows in each direction. The one that counts is in the middle.
const ACROSS: u32 = 15;
/// How large each is
const ENLARGED: u32 = 8;

/// How large the magnifier is
pub const SIDE: u32 = ACROSS * ENLARGED;

const LINE: [u8; 3] = [128, 128, 128];

pub type Color = [u8; 3];

pub fn hex([r, g, b]: Color) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// What was on the screen when someone has asked
#[derive(Debug, PartialEq)]
pub struct Screen {
    /// Blue, green, red and something that doesn't matter
    pixels: Vec<u8>,
    size: (u32, u32),
    scale: f64,
    /// Where the picture begins. With several screens, some can be to the left of the main one.
    corner: Point,
}

impl Screen {
    pub fn read(shared: &Shared, corner: Point) -> std::io::Result<Self> {
        Ok(Self {
            pixels: shared.pixels()?,
            size: (shared.width, shared.height),
            scale: shared.scale,
            corner,
        })
    }

    /// The pixel below a point
    pub fn pixel(&self, at: Point) -> (u32, u32) {
        let side = |at: f64, size: u32| (at * self.scale).clamp(0.0, f64::from(size - 1)) as u32;
        let (x, y) = (at.x - self.corner.x, at.y - self.corner.y);
        (side(x, self.size.0), side(y, self.size.1))
    }

    fn color(&self, x: i64, y: i64) -> Option<Color> {
        let (width, height) = (i64::from(self.size.0), i64::from(self.size.1));
        if !(0..width).contains(&x) || !(0..height).contains(&y) {
            return None;
        }
        let at = usize::try_from(y * width + x).ok()? * 4;
        let pixel = self.pixels.get(at..at + 3)?;
        Some([pixel[2], pixel[1], pixel[0]])
    }

    pub fn color_at(&self, at: Point) -> Color {
        let (x, y) = self.pixel(at);
        self.color(x.into(), y.into()).unwrap_or_default()
    }

    /// The pixels around a point, each as a square with a line around the one in the middle. There is nothing beyond
    /// the edge of the screen.
    pub fn magnified(&self, at: Point) -> Picture {
        let (x, y) = self.pixel(at);
        let middle = ACROSS / 2;
        let light = self.color_at(at).iter().map(|c| u32::from(*c)).sum::<u32>() > 380;
        let frame = if light { [0, 0, 0] } else { [255, 255, 255] };
        let color = |i: u32| {
            let (left, top) = (i % SIDE, i / SIDE);
            let (column, row) = (left / ENLARGED, top / ENLARGED);
            let is_edge = |at: u32| at.is_multiple_of(ENLARGED) || at % ENLARGED == ENLARGED - 1;
            if (column, row) == (middle, middle) && (is_edge(left) || is_edge(top)) {
                return frame;
            }
            let from = |at: u32, step: u32| i64::from(at) + i64::from(step) - i64::from(middle);
            self.color(from(x, column), from(y, row)).unwrap_or(LINE)
        };
        let pixels = (0..SIDE * SIDE).map(color);
        Picture {
            width: SIDE,
            height: SIDE,
            rgba: pixels.flat_map(|[r, g, b]| [r, g, b, 255]).collect(),
        }
    }

    /// Some pixels to the side, for the arrow keys
    pub fn step(&self, at: Point, (x, y): (f64, f64), screen: &Rect) -> Point {
        let (left, top) = self.pixel(at);
        // The middle of the pixel, so that rounding doesn't matter
        let side = |pixel: u32, by: f64, most: f64| {
            ((f64::from(pixel) + by + 0.5) / self.scale).clamp(0.0, (most - 0.01).max(0.0))
        };
        Point {
            x: self.corner.x + side(left, x, screen.width),
            y: self.corner.y + side(top, y, screen.height),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 4 × 2 pixels, for a screen of 2 × 1. Red says where they are.
    fn screen() -> Screen {
        Screen {
            pixels: (0..8).flat_map(|i| [1, 2, i * 10, 0]).collect(),
            size: (4, 2),
            scale: 2.0,
            corner: Point::default(),
        }
    }

    fn p(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    #[test]
    fn the_pixel_below_the_pointer() {
        let screen = screen();
        assert_eq!(screen.color_at(p(0.0, 0.0)), [0, 2, 1]);
        assert_eq!(screen.color_at(p(1.6, 0.5)), [70, 2, 1]);
        assert_eq!(screen.color_at(p(99.0, -5.0)), [30, 2, 1]);
        assert_eq!(hex(screen.color_at(p(1.6, 0.5))), "#460201");
    }

    #[test]
    fn a_screen_to_the_left_of_the_main_one() {
        let screen = Screen {
            corner: p(-2.0, 0.0),
            ..screen()
        };
        assert_eq!(screen.color_at(p(-2.0, 0.0)), [0, 2, 1]);
        let area = Rect {
            x: -2.0,
            ..Rect::of_screen((2.0, 1.0))
        };
        let at = screen.step(p(-2.0, 0.0), (1.0, 0.0), &area);
        assert_eq!(at, p(-1.25, 0.25));
    }

    #[test]
    fn it_shows_what_is_around() {
        let picture = screen().magnified(p(0.5, 0.0));
        let at = |column: u32, row: u32, inner: u32| {
            let (x, y) = (column * ENLARGED + inner, row * ENLARGED + inner);
            let i = (y * SIDE + x) as usize * 4;
            <[u8; 4]>::try_from(&picture.rgba[i..i + 4]).unwrap()
        };
        assert_eq!(picture.rgba.len() as u32, SIDE * SIDE * 4);
        assert_eq!(at(7, 7, 3), [10, 2, 1, 255]);
        assert_eq!(at(7, 7, 0), [255; 4], "the frame");
        assert_eq!(at(8, 8, 3), [60, 2, 1, 255]);
        assert_eq!(at(7, 6, 3), [128, 128, 128, 255], "above the screen");
    }

    #[test]
    fn keys_move_by_a_pixel() {
        let (pixels, area) = (screen(), Rect::of_screen((2.0, 1.0)));
        let at = pixels.step(p(0.1, 0.1), (1.0, 0.0), &area);
        assert_eq!(pixels.pixel(at), (1, 0));
        let at = pixels.step(at, (10.0, 1.0), &area);
        assert_eq!(pixels.pixel(at), (3, 1));
        let at = pixels.step(at, (-1.0, -10.0), &area);
        assert_eq!(pixels.pixel(at), (2, 0));
    }
}

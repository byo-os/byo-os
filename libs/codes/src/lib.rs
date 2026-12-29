//! Finds and reads QR codes in pictures, such as those of a camera. What is in one is only data that anyone may have printed:
//! [`meaning`] says what can be done with it, but nothing should happen before someone has chosen that.

mod meaning;

use std::panic::{AssertUnwindSafe, catch_unwind};

use rqrr::PreparedImage;

pub use meaning::{Meaning, meaning};

/// In bytes. More fits only into codes that hardly any camera can read.
pub const LONGEST: usize = 2048;

/// Larger pictures are made smaller, as it takes too long otherwise.
const MOST: usize = 1280;

/// The smallest codes have 21 squares on each side.
const FEWEST: usize = 21;

#[derive(Debug, Clone, PartialEq)]
pub struct Code {
    pub text: String,
    /// About where it is in the picture, in pixels: its top left corner, and then clockwise. If the code is turned, so are these.
    pub corners: [(f32, f32); 4],
}

impl Code {
    /// The box around it: left, top, right and bottom
    pub fn bounds(&self) -> [f32; 4] {
        let [xs, ys] = [self.corners.map(|c| c.0), self.corners.map(|c| c.1)];
        let least = |all: [f32; 4]| all.into_iter().fold(f32::INFINITY, f32::min);
        let most = |all: [f32; 4]| all.into_iter().fold(f32::NEG_INFINITY, f32::max);
        [least(xs), least(ys), most(xs), most(ys)]
    }

    pub fn middle(&self) -> (f32, f32) {
        let [left, top, right, bottom] = self.bounds();
        ((left + right) / 2.0, (top + bottom) / 2.0)
    }
}

/// All codes in a picture with text in them. `gray` has one byte for each pixel, black is 0, and there are `stride` of them from
/// one row to the next. It takes some milliseconds, so this belongs into a thread.
pub fn find(gray: &[u8], width: usize, height: usize, stride: usize) -> Vec<Code> {
    let is_whole = stride >= width
        && height > 0
        && (stride
            .checked_mul(height - 1)
            .and_then(|n| n.checked_add(width)))
        .is_some_and(|all| gray.len() >= all);
    if width.min(height) < FEWEST || !is_whole {
        return Vec::new();
    }
    let picture = Picture::new(gray, width, height, stride);
    // Some are light on dark. Noise and blurry edges matter less if it is smaller.
    let mut found = picture.read();
    if found.is_empty() {
        let half = picture.half();
        if half.width.min(half.height) >= FEWEST {
            found = half.read();
        }
    }
    let scale = |all: usize, now: usize| all as f32 / now as f32;
    let (right, down) = (scale(width, picture.width), scale(height, picture.height));
    for corner in found.iter_mut().flat_map(|c| &mut c.corners) {
        *corner = (corner.0 * right, corner.1 * down);
    }
    found
}

struct Picture {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
    /// How many pixels of the first one are next to each other in one of these
    step: f32,
}

impl Picture {
    /// Not larger than [`MOST`]
    fn new(gray: &[u8], width: usize, height: usize, stride: usize) -> Self {
        let rows = gray.chunks(stride).take(height);
        let mut picture = Self {
            width,
            height,
            pixels: rows.flat_map(|row| &row[..width]).copied().collect(),
            step: 1.0,
        };
        while picture.width.max(picture.height) >= 2 * MOST {
            picture = picture.half();
        }
        let longest = picture.width.max(picture.height);
        if longest > MOST {
            let part = |all: usize| (all * MOST / longest).max(1);
            picture = picture.scaled(part(picture.width), part(picture.height));
        }
        picture.step = 1.0;
        picture
    }

    /// Each pixel is the average of four.
    fn half(&self) -> Self {
        let (width, height) = (self.width / 2, self.height / 2);
        let mut pixels = Vec::with_capacity(width * height);
        for y in 0..height {
            let up = &self.pixels[2 * y * self.width..][..2 * width];
            let down = &self.pixels[(2 * y + 1) * self.width..][..2 * width];
            for (up, down) in up.chunks_exact(2).zip(down.chunks_exact(2)) {
                let sum: u32 = up.iter().chain(down).map(|p| u32::from(*p)).sum();
                pixels.push((sum / 4) as u8);
            }
        }
        Self {
            width,
            height,
            pixels,
            step: self.step * 2.0,
        }
    }

    /// A bit smaller, but by less than half
    fn scaled(&self, width: usize, height: usize) -> Self {
        // Which two are next to each new one, and how much the second one counts, of 256
        let steps = |all: usize, new: usize| -> Vec<(usize, usize, u32)> {
            let ratio = all as f32 / new as f32;
            let step = |i: usize| {
                let at = ((i as f32 + 0.5) * ratio - 0.5).max(0.0);
                let first = (at as usize).min(all - 1);
                let share = ((at - first as f32) * 256.0).clamp(0.0, 256.0) as u32;
                (first, (first + 1).min(all - 1), share)
            };
            (0..new).map(step).collect()
        };
        let columns = steps(self.width, width);
        let mut pixels = Vec::with_capacity(width * height);
        for (up, down, below) in steps(self.height, height) {
            let up = &self.pixels[up * self.width..][..self.width];
            let down = &self.pixels[down * self.width..][..self.width];
            for (left, right, beside) in &columns {
                let mix = |row: &[u8]| {
                    u32::from(row[*left]) * (256 - beside) + u32::from(row[*right]) * beside
                };
                pixels.push(((mix(up) * (256 - below) + mix(down) * below) >> 16) as u8);
            }
        }
        Self {
            width,
            height,
            pixels,
            step: self.step,
        }
    }

    /// Those that are dark on light, or else those that are light on dark
    fn read(&self) -> Vec<Code> {
        let found = self.read_as(false);
        match found.is_empty() {
            true => self.read_as(true),
            false => found,
        }
    }

    fn read_as(&self, is_inverted: bool) -> Vec<Code> {
        let flip = if is_inverted { 255 } else { 0 };
        let read = || {
            let pixel = |x: usize, y: usize| self.pixels[y * self.width + x] ^ flip;
            let mut picture = PreparedImage::prepare_from_greyscale(self.width, self.height, pixel);
            let grids = picture.detect_grids();
            let codes = grids.iter().filter_map(|grid| {
                let (_, text) = grid.decode().ok()?;
                let corners = grid.bounds.map(|p| {
                    let at = |n: i32| n as f32 * self.step;
                    (at(p.x), at(p.y))
                });
                is_text(&text).then_some(Code { text, corners })
            });
            codes.collect()
        };
        // It asserts some things about shapes that a strange picture can break.
        catch_unwind(AssertUnwindSafe(read)).unwrap_or_default()
    }
}

/// Whether it is something that others can work with
fn is_text(text: &str) -> bool {
    let is_odd = |c: char| c.is_control() && !matches!(c, '\n' | '\r' | '\t');
    !text.is_empty() && text.len() <= LONGEST && !text.contains(is_odd)
}

#[cfg(test)]
mod tests;

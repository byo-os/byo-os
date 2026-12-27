//! Pictures in memory, and what is done to all of one at once.

use std::collections::VecDeque;

/// Red, green, blue and alpha, which the others aren't multiplied by
pub type Color = [u8; 4];

pub const CLEAR: Color = [0; 4];
pub const WHITE: Color = [255; 4];
pub const BLACK: Color = [0, 0, 0, 255];

/// A picture can't have more than that, in one direction and altogether.
pub const MOST_SIDE: u32 = 16_384;
pub const MOST_PIXELS: u64 = 64_000_000;

/// Whether there can be a picture of this size
pub fn can_be(width: u32, height: u32) -> bool {
    let sides = 1..=MOST_SIDE;
    let pixels = u64::from(width) * u64::from(height);
    sides.contains(&width) && sides.contains(&height) && pixels <= MOST_PIXELS
}

/// Whole pixels, without the ones at `right` and `bottom`. It can be empty, or outside of a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Area {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub const fn sized(left: i32, top: i32, width: i32, height: i32) -> Self {
        Self::new(left, top, left + width, top + height)
    }

    /// All pixels between two, with both of them
    pub fn between(a: (i32, i32), b: (i32, i32)) -> Self {
        Self::new(
            a.0.min(b.0),
            a.1.min(b.1),
            a.0.max(b.0) + 1,
            a.1.max(b.1) + 1,
        )
    }

    /// All pixels that something with these edges is on
    pub fn around(left: f64, top: f64, right: f64, bottom: f64) -> Self {
        let whole = |n: f64| n.clamp(-1e6, 1e6) as i32;
        Self::new(
            whole(left.floor()),
            whole(top.floor()),
            whole(right.ceil()),
            whole(bottom.ceil()),
        )
    }

    pub fn width(&self) -> i32 {
        (self.right - self.left).max(0)
    }

    pub fn height(&self) -> i32 {
        (self.bottom - self.top).max(0)
    }

    pub fn is_empty(&self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }

    /// How many pixels it has
    pub fn count(&self) -> usize {
        self.width() as usize * self.height() as usize
    }

    pub fn has(&self, x: i32, y: i32) -> bool {
        (self.left..self.right).contains(&x) && (self.top..self.bottom).contains(&y)
    }

    pub fn moved(&self, x: i32, y: i32) -> Self {
        Self::new(self.left + x, self.top + y, self.right + x, self.bottom + y)
    }

    /// With so much more around it
    pub fn grown(&self, by: i32) -> Self {
        Self::new(
            self.left - by,
            self.top - by,
            self.right + by,
            self.bottom + by,
        )
    }

    pub fn common(&self, other: &Self) -> Self {
        Self::new(
            self.left.max(other.left),
            self.top.max(other.top),
            self.right.min(other.right),
            self.bottom.min(other.bottom),
        )
    }

    /// The smallest one that has both in it
    pub fn with(&self, other: &Self) -> Self {
        if self.is_empty() {
            return *other;
        }
        if other.is_empty() {
            return *self;
        }
        Self::new(
            self.left.min(other.left),
            self.top.min(other.top),
            self.right.max(other.right),
            self.bottom.max(other.bottom),
        )
    }
}

/// `part` of 255
fn times(a: u32, part: u32) -> u32 {
    (a * part + 127) / 255
}

/// Put a color on another one. `cover` says how much of the pixel it is on.
pub fn mix(below: Color, color: Color, cover: u8) -> Color {
    let alpha = times(color[3].into(), cover.into());
    match alpha {
        0 => return below,
        255 => return color,
        _ => {}
    }
    // What is left of the one below
    let rest = times(below[3].into(), 255 - alpha);
    let all = alpha + rest;
    let part = |i: usize| {
        ((u32::from(color[i]) * alpha + u32::from(below[i]) * rest + all / 2) / all) as u8
    };
    [part(0), part(1), part(2), all as u8]
}

/// Take a part of a pixel away, so that one sees through it.
pub fn rub(below: Color, cover: u8) -> Color {
    match times(below[3].into(), 255 - u32::from(cover)) {
        0 => CLEAR,
        alpha => [below[0], below[1], below[2], alpha as u8],
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    /// Row by row
    pub pixels: Vec<Color>,
}

impl Image {
    pub fn new(width: u32, height: u32, color: Color) -> Self {
        Self {
            width,
            height,
            pixels: vec![color; width as usize * height as usize],
        }
    }

    /// `None` if there aren't as many bytes as there should be, or too many.
    pub fn from_bytes(width: u32, height: u32, bytes: &[u8]) -> Option<Self> {
        let (pixels, rest) = bytes.as_chunks::<4>();
        let is_whole = pixels.len() == width as usize * height as usize && rest.is_empty();
        (is_whole && can_be(width, height)).then(|| Self {
            width,
            height,
            pixels: pixels.to_vec(),
        })
    }

    pub fn bytes(&self) -> &[u8] {
        self.pixels.as_flattened()
    }

    pub fn area(&self) -> Area {
        Area::new(0, 0, self.width as i32, self.height as i32)
    }

    /// Where a pixel is in the list. It has to be in the picture.
    pub fn index(&self, x: i32, y: i32) -> usize {
        y as usize * self.width as usize + x as usize
    }

    pub fn get(&self, x: i32, y: i32) -> Option<Color> {
        let is_there = self.area().has(x, y);
        is_there.then(|| self.pixels[self.index(x, y)])
    }

    pub fn is_opaque(&self) -> bool {
        self.pixels.iter().all(|p| p[3] == 255)
    }

    /// Nothing that one can see through any more
    pub fn flat(mut self, behind: Color) -> Self {
        for pixel in &mut self.pixels {
            *pixel = mix(behind, *pixel, 255);
        }
        self
    }

    /// A part of it, with `around` where it has nothing
    pub fn part(&self, area: Area, around: Color) -> Self {
        let mut new = Self::new(area.width() as u32, area.height() as u32, around);
        let common = area.common(&self.area());
        if common.is_empty() {
            return new;
        }
        let length = common.width() as usize;
        for y in common.top..common.bottom {
            let from = self.index(common.left, y);
            let to = new.index(common.left - area.left, y - area.top);
            new.pixels[to..to + length].copy_from_slice(&self.pixels[from..from + length]);
        }
        new
    }

    pub fn flipped(mut self, is_sideways: bool) -> Self {
        let width = self.width as usize;
        match is_sideways {
            true => self.pixels.chunks_exact_mut(width).for_each(<[_]>::reverse),
            false => {
                // Backwards, and then each row the right way round again
                self.pixels.reverse();
                self.pixels.chunks_exact_mut(width).for_each(<[_]>::reverse);
            }
        }
        self
    }

    /// Turn it by 90 degrees.
    pub fn turned(&self, is_right: bool) -> Self {
        let (width, height) = (self.height, self.width);
        let mut pixels = Vec::with_capacity(self.pixels.len());
        for y in 0..height as i32 {
            for x in 0..width as i32 {
                let (from_x, from_y) = match is_right {
                    true => (y, width as i32 - 1 - x),
                    false => (height as i32 - 1 - y, x),
                };
                pixels.push(self.pixels[self.index(from_x, from_y)]);
            }
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    pub fn inverted(mut self) -> Self {
        for [r, g, b, _] in &mut self.pixels {
            (*r, *g, *b) = (255 - *r, 255 - *g, 255 - *b);
        }
        self
    }

    /// Larger or smaller. Without `is_smooth`, pixels stay as they are, and only become more or fewer.
    pub fn resized(&self, width: u32, height: u32, is_smooth: bool) -> Self {
        if (width, height) == (self.width, self.height) {
            return self.clone();
        }
        match is_smooth {
            true => self.resampled(width, height),
            false => self.repeated(width, height),
        }
    }

    fn repeated(&self, width: u32, height: u32) -> Self {
        let from = |to: u32, new: u32, old: u32| {
            let at = (f64::from(to) + 0.5) * f64::from(old) / f64::from(new);
            (at as u32).min(old - 1) as i32
        };
        let columns: Vec<i32> = (0..width).map(|x| from(x, width, self.width)).collect();
        let rows = (0..height).map(|y| from(y, height, self.height));
        let pixels = rows.flat_map(|y| {
            let start = self.index(0, y);
            columns
                .iter()
                .map(move |x| self.pixels[start + *x as usize])
        });
        Self {
            width,
            height,
            pixels: pixels.collect(),
        }
    }

    fn resampled(&self, width: u32, height: u32) -> Self {
        let columns = shares(self.width, width);
        let rows = shares(self.height, height);
        let across = |y: usize| -> Vec<[f32; 4]> {
            let start = y * self.width as usize;
            let row = &self.pixels[start..start + self.width as usize];
            let sum = |(from, parts): &(usize, Vec<f32>)| {
                let mut sum = [0.0_f32; 4];
                for (pixel, part) in row[*from..].iter().zip(parts) {
                    // Colors count as much as one sees of them.
                    let alpha = f32::from(pixel[3]) / 255.0 * part;
                    (0..3).for_each(|i| sum[i] += f32::from(pixel[i]) * alpha);
                    sum[3] += alpha;
                }
                sum
            };
            columns.iter().map(sum).collect()
        };
        // Only the rows that are needed at a time
        let mut ready: VecDeque<(usize, Vec<[f32; 4]>)> = VecDeque::new();
        let mut pixels = Vec::with_capacity(width as usize * height as usize);
        for (from, parts) in &rows {
            while ready.front().is_some_and(|(y, _)| y < from) {
                ready.pop_front();
            }
            let next = ready.back().map_or(*from, |(y, _)| y + 1);
            ready.extend((next..from + parts.len()).map(|y| (y, across(y))));
            for x in 0..width as usize {
                let mut sum = [0.0_f32; 4];
                for ((_, row), part) in ready.iter().zip(parts) {
                    (0..4).for_each(|i| sum[i] += row[x][i] * part);
                }
                let alpha = sum[3];
                pixels.push(match alpha > 0.001 {
                    true => [
                        sum[0] / alpha,
                        sum[1] / alpha,
                        sum[2] / alpha,
                        alpha * 255.0,
                    ]
                    .map(|n| n.round() as u8),
                    false => CLEAR,
                });
            }
        }
        Self {
            width,
            height,
            pixels,
        }
    }
}

/// How much each of the old pixels in a line is a part of each new one: the first one, and the shares from there on
fn shares(old: u32, new: u32) -> Vec<(usize, Vec<f32>)> {
    let ratio = f64::from(old) / f64::from(new);
    let reach = ratio.max(1.0);
    let of = |at: u32| {
        let middle = (f64::from(at) + 0.5) * ratio - 0.5;
        let last = f64::from(old - 1);
        let from = (middle - reach).ceil().clamp(0.0, last);
        let to = (middle + reach).floor().clamp(from, last);
        let count = (to - from) as usize + 1;
        let share = |i: usize| (1.0 - ((from + i as f64) - middle).abs() / reach).max(0.0);
        let sum: f64 = (0..count).map(share).sum();
        let parts = match sum > 0.0 {
            true => (0..count).map(|i| (share(i) / sum) as f32).collect(),
            false => vec![1.0 / count as f32; count],
        };
        (from as usize, parts)
    };
    (0..new).map(of).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Color = [255, 0, 0, 255];

    /// A picture with a number in each pixel
    fn numbers(width: u32, height: u32) -> Image {
        let pixels = (0..width * height).map(|i| [i as u8, 0, 0, 255]);
        Image {
            width,
            height,
            pixels: pixels.collect(),
        }
    }

    fn reds(image: &Image) -> Vec<u8> {
        image.pixels.iter().map(|p| p[0]).collect()
    }

    #[test]
    fn areas() {
        let area = Area::between((5, 1), (2, 3));
        assert_eq!(area, Area::new(2, 1, 6, 4));
        assert_eq!((area.width(), area.height(), area.count()), (4, 3, 12));
        assert!(area.has(5, 3) && !area.has(6, 3));
        assert_eq!(Area::default().with(&area), area);
        assert!(area.common(&Area::new(10, 0, 20, 9)).is_empty());
        assert_eq!(Area::around(0.2, -0.5, 1.0, 1.1), Area::new(0, -1, 1, 2));
    }

    #[test]
    fn mixing() {
        assert_eq!(mix(WHITE, BLACK, 0), WHITE);
        assert_eq!(mix(WHITE, BLACK, 255), BLACK);
        assert_eq!(mix(WHITE, BLACK, 128), [127, 127, 127, 255]);
        // On nothing, a color stays as it is.
        assert_eq!(mix(CLEAR, RED, 100), [255, 0, 0, 100]);
        assert_eq!(rub(RED, 255), CLEAR);
        assert_eq!(rub(RED, 55), [255, 0, 0, 200]);
    }

    #[test]
    fn turning() {
        let image = numbers(3, 2);
        assert_eq!(reds(&image.clone().flipped(true)), [2, 1, 0, 5, 4, 3]);
        assert_eq!(reds(&image.clone().flipped(false)), [3, 4, 5, 0, 1, 2]);
        let right = image.turned(true);
        assert_eq!((right.width, right.height), (2, 3));
        assert_eq!(reds(&right), [3, 0, 4, 1, 5, 2]);
        assert_eq!(right.turned(false), image);
    }

    #[test]
    fn parts() {
        let image = numbers(3, 2);
        let part = image.part(Area::new(1, -1, 4, 1), RED);
        assert_eq!(reds(&part), [255, 255, 255, 1, 2, 255]);
        assert_eq!(image.part(image.area(), RED), image);
        assert_eq!(reds(&image.part(Area::new(9, 9, 10, 10), RED)), [255]);
    }

    #[test]
    fn sizes() {
        let image = numbers(2, 1);
        assert_eq!(reds(&image.resized(4, 1, false)), [0, 0, 1, 1]);
        let mut checks = Image::new(4, 4, WHITE);
        for (i, pixel) in checks.pixels.iter_mut().enumerate() {
            if (i / 4 + i % 4) % 2 == 0 {
                *pixel = BLACK;
            }
        }
        let small = checks.resized(2, 2, true);
        assert!(
            small
                .pixels
                .iter()
                .all(|p| (100..156).contains(&p[0]) && p[3] == 255)
        );
        // One color stays one, whatever the size is.
        let plain = Image::new(7, 5, RED);
        assert_eq!(plain.resized(13, 3, true), Image::new(13, 3, RED));
        assert_eq!(plain.resized(1, 1, true), Image::new(1, 1, RED));
        // What one doesn't see doesn't leave a fringe.
        let mut edge = Image::new(2, 1, CLEAR);
        edge.pixels[0] = RED;
        assert!(
            edge.resized(5, 1, true)
                .pixels
                .iter()
                .all(|p| p[3] == 0 || p[0] == 255)
        );
        assert!(can_be(8000, 8000) && !can_be(16_000, 16_000) && !can_be(0, 5));
    }

    #[test]
    fn colors() {
        let image = Image::new(1, 1, [255, 0, 10, 0]);
        assert!(!image.is_opaque());
        assert_eq!(image.clone().flat(WHITE).pixels, [WHITE]);
        assert_eq!(image.inverted().pixels, [[0, 255, 245, 0]]);
        assert!(Image::from_bytes(1, 1, &[1, 2, 3]).is_none());
        assert_eq!(
            Image::from_bytes(1, 1, &[1, 2, 3, 4]).unwrap().bytes(),
            [1, 2, 3, 4]
        );
    }
}

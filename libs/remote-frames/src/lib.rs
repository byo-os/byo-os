//! What both sides of a remote desktop have in common: pictures of a screen that are sent in small parts, what else is
//! said between the two, and what was copied. See `REMOTE-FRAMES.md`.
//!
//! Nothing here trusts what comes from the other side.

pub mod bytes;
pub mod clipboard;
pub mod decoder;
pub mod encoder;
pub mod link;
pub mod memory;
pub mod messages;
pub mod rate;

mod cache;
mod exact;
mod lossy;
mod moves;

#[cfg(test)]
mod tests;

/// Pictures are divided into squares of this size.
pub const TILE: usize = 64;

/// No screen has more pixels, so nobody has to have memory for more.
pub const MOST_PIXELS: usize = 36_000_000;
const LONGEST_SIDE: usize = 16_384;

/// The most that one tile can need before all is compressed
const LARGEST_TILE: usize = 20_000;

/// A part of a picture, in pixels
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

impl Area {
    pub fn new(x: usize, y: usize, width: usize, height: usize) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// What of it is in a picture of this size
    pub fn within(self, width: usize, height: usize) -> Self {
        let (x, y) = (self.x.min(width), self.y.min(height));
        Self {
            x,
            y,
            width: self.width.min(width - x),
            height: self.height.min(height - y),
        }
    }
}

/// Whether there can be a picture of this size
pub fn is_possible(width: usize, height: usize) -> bool {
    let is_side = |side| (1..=LONGEST_SIDE).contains(&side);
    is_side(width) && is_side(height) && width * height <= MOST_PIXELS
}

/// The tiles of a picture, row by row
#[derive(Debug, Clone, Copy, PartialEq)]
struct Grid {
    width: usize,
    height: usize,
}

impl Grid {
    fn columns(self) -> usize {
        self.width.div_ceil(TILE)
    }

    fn rows(self) -> usize {
        self.height.div_ceil(TILE)
    }

    fn count(self) -> usize {
        self.columns() * self.rows()
    }

    /// Where a tile is. Those at the right and at the bottom can be smaller.
    fn area(self, index: usize) -> Area {
        let (x, y) = (index % self.columns() * TILE, index / self.columns() * TILE);
        Area::new(x, y, TILE, TILE).within(self.width, self.height)
    }

    /// How much there can be to decode in a single frame
    fn most_bytes(self) -> usize {
        self.count() * LARGEST_TILE + 65_536
    }
}

/// Copy a part of a picture that is `width` wide.
fn cut_out(pixels: &[u32], width: usize, area: Area) -> Vec<u32> {
    let mut out = Vec::with_capacity(area.width * area.height);
    for y in area.y..area.y + area.height {
        let start = y * width + area.x;
        out.extend_from_slice(&pixels[start..start + area.width]);
    }
    out
}

/// Put it there.
fn put_into(pixels: &mut [u32], width: usize, area: Area, part: &[u32]) {
    for (i, row) in part.chunks_exact(area.width).enumerate() {
        let start = (area.y + i) * width + area.x;
        pixels[start..start + area.width].copy_from_slice(row);
    }
}

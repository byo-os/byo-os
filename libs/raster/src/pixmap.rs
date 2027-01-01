//! Pictures.

use std::cmp::Reverse;

use glam::{IVec2, UVec2};

use crate::region::{IRect, Region};

/// Pixels in memory, `0xAARRGGBB`, whose colors are multiplied by alpha (as light) unless something else is said
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pixmap {
    width: u32,
    height: u32,
    pub pixels: Vec<u32>,
}

impl Pixmap {
    pub fn new(size: UVec2) -> Self {
        Self::from_pixels(size, vec![0; size.x as usize * size.y as usize])
    }

    /// Those that are missing are empty.
    pub fn from_pixels(size: UVec2, mut pixels: Vec<u32>) -> Self {
        pixels.resize(size.x as usize * size.y as usize, 0);
        Self {
            width: size.x,
            height: size.y,
            pixels,
        }
    }

    pub fn size(&self) -> UVec2 {
        UVec2::new(self.width, self.height)
    }

    pub fn rect(&self) -> IRect {
        IRect::new(0, 0, self.width as i32, self.height as i32)
    }

    pub fn row(&self, y: u32) -> &[u32] {
        let start = y as usize * self.width as usize;
        &self.pixels[start..start + self.width as usize]
    }

    pub fn row_mut(&mut self, y: u32) -> &mut [u32] {
        let start = y as usize * self.width as usize;
        &mut self.pixels[start..start + self.width as usize]
    }

    pub fn get(&self, x: i32, y: i32) -> Option<u32> {
        let is_inside = x >= 0 && y >= 0 && x < self.width as i32 && y < self.height as i32;
        is_inside.then(|| self.pixels[y as usize * self.width as usize + x as usize])
    }

    pub fn is_opaque(&self) -> bool {
        self.pixels.iter().all(|p| p >> 24 == 0xff)
    }

    /// Fill `to` with what is `by` away from it. No other memory is needed, as rows go in the order in which none is
    /// written before it is read.
    pub fn shift(&mut self, to: &Region, by: IVec2) {
        let all = self.rect();
        let width = self.width as usize;
        let mut parts: Vec<IRect> = to
            .rects()
            .iter()
            .map(|r| r.intersect(&all).intersect(&all.shifted(by)))
            .filter(|r| !r.is_empty())
            .collect();
        match by.x > 0 {
            true => parts.sort_by_key(|r| Reverse(r.x0)),
            false => parts.sort_by_key(|r| r.x0),
        }
        let bounds = parts.iter().fold(IRect::EMPTY, |a, b| a.union(b));
        let mut copy = |y: i32| {
            for part in parts.iter().filter(|r| r.y0 <= y && y < r.y1) {
                let place = |x: i32, y: i32| y as usize * width + x as usize;
                let from = place(part.x0 - by.x, y - by.y);
                let count = part.width() as usize;
                self.pixels
                    .copy_within(from..from + count, place(part.x0, y));
            }
        };
        match by.y > 0 {
            true => (bounds.y0..bounds.y1).rev().for_each(&mut copy),
            false => (bounds.y0..bounds.y1).for_each(&mut copy),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_overwritten_before_it_is_copied() {
        let size = UVec2::new(16, 12);
        let old = Pixmap::from_pixels(size, (0..16 * 12).collect());
        let mut to = Region::from(IRect::new(1, 2, 9, 11));
        to.add(IRect::new(6, 1, 15, 8));
        for by in [(3, 0), (-3, 0), (0, 2), (0, -2), (4, 3), (-4, 3), (2, -3)] {
            let by = IVec2::from(by);
            let mut new = old.clone();
            new.shift(&to, by);
            for y in 0..12 {
                for x in 0..16 {
                    let is_in = to.touches(&IRect::new(x, y, x + 1, y + 1));
                    let from = old.get(x - by.x, y - by.y).filter(|_| is_in);
                    assert_eq!(new.get(x, y), from.or(old.get(x, y)), "{x} {y} {by}");
                }
            }
        }
    }
}

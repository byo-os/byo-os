//! Which pixels something is on, and how much of each.

use std::collections::VecDeque;

use tiny_skia::{FillRule, Mask, Path, PathBuilder, Rect, Stroke, Transform};

use crate::pixels::{Area, Color, Image, mix};
use crate::sheet::Sheet;

/// How much of each pixel in an area something is on, from 0 to 255
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Cover {
    pub area: Area,
    pub data: Vec<u8>,
}

impl Cover {
    /// The inside of an outline. Without `is_smooth`, each pixel is on or off.
    pub fn of(path: &Path, clip: Area, is_smooth: bool) -> Self {
        let bounds = path.bounds();
        let area = Area::around(
            bounds.left().into(),
            bounds.top().into(),
            bounds.right().into(),
            bounds.bottom().into(),
        );
        let area = area.common(&clip);
        if area.is_empty() {
            return Self::default();
        }
        let Some(mut mask) = Mask::new(area.width() as u32, area.height() as u32) else {
            return Self::default();
        };
        let there = Transform::from_translate(-area.left as f32, -area.top as f32);
        mask.fill_path(path, FillRule::Winding, is_smooth, there);
        Self {
            area,
            data: mask.take(),
        }
    }

    pub fn at(&self, x: i32, y: i32) -> u8 {
        if !self.area.has(x, y) {
            return 0;
        }
        let row = (y - self.area.top) as usize * self.area.width() as usize;
        self.data[row + (x - self.area.left) as usize]
    }

    /// Put a color there, on what was in the picture before the current action.
    pub fn paint(&self, sheet: &mut Sheet, color: Color) {
        sheet.paint(self.area, |x, y, old| mix(old, color, self.at(x, y)));
    }
}

/// What is along a line of some width
pub fn stroke(path: &Path, stroke: &Stroke, clip: Area, is_smooth: bool) -> Cover {
    let outline = path.stroke(stroke, 1.0);
    outline.map_or_else(Cover::default, |path| Cover::of(&path, clip, is_smooth))
}

/// The same for all of a picture, while something is drawn by hand. It can go over the same place again without
/// getting darker.
pub struct Marks {
    width: usize,
    data: Vec<u8>,
}

impl Marks {
    pub fn new(image: &Image) -> Self {
        Self {
            width: image.width as usize,
            data: vec![0; image.pixels.len()],
        }
    }

    /// The place has to be in the picture.
    pub fn at(&self, x: i32, y: i32) -> u8 {
        self.data[y as usize * self.width + x as usize]
    }

    /// `cover` has to be in the picture, too.
    pub fn add(&mut self, cover: &Cover) {
        let Area { left, right, .. } = cover.area;
        let width = (right - left).max(0) as usize;
        if width == 0 {
            return;
        }
        for (y, row) in (cover.area.top..).zip(cover.data.chunks_exact(width)) {
            let start = y as usize * self.width + left as usize;
            for (mark, new) in self.data[start..start + width].iter_mut().zip(row) {
                *mark = (*mark).max(*new);
            }
        }
    }

    /// Whole pixels
    pub fn add_area(&mut self, area: Area) {
        for y in area.top..area.bottom {
            let start = y as usize * self.width;
            self.data[start + area.left as usize..start + area.right as usize].fill(255);
        }
    }
}

/// The pixels of a line between two, one after the other without gaps
pub fn line(from: (i32, i32), to: (i32, i32)) -> Vec<(i32, i32)> {
    let (dx, dy) = ((to.0 - from.0).abs(), -(to.1 - from.1).abs());
    let (sx, sy) = ((to.0 - from.0).signum(), (to.1 - from.1).signum());
    let mut error = dx + dy;
    let (mut x, mut y) = from;
    let mut all = Vec::with_capacity(dx.max(-dy) as usize + 1);
    loop {
        all.push((x, y));
        if (x, y) == to {
            return all;
        }
        let twice = 2 * error;
        if twice >= dy {
            error += dy;
            x += sx;
        }
        if twice <= dx {
            error += dx;
            y += sy;
        }
    }
}

/// The pixels that a square of this size is on, around a point in the picture
pub fn square(at: (f64, f64), size: i32) -> Area {
    let first = |n: f64| match size % 2 {
        0 => n.round() as i32 - size / 2,
        _ => n.floor() as i32 - size / 2,
    };
    Area::sized(first(at.0), first(at.1), size, size)
}

/// All pixels that hang together with this one and have about its color. `tolerance` is how different they can be
/// in each part of it.
pub fn flood(sheet: &Sheet, at: (i32, i32), tolerance: u8) -> Cover {
    let image = sheet.image();
    let area = image.area();
    let Some(color) = image.get(at.0, at.1) else {
        return Cover::default();
    };
    let mut data = vec![0_u8; area.count()];
    let mut found = Area::between(at, at);
    let is_like = |x: i32, y: i32| is_like(image.pixels[image.index(x, y)], color, tolerance);
    let mut waiting = VecDeque::from([at]);
    while let Some((x, y)) = waiting.pop_front() {
        if data[image.index(x, y)] != 0 {
            continue;
        }
        let is_new = |data: &[u8], x: i32, y: i32| data[image.index(x, y)] == 0 && is_like(x, y);
        let (mut left, mut right) = (x, x + 1);
        while left > 0 && is_new(&data, left - 1, y) {
            left -= 1;
        }
        while right < area.right && is_new(&data, right, y) {
            right += 1;
        }
        data[image.index(left, y)..image.index(left, y) + (right - left) as usize].fill(255);
        found = found.with(&Area::new(left, y, right, y + 1));
        for y in [y - 1, y + 1] {
            if !(0..area.bottom).contains(&y) {
                continue;
            }
            let mut was_new = false;
            for x in left..right {
                let is_new = is_new(&data, x, y);
                if is_new && !was_new {
                    waiting.push_back((x, y));
                }
                was_new = is_new;
            }
        }
    }
    Cover { area, data }.cut(found)
}

impl Cover {
    /// Without empty rows and columns around it. `None` if there is nothing at all.
    pub fn tight(self) -> Option<Self> {
        let mut found = Area::default();
        for y in self.area.top..self.area.bottom {
            let is_on = |x: &i32| self.at(*x, y) != 0;
            let mut row = self.area.left..self.area.right;
            if let Some(left) = row.find(is_on) {
                let right = row.rfind(is_on).unwrap_or(left);
                found = found.with(&Area::new(left, y, right + 1, y + 1));
            }
        }
        (!found.is_empty()).then(|| self.cut(found))
    }

    /// Only a part of it, which has to be inside
    fn cut(self, area: Area) -> Self {
        if area == self.area {
            return self;
        }
        let mut data = Vec::with_capacity(area.count());
        for y in area.top..area.bottom {
            data.extend((area.left..area.right).map(|x| self.at(x, y)));
        }
        Self { area, data }
    }
}

pub fn is_like(a: Color, b: Color, tolerance: u8) -> bool {
    // All that one can see through completely is the same.
    if a[3] == 0 && b[3] == 0 {
        return true;
    }
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= tolerance)
}

// Outlines

pub fn rectangle(left: f64, top: f64, right: f64, bottom: f64) -> Option<Rect> {
    Rect::from_ltrb(left as f32, top as f32, right as f32, bottom as f32)
}

/// Lines through all of these points
pub fn through(points: &[(f64, f64)], is_closed: bool) -> Option<Path> {
    let mut path = PathBuilder::new();
    let (first, rest) = points.split_first()?;
    path.move_to(first.0 as f32, first.1 as f32);
    for point in rest {
        path.line_to(point.0 as f32, point.1 as f32);
    }
    if is_closed {
        path.close();
    }
    path.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixels::{BLACK, WHITE};

    #[test]
    fn lines() {
        assert_eq!(line((1, 1), (1, 1)), [(1, 1)]);
        assert_eq!(line((0, 0), (3, 0)), [(0, 0), (1, 0), (2, 0), (3, 0)]);
        assert_eq!(line((2, 2), (0, 0)), [(2, 2), (1, 1), (0, 0)]);
        let steep = line((0, 0), (2, 7));
        assert_eq!((steep.len(), steep.last()), (8, Some(&(2, 7))));
    }

    #[test]
    fn squares() {
        assert_eq!(square((5.9, 5.1), 1), Area::new(5, 5, 6, 6));
        assert_eq!(square((5.9, 5.1), 3), Area::new(4, 4, 7, 7));
        assert_eq!(square((5.9, 5.1), 2), Area::new(5, 4, 7, 6));
    }

    #[test]
    fn insides() {
        let clip = Area::new(0, 0, 10, 10);
        let path = PathBuilder::from_rect(rectangle(2.0, 3.0, 5.0, 4.5).unwrap());
        let cover = Cover::of(&path, clip, true);
        assert_eq!(cover.area, Area::new(2, 3, 5, 5));
        assert_eq!(cover.at(3, 3), 255);
        assert!((100..156).contains(&cover.at(3, 4)));
        assert_eq!(cover.at(5, 3), 0);
        // What is outside of the picture isn't there.
        let path = PathBuilder::from_rect(rectangle(-5.0, -5.0, 2.0, 2.0).unwrap());
        let cover = Cover::of(&path, clip, true);
        assert_eq!(
            (cover.area, cover.data),
            (Area::new(0, 0, 2, 2), vec![255; 4])
        );
        let path = PathBuilder::from_rect(rectangle(20.0, 5.0, 22.0, 6.0).unwrap());
        assert_eq!(Cover::of(&path, clip, true), Cover::default());
    }

    #[test]
    fn marks() {
        let mut marks = Marks::new(&Image::new(4, 3, WHITE));
        marks.add(&Cover {
            area: Area::new(1, 1, 3, 3),
            data: vec![10, 20, 30, 40],
        });
        marks.add(&Cover {
            area: Area::new(2, 1, 3, 2),
            data: vec![5],
        });
        assert_eq!(
            (marks.at(1, 1), marks.at(2, 1), marks.at(2, 2)),
            (10, 20, 40)
        );
        marks.add_area(Area::new(0, 0, 2, 2));
        assert_eq!(
            (marks.at(1, 1), marks.at(0, 0), marks.at(2, 0)),
            (255, 255, 0)
        );
        marks.add(&Cover::default());
    }

    #[test]
    fn floods() {
        // Two rooms with a wall between them
        let mut image = Image::new(7, 5, WHITE);
        for y in 0..5 {
            let at = image.index(3, y);
            image.pixels[at] = BLACK;
        }
        let at = image.index(0, 0);
        image.pixels[at] = [250, 255, 255, 255];
        let sheet = Sheet::new(image, true);
        let cover = flood(&sheet, (1, 1), 0);
        assert_eq!(cover.area, Area::new(0, 0, 3, 5));
        assert_eq!(
            (cover.at(0, 0), cover.at(2, 4), cover.at(3, 0)),
            (0, 255, 0)
        );
        let cover = flood(&sheet, (1, 1), 5);
        assert_eq!(cover.at(0, 0), 255);
        assert_eq!(flood(&sheet, (3, 2), 0).area, Area::new(3, 0, 4, 5));
        assert_eq!(flood(&sheet, (9, 9), 0), Cover::default());
        assert!(is_like([1, 2, 3, 0], [9, 9, 9, 0], 0));
    }
}

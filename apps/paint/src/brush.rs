//! What is drawn by hand: with the pencil, brushes, the airbrush and the eraser.

use tiny_skia::{LineCap, LineJoin, PathBuilder, Stroke};

use crate::pixels::{Area, Color, mix, rub};
use crate::raster::{self, Cover, Marks, is_like};
use crate::sheet::Sheet;
use byo_kit::tr_later;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Brush {
    #[default]
    Round,
    /// Wide in one direction only
    Pen,
    /// One sees through it.
    Marker,
    /// With holes, as on rough paper
    Crayon,
}

impl Brush {
    pub const ALL: [(Self, &'static str, &'static str); 4] = [
        (Self::Round, "round", tr_later!("Brush")),
        (Self::Pen, "pen", tr_later!("Calligraphy Pen")),
        // Translators: A thick pen to draw with
        (Self::Marker, "marker", tr_later!("Marker")),
        (Self::Crayon, "crayon", tr_later!("Crayon")),
    ];
}

/// What a stroke does to the pixels that it goes over
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Way {
    /// Whole pixels in squares
    Pencil(Color),
    Brush(Brush, Color),
    Airbrush(Color),
    /// Paints over everything, or makes holes with `None`.
    Erase(Option<Color>),
    /// Paints only over the first color, with the second one or holes.
    Replace(Color, Option<Color>),
}

pub struct Freehand {
    way: Way,
    size: i32,
    is_smooth: bool,
    marks: Marks,
    last: (f64, f64),
    /// For the airbrush
    chance: Chance,
}

/// Numbers that look random
struct Chance(u64);

impl Chance {
    /// From 0 to 1
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1_u64 << 53) as f64
    }
}

/// How rough the paper is at this place. It is always the same there.
fn grain(x: i32, y: i32) -> u8 {
    let mut n = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    n = (n ^ (n >> 15)).wrapping_mul(0x2C1B_3C6D);
    ((n ^ (n >> 13)) >> 24) as u8
}

/// How much of a color a marker leaves
const MARKER: u32 = 110;

impl Freehand {
    /// Points are in pixels of the picture, and can be between two of them.
    pub fn new(sheet: &Sheet, way: Way, size: i32, is_smooth: bool, at: (f64, f64)) -> Self {
        Self {
            way,
            size: size.max(1),
            is_smooth,
            marks: Marks::new(sheet.image()),
            last: at,
            chance: Chance(0x5EED_CAFE_F00D_1234 ^ u64::from(at.0.to_bits() as u32)),
        }
    }

    pub fn is_airbrush(&self) -> bool {
        matches!(self.way, Way::Airbrush(_))
    }

    /// Go on to there in a line. The first one can be where it begins.
    pub fn draw(&mut self, sheet: &mut Sheet, to: (f64, f64)) {
        let from = std::mem::replace(&mut self.last, to);
        match self.way {
            Way::Airbrush(_) => self.spray(sheet),
            Way::Brush(brush, _) => {
                let cover = self.segment(brush, from, to, sheet.area());
                self.marks.add(&cover);
                self.show(sheet, cover.area);
            }
            Way::Pencil(_) | Way::Erase(_) | Way::Replace(..) => {
                let whole = |p: (f64, f64)| (p.0.floor() as i32, p.1.floor() as i32);
                let rest = (from.0 - from.0.floor(), from.1 - from.1.floor());
                let mut all = Area::default();
                for (x, y) in raster::line(whole(from), whole(to)) {
                    let at = (f64::from(x) + rest.0, f64::from(y) + rest.1);
                    let area = raster::square(at, self.size).common(&sheet.area());
                    if !area.is_empty() {
                        self.marks.add_area(area);
                        all = all.with(&area);
                    }
                }
                self.show(sheet, all);
            }
        }
    }

    /// More drops around the point where it is. This goes on while it is held down.
    pub fn spray(&mut self, sheet: &mut Sheet) {
        let radius = f64::from(self.size) / 2.0;
        let mut all = Area::default();
        for _ in 0..(self.size / 2).clamp(4, 60) {
            // More of them are in the middle.
            let (far, turn) = (self.chance.next() * radius, self.chance.next());
            let (y, x) = (turn * std::f64::consts::TAU).sin_cos();
            let at = (self.last.0 + x * far, self.last.1 + y * far);
            let dot = raster::square(at, 1).common(&sheet.area());
            if !dot.is_empty() {
                self.marks.add_area(dot);
                all = all.with(&dot);
            }
        }
        self.show(sheet, all);
    }

    fn segment(&self, brush: Brush, from: (f64, f64), to: (f64, f64), clip: Area) -> Cover {
        let size = f64::from(self.size);
        if brush == Brush::Pen {
            return self.nib(from, to, clip);
        }
        let mut path = PathBuilder::new();
        path.move_to(from.0 as f32, from.1 as f32);
        path.line_to(to.0 as f32, to.1 as f32);
        let line = Stroke {
            width: size as f32,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        // Where it doesn't move, it is a dot.
        if (from.0 - to.0).abs() + (from.1 - to.1).abs() < 0.01 {
            let r = size / 2.0;
            let rect = raster::rectangle(to.0 - r, to.1 - r, to.0 + r, to.1 + r);
            let dot = rect.and_then(PathBuilder::from_oval);
            return dot.map_or_else(Cover::default, |dot| Cover::of(&dot, clip, self.is_smooth));
        }
        let path = path.finish();
        path.map_or_else(Cover::default, |path| {
            raster::stroke(&path, &line, clip, self.is_smooth)
        })
    }

    /// Between two places of a flat nib that is held at an angle
    fn nib(&self, from: (f64, f64), to: (f64, f64), clip: Area) -> Cover {
        let long = f64::from(self.size) / 2.0 * std::f64::consts::FRAC_1_SQRT_2;
        let corners = [
            (from.0 - long, from.1 + long),
            (from.0 + long, from.1 - long),
            (to.0 + long, to.1 - long),
            (to.0 - long, to.1 + long),
        ];
        // So that there is something even where it moves along the nib
        let thin = Stroke {
            width: (self.size as f32 / 6.0).max(1.0),
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        let Some(path) = raster::through(&corners, true) else {
            return Cover::default();
        };
        let mut edge = raster::stroke(&path, &thin, clip, self.is_smooth);
        let inside = Cover::of(&path, clip, self.is_smooth);
        // The edge goes around the inside, so it is never smaller.
        let width = edge.area.width().max(1) as usize;
        for (y, row) in (edge.area.top..).zip(edge.data.chunks_exact_mut(width)) {
            for (x, cover) in (edge.area.left..).zip(row) {
                *cover = (*cover).max(inside.at(x, y));
            }
        }
        edge
    }

    fn show(&self, sheet: &mut Sheet, area: Area) {
        let marks = &self.marks;
        let way = self.way;
        sheet.paint(area, |x, y, old| {
            let cover = marks.at(x, y);
            if cover == 0 {
                return old;
            }
            let erase = |new: Option<Color>| match new {
                Some(color) => mix(old, color, cover),
                None => rub(old, cover),
            };
            match way {
                Way::Brush(Brush::Marker, color) => {
                    mix(old, color, (u32::from(cover) * MARKER / 255) as u8)
                }
                Way::Brush(Brush::Crayon, color) => {
                    let has_hole = grain(x, y) > 165;
                    mix(old, color, if has_hole { cover / 8 } else { cover })
                }
                Way::Pencil(color) | Way::Brush(_, color) | Way::Airbrush(color) => {
                    mix(old, color, cover)
                }
                Way::Erase(new) => erase(new),
                Way::Replace(only, new) if is_like(old, only, 0) => erase(new),
                Way::Replace(..) => old,
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixels::{BLACK, CLEAR, Image, WHITE};

    const RED: Color = [255, 0, 0, 255];

    fn sheet() -> Sheet {
        Sheet::new(Image::new(30, 20, WHITE), true)
    }

    fn count(sheet: &Sheet, color: Color) -> usize {
        sheet.image().pixels.iter().filter(|p| **p == color).count()
    }

    #[test]
    fn a_pencil() {
        let mut sheet = sheet();
        let mut pencil = Freehand::new(&sheet, Way::Pencil(BLACK), 1, true, (2.5, 2.5));
        pencil.draw(&mut sheet, (2.5, 2.5));
        assert_eq!(count(&sheet, BLACK), 1);
        pencil.draw(&mut sheet, (9.2, 2.9));
        assert_eq!(count(&sheet, BLACK), 8);
        // It can go out of the picture, and back in.
        pencil.draw(&mut sheet, (-20.0, 2.0));
        pencil.draw(&mut sheet, (0.5, 5.5));
        assert_eq!(sheet.image().get(0, 5), Some(BLACK));
    }

    #[test]
    fn brushes() {
        for (brush, ..) in Brush::ALL {
            let mut sheet = sheet();
            let way = Way::Brush(brush, BLACK);
            let mut stroke = Freehand::new(&sheet, way, 6, true, (10.0, 10.0));
            stroke.draw(&mut sheet, (10.0, 10.0));
            assert_ne!(count(&sheet, WHITE), 600, "{brush:?}");
            stroke.draw(&mut sheet, (20.0, 10.0));
            stroke.draw(&mut sheet, (10.0, 10.0));
            let before = sheet.image().clone();
            // Going over it again changes nothing.
            stroke.draw(&mut sheet, (20.0, 10.0));
            assert_eq!(sheet.image(), &before, "{brush:?}");
            assert_eq!(sheet.image().get(29, 19), Some(WHITE));
        }
    }

    #[test]
    fn edges() {
        let mut sheet = sheet();
        let way = Way::Brush(Brush::Round, BLACK);
        Freehand::new(&sheet, way, 7, false, (10.0, 10.0)).draw(&mut sheet, (15.0, 12.0));
        assert_eq!(count(&sheet, WHITE) + count(&sheet, BLACK), 600);
        assert!(count(&sheet, BLACK) > 50);
    }

    #[test]
    fn erasing() {
        let mut sheet = sheet();
        sheet.paint(Area::new(0, 0, 5, 20), |_, _, _| RED);
        sheet.commit();
        let mut eraser = Freehand::new(&sheet, Way::Erase(None), 4, true, (5.0, 5.0));
        eraser.draw(&mut sheet, (5.0, 5.0));
        assert_eq!(count(&sheet, CLEAR), 16);
        sheet.revert();
        // Only one color is replaced.
        let way = Way::Replace(RED, Some(BLACK));
        Freehand::new(&sheet, way, 4, true, (5.0, 5.0)).draw(&mut sheet, (5.0, 5.0));
        assert_eq!((count(&sheet, BLACK), count(&sheet, RED)), (8, 92));
    }

    #[test]
    fn spraying() {
        let mut sheet = sheet();
        let mut spray = Freehand::new(&sheet, Way::Airbrush(BLACK), 12, true, (10.0, 10.0));
        assert!(spray.is_airbrush());
        spray.draw(&mut sheet, (10.0, 10.0));
        let first = count(&sheet, BLACK);
        (0..20).for_each(|_| spray.spray(&mut sheet));
        assert!(first > 0 && count(&sheet, BLACK) > first);
        assert_eq!(sheet.image().get(20, 10), Some(WHITE));
    }
}

//! Lines, curves, rectangles and so on.

use std::f64::consts::FRAC_PI_4;

use tiny_skia::{LineCap, LineJoin, Path, PathBuilder, Stroke};

use crate::pixels::{Area, Color};
use crate::raster::{self, Cover};
use crate::sheet::Sheet;
use byo_kit::tr_later;

/// How large round corners are, in pixels
const CORNER: f64 = 12.0;
/// How far to go for a corner that looks like a part of a circle
const ROUND: f64 = 0.552_284_75;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// From one point to another
    Line,
    /// The same, and up to two points that it bends toward
    Curve,
    Rectangle,
    Rounded,
    Ellipse,
    /// Any number of corners. It is only filled, and the last line only there, once it is `is_done`.
    Polygon,
}

/// Whether a shape has an outline, is filled, or both
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Fill {
    #[default]
    Outline,
    Both,
    Inside,
}

impl Fill {
    pub const ALL: [(Self, &'static str, &'static str); 3] = [
        // Translators: Only the edge of a shape is drawn. A noun
        (Self::Outline, "outline", tr_later!("Outline")),
        (Self::Both, "both", tr_later!("Filled with Outline")),
        // Translators: Shapes are filled and have no outline
        (Self::Inside, "inside", tr_later!("Filled")),
    ];
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub kind: Kind,
    /// In pixels of the picture
    pub points: Vec<(i32, i32)>,
    pub is_done: bool,
    pub width: i32,
    pub fill: Fill,
    pub outline: Color,
    pub inside: Color,
    pub is_smooth: bool,
}

/// Where the pointer goes if Shift is held: lines get steps of 45 degrees, and others are as wide as high.
pub fn straight(kind: Kind, from: (i32, i32), to: (i32, i32)) -> (i32, i32) {
    let (x, y) = (to.0 - from.0, to.1 - from.1);
    let long = x.abs().max(y.abs());
    if matches!(kind, Kind::Rectangle | Kind::Rounded | Kind::Ellipse) {
        let sign = |n: i32| if n < 0 { -1 } else { 1 };
        return (from.0 + long * sign(x), from.1 + long * sign(y));
    }
    let steps = (f64::from(y).atan2(f64::from(x)) / FRAC_PI_4).round() as i32;
    let (x, y) = match steps.rem_euclid(4) {
        0 => (x, 0),
        2 => (0, y),
        _ => (long * x.signum(), long * y.signum()),
    };
    (from.0 + x, from.1 + y)
}

fn middle(point: (i32, i32)) -> (f64, f64) {
    (f64::from(point.0) + 0.5, f64::from(point.1) + 0.5)
}

impl Shape {
    /// Put it into the picture, in place of what the current action has drawn so far.
    pub fn draw(&self, sheet: &mut Sheet) {
        sheet.revert();
        for (cover, color) in self.covers(sheet.area()) {
            // Each is on top of the one before, but `paint` only knows what was there at first.
            match self.fill {
                Fill::Both => paint_over(sheet, &cover, color),
                _ => cover.paint(sheet, color),
            }
        }
    }

    /// All of its parts, from back to front
    fn covers(&self, clip: Area) -> Vec<(Cover, Color)> {
        let is_open = matches!(self.kind, Kind::Line | Kind::Curve)
            || (self.kind == Kind::Polygon && !self.is_done);
        let mut all = Vec::new();
        if !is_open && self.fill != Fill::Outline {
            let color = match self.fill {
                Fill::Both => self.inside,
                _ => self.outline,
            };
            // With an outline, it doesn't have to reach the edge, which could shine through there.
            let inset = match self.fill {
                Fill::Both => f64::from(self.width) / 2.0,
                _ => 0.0,
            };
            let path = self.path(inset);
            let cover = path.map(|path| Cover::of(&path, clip, self.is_smooth));
            all.extend(cover.map(|cover| (cover, color)));
        }
        if is_open || self.fill != Fill::Inside {
            all.push((self.edge(clip, is_open), self.outline));
        }
        all
    }

    fn edge(&self, clip: Area, is_open: bool) -> Cover {
        let width = f64::from(self.width);
        if is_open && self.points.windows(2).all(|p| p[0] == p[1]) {
            // Only a dot
            let Some(at) = self.points.first() else {
                return Cover::default();
            };
            let (x, y) = middle(*at);
            let r = width / 2.0;
            let rect = raster::rectangle(x - r, y - r, x + r, y + r);
            let dot = rect.and_then(|rect| match self.width {
                1 => Some(PathBuilder::from_rect(rect)),
                _ => PathBuilder::from_oval(rect),
            });
            return dot.map_or_else(Cover::default, |dot| Cover::of(&dot, clip, self.is_smooth));
        }
        let area = self.area();
        let is_box = matches!(self.kind, Kind::Rectangle | Kind::Rounded | Kind::Ellipse);
        if is_box && area.width().min(area.height()) <= 2 * self.width {
            // There is nothing between the edges.
            let path = self.path(0.0);
            return path.map_or_else(Cover::default, |path| {
                Cover::of(&path, clip, self.is_smooth)
            });
        }
        let line = Stroke {
            width: width as f32,
            line_cap: if self.width == 1 {
                LineCap::Square
            } else {
                LineCap::Round
            },
            line_join: match self.kind {
                Kind::Rectangle => LineJoin::Miter,
                _ => LineJoin::Round,
            },
            ..Stroke::default()
        };
        let path = self.path(width / 2.0);
        path.map_or_else(Cover::default, |path| {
            raster::stroke(&path, &line, clip, self.is_smooth)
        })
    }

    /// What is between the first and the last point
    pub fn area(&self) -> Area {
        match (self.points.first(), self.points.last()) {
            (Some(first), Some(last)) => Area::between(*first, *last),
            _ => Area::default(),
        }
    }

    /// `inset` is how much smaller it should be on each side, so that the edge is within what was dragged.
    fn path(&self, inset: f64) -> Option<Path> {
        let area = self.area();
        let (left, top) = (f64::from(area.left) + inset, f64::from(area.top) + inset);
        let (right, bottom) = (
            f64::from(area.right) - inset,
            f64::from(area.bottom) - inset,
        );
        let rect = || raster::rectangle(left, top, right, bottom);
        let points: Vec<(f64, f64)> = self.points.iter().copied().map(middle).collect();
        match self.kind {
            Kind::Rectangle => rect().map(PathBuilder::from_rect),
            Kind::Ellipse => rect().and_then(PathBuilder::from_oval),
            Kind::Rounded => {
                let most = (right - left).min(bottom - top) / 2.0;
                rounded(
                    (left, top, right, bottom),
                    (CORNER - inset).clamp(1.0, most.max(1.0)),
                )
            }
            Kind::Polygon => raster::through(&points, self.is_done),
            Kind::Line => raster::through(points.get(..2)?, false),
            Kind::Curve => {
                let mut path = PathBuilder::new();
                let at = |i: usize| points.get(i).map(|p| (p.0 as f32, p.1 as f32));
                let (from, to) = (at(0)?, at(1)?);
                path.move_to(from.0, from.1);
                match (at(2), at(3)) {
                    (Some(a), Some(b)) => path.cubic_to(a.0, a.1, b.0, b.1, to.0, to.1),
                    (Some(a), None) => path.quad_to(a.0, a.1, to.0, to.1),
                    _ => path.line_to(to.0, to.1),
                }
                path.finish()
            }
        }
    }
}

/// On what the current action has drawn already
fn paint_over(sheet: &mut Sheet, cover: &Cover, color: Color) {
    let now = sheet.image().part(cover.area, crate::pixels::CLEAR);
    let area = cover.area;
    sheet.paint(area, |x, y, _| {
        let below = now.pixels[now.index(x - area.left, y - area.top)];
        crate::pixels::mix(below, color, cover.at(x, y))
    });
}

fn rounded((left, top, right, bottom): (f64, f64, f64, f64), corner: f64) -> Option<Path> {
    let mut path = PathBuilder::new();
    let near = corner * (1.0 - ROUND);
    path.move_to((left + corner) as f32, top as f32);
    let mut corner_to = |a: (f64, f64), b: (f64, f64), c: (f64, f64), to: (f64, f64)| {
        path.line_to(a.0 as f32, a.1 as f32);
        path.cubic_to(
            b.0 as f32,
            b.1 as f32,
            c.0 as f32,
            c.1 as f32,
            to.0 as f32,
            to.1 as f32,
        );
    };
    let (l, t, r, b) = (left, top, right, bottom);
    corner_to(
        (r - corner, t),
        (r - near, t),
        (r, t + near),
        (r, t + corner),
    );
    corner_to(
        (r, b - corner),
        (r, b - near),
        (r - near, b),
        (r - corner, b),
    );
    corner_to(
        (l + corner, b),
        (l + near, b),
        (l, b - near),
        (l, b - corner),
    );
    corner_to(
        (l, t + corner),
        (l, t + near),
        (l + near, t),
        (l + corner, t),
    );
    path.close();
    path.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixels::{BLACK, Image, WHITE};

    const RED: Color = [255, 0, 0, 255];

    fn shape(kind: Kind, points: &[(i32, i32)]) -> Shape {
        Shape {
            kind,
            points: points.to_vec(),
            is_done: true,
            width: 1,
            fill: Fill::Outline,
            outline: BLACK,
            inside: RED,
            is_smooth: true,
        }
    }

    fn drawn(shape: &Shape) -> Sheet {
        let mut sheet = Sheet::new(Image::new(40, 40, WHITE), true);
        shape.draw(&mut sheet);
        sheet
    }

    fn at(sheet: &Sheet, x: i32, y: i32) -> Color {
        sheet.image().get(x, y).unwrap()
    }

    fn count(sheet: &Sheet, color: Color) -> usize {
        sheet.image().pixels.iter().filter(|p| **p == color).count()
    }

    #[test]
    fn rectangles() {
        // It covers exactly the pixels from one to the other.
        let mut shape = shape(Kind::Rectangle, &[(12, 9), (3, 5)]);
        let sheet = drawn(&shape);
        assert_eq!(count(&sheet, BLACK), 2 * 10 + 2 * 3);
        assert_eq!((at(&sheet, 3, 5), at(&sheet, 12, 9)), (BLACK, BLACK));
        assert_eq!((at(&sheet, 4, 6), at(&sheet, 13, 9)), (WHITE, WHITE));
        shape.fill = Fill::Both;
        let sheet = drawn(&shape);
        assert_eq!((count(&sheet, BLACK), count(&sheet, RED)), (26, 24));
        shape.fill = Fill::Inside;
        assert_eq!(count(&drawn(&shape), BLACK), 50);
        // An edge that is as wide as the shape
        shape.fill = Fill::Outline;
        shape.width = 8;
        assert_eq!(count(&drawn(&shape), BLACK), 50);
    }

    #[test]
    fn round_ones() {
        for kind in [Kind::Ellipse, Kind::Rounded] {
            let mut shape = shape(kind, &[(5, 5), (34, 30)]);
            shape.width = 3;
            shape.fill = Fill::Both;
            for is_smooth in [true, false] {
                shape.is_smooth = is_smooth;
                let sheet = drawn(&shape);
                assert_eq!(at(&sheet, 5, 5), WHITE);
                assert_eq!(at(&sheet, 20, 6), BLACK);
                assert_eq!(at(&sheet, 20, 18), RED);
                assert_eq!(at(&sheet, 20, 4), WHITE);
            }
        }
    }

    #[test]
    fn lines() {
        let sheet = drawn(&shape(Kind::Line, &[(2, 3), (8, 3)]));
        assert_eq!(count(&sheet, BLACK), 7);
        let sheet = drawn(&shape(Kind::Line, &[(2, 3), (2, 3)]));
        assert_eq!((count(&sheet, BLACK), at(&sheet, 2, 3)), (1, BLACK));
        let mut hard = shape(Kind::Line, &[(2, 3), (30, 17)]);
        hard.is_smooth = false;
        let sheet = drawn(&hard);
        assert_eq!(count(&sheet, BLACK) + count(&sheet, WHITE), 1600);
        for x in 3..30 {
            assert!((0..40).any(|y| at(&sheet, x, y) == BLACK), "{x}");
        }
    }

    #[test]
    fn curves() {
        let mut curve = shape(Kind::Curve, &[(2, 30), (36, 30)]);
        curve.width = 3;
        assert_eq!(at(&drawn(&curve), 19, 30), BLACK);
        curve.points.push((19, 2));
        let sheet = drawn(&curve);
        assert_eq!((at(&sheet, 19, 30), at(&sheet, 19, 16)), (WHITE, BLACK));
        curve.points.push((19, 2));
        assert_eq!(at(&drawn(&curve), 19, 9), BLACK);
    }

    #[test]
    fn polygons() {
        let mut shape = shape(Kind::Polygon, &[(2, 2), (30, 2), (30, 30), (2, 30)]);
        shape.fill = Fill::Inside;
        shape.is_done = false;
        // Until it is done, there are only lines.
        let sheet = drawn(&shape);
        assert_eq!((at(&sheet, 15, 2), at(&sheet, 2, 15)), (BLACK, WHITE));
        shape.is_done = true;
        assert_eq!(at(&drawn(&shape), 15, 15), BLACK);
    }

    #[test]
    fn straight_ones() {
        let line = |to| straight(Kind::Line, (10, 10), to);
        assert_eq!(line((20, 11)), (20, 10));
        assert_eq!(line((9, 30)), (10, 30));
        assert_eq!(line((20, 1)), (20, 0));
        assert_eq!(line((10, 10)), (10, 10));
        let square = |to| straight(Kind::Ellipse, (10, 10), to);
        assert_eq!(square((20, 12)), (20, 20));
        assert_eq!(square((7, 4)), (4, 4));
    }
}

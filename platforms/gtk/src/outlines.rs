//! The shapes of letters, right from the files of their fonts.
//!
//! Pango finds fonts by their names, puts letters where it thinks is best, and can only add files of its own since 1.56. So texts are drawn
//! as shapes: exactly this glyph of exactly this font, with its axes, exactly there.

use std::collections::HashMap;
use std::rc::Rc;

use byo_compositor::engine::{Font, FontId};
use ttf_parser::{Face, GlyphId, OutlineBuilder, Tag};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Segment {
    Move(f32, f32),
    Line(f32, f32),
    /// Two points that it is drawn to, and where it ends
    Curve([f32; 6]),
    Close,
}

/// A letter at the size of 1, with y going down from its baseline
#[derive(Debug)]
pub struct Outline {
    pub segments: Vec<Segment>,
    /// All of it is in there: left, top, right and bottom
    pub bounds: [f32; 4],
}

struct Builder {
    outline: Outline,
    scale: f32,
    last: (f32, f32),
}

impl Builder {
    fn point(&mut self, x: f32, y: f32) -> (f32, f32) {
        let (x, y) = (x * self.scale, -y * self.scale);
        let [left, top, right, bottom] = self.outline.bounds;
        self.outline.bounds = [left.min(x), top.min(y), right.max(x), bottom.max(y)];
        (x, y)
    }
}

impl OutlineBuilder for Builder {
    fn move_to(&mut self, x: f32, y: f32) {
        self.last = self.point(x, y);
        self.outline
            .segments
            .push(Segment::Move(self.last.0, self.last.1));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.last = self.point(x, y);
        self.outline
            .segments
            .push(Segment::Line(self.last.0, self.last.1));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (from, by, to) = (self.last, self.point(x1, y1), self.point(x, y));
        // The same curve with two points instead of one
        let near = |end: (f32, f32)| {
            (
                end.0 + (by.0 - end.0) * 2.0 / 3.0,
                end.1 + (by.1 - end.1) * 2.0 / 3.0,
            )
        };
        let (a, b) = (near(from), near(to));
        self.outline
            .segments
            .push(Segment::Curve([a.0, a.1, b.0, b.1, to.0, to.1]));
        self.last = to;
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (a, b, to) = (self.point(x1, y1), self.point(x2, y2), self.point(x, y));
        self.outline
            .segments
            .push(Segment::Curve([a.0, a.1, b.0, b.1, to.0, to.1]));
        self.last = to;
    }

    fn close(&mut self) {
        self.outline.segments.push(Segment::Close);
    }
}

/// All fonts that the engine has given, and the letters of them that were needed
#[derive(Default)]
pub struct Fonts {
    fonts: HashMap<FontId, Font>,
    /// `None` for those without a shape, such as a space
    outlines: HashMap<(FontId, u16), Option<Rc<Outline>>>,
}

impl Fonts {
    pub fn add(&mut self, id: FontId, font: Font) {
        self.fonts.insert(id, font);
    }

    pub fn outline(&mut self, id: FontId, glyph: u16) -> Option<Rc<Outline>> {
        if let Some(known) = self.outlines.get(&(id, glyph)) {
            return known.clone();
        }
        let new = self
            .fonts
            .get(&id)
            .and_then(|f| outline(f, glyph))
            .map(Rc::new);
        self.outlines.insert((id, glyph), new.clone());
        new
    }
}

fn outline(font: &Font, glyph: u16) -> Option<Outline> {
    let bytes: &[u8] = (*font.data).as_ref();
    let mut face = Face::parse(bytes, font.index).ok()?;
    for (axis, value) in &font.axes {
        face.set_variation(Tag::from_bytes_lossy(axis.as_bytes()), *value);
    }
    let mut builder = Builder {
        outline: Outline {
            segments: Vec::new(),
            bounds: [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
        },
        scale: 1.0 / f32::from(face.units_per_em()),
        last: (0.0, 0.0),
    };
    face.outline_glyph(GlyphId(glyph), &mut builder);
    (!builder.outline.segments.is_empty()).then_some(builder.outline)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn curves_with_one_point() {
        let mut builder = Builder {
            outline: Outline {
                segments: Vec::new(),
                bounds: [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
            },
            scale: 0.1,
            last: (0.0, 0.0),
        };
        builder.move_to(0.0, 0.0);
        builder.quad_to(30.0, 30.0, 60.0, 0.0);
        let Segment::Curve(points) = builder.outline.segments[1] else {
            panic!("not a curve");
        };
        for (is, wanted) in points.iter().zip([2.0, -2.0, 4.0, -2.0, 6.0, 0.0]) {
            assert!((is - wanted).abs() < 1e-5, "{points:?}");
        }
        assert_eq!(builder.outline.bounds[1], -3.0);
    }

    #[test]
    fn a_font_that_is_none() {
        let mut fonts = Fonts::default();
        assert!(fonts.outline(1, 1).is_none());
        let font = Font {
            data: Arc::new(b"nothing".to_vec()),
            index: 0,
            family: String::new(),
            axes: Vec::new(),
        };
        fonts.add(2, font);
        assert!(fonts.outline(2, 1).is_none());
    }
}

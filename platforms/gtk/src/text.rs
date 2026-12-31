//! Letters as pictures: each text is only drawn again if it changes or the scale does.

use std::rc::Rc;

use byo_compositor::engine::{Rgba, Text};
use byo_host_gtk::outlines::{Fonts, Outline, Segment};
use byo_host_gtk::shapes::tiles;
use gtk::prelude::*;
use gtk::{cairo, gdk, glib, graphene};

/// A part of a text, and where it is in its element
pub struct Piece {
    pub texture: gdk::Texture,
    pub rect: graphene::Rect,
}

/// A letter in physical pixels
struct Letter {
    outline: Rc<Outline>,
    x: f64,
    y: f64,
    size: f64,
    color: Rgba,
}

impl Letter {
    /// Left, top, right and bottom
    fn bounds(&self) -> [f64; 4] {
        let [left, top, right, bottom] = self.outline.bounds.map(|v| f64::from(v) * self.size);
        [self.x + left, self.y + top, self.x + right, self.y + bottom]
    }

    fn draw(&self, cr: &cairo::Context) -> Result<(), cairo::Error> {
        let x = |v: f32| self.x + f64::from(v) * self.size;
        let y = |v: f32| self.y + f64::from(v) * self.size;
        cr.new_path();
        for segment in &self.outline.segments {
            match *segment {
                Segment::Move(a, b) => cr.move_to(x(a), y(b)),
                Segment::Line(a, b) => cr.line_to(x(a), y(b)),
                Segment::Curve([a, b, c, d, e, f]) => {
                    cr.curve_to(x(a), y(b), x(c), y(d), x(e), y(f))
                }
                Segment::Close => cr.close_path(),
            }
        }
        let [r, g, b, a] = self.color.map(f64::from);
        cr.set_source_rgba(r, g, b, a);
        cr.fill()
    }
}

pub fn pieces(text: &Text, fonts: &mut Fonts, scale: f32) -> Vec<Piece> {
    let mut letters = Vec::new();
    let shadow = text.shadow.map(|([x, y], color)| (x, y, Some(color)));
    for (dx, dy, color) in shadow.into_iter().chain([(0.0, 0.0, None)]) {
        for run in &text.runs {
            for (glyph, x, y) in &run.glyphs {
                let Some(outline) = fonts.outline(run.font, *glyph) else {
                    continue;
                };
                letters.push(Letter {
                    outline,
                    x: f64::from((x + dx) * scale),
                    y: f64::from((y + dy) * scale),
                    size: f64::from(run.size * scale),
                    color: color.unwrap_or(run.color),
                });
            }
        }
    }
    let mut all = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for letter in &letters {
        let [left, top, right, bottom] = letter.bounds();
        all = [
            all[0].min(left),
            all[1].min(top),
            all[2].max(right),
            all[3].max(bottom),
        ];
    }
    let tiles = tiles(all.map(|v| v as f32));
    let drawn = tiles.into_iter().filter_map(|tile| {
        let [x, y, w, h] = tile.map(f64::from);
        let is_in = |l: &&Letter| {
            let [left, top, right, bottom] = l.bounds();
            left < x + w && right > x && top < y + h && bottom > y
        };
        let mut letters = letters.iter().filter(is_in).peekable();
        letters.peek()?;
        let texture = picture(tile, letters)?;
        let [x, y, w, h] = tile.map(|v| v as f32 / scale);
        Some(Piece {
            texture,
            rect: graphene::Rect::new(x, y, w, h),
        })
    });
    drawn.collect()
}

fn picture<'a>(
    [x, y, w, h]: [i32; 4],
    letters: impl Iterator<Item = &'a Letter>,
) -> Option<gdk::Texture> {
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).ok()?;
    let cr = cairo::Context::new(&surface).ok()?;
    cr.translate(-f64::from(x), -f64::from(y));
    for letter in letters {
        letter.draw(&cr).ok()?;
    }
    drop(cr);
    let stride = surface.stride() as usize;
    let bytes = glib::Bytes::from_owned(surface.data().ok()?.to_vec());
    // Cairo has whole numbers for its pixels, whose bytes are in the order of the computer.
    let format = match cfg!(target_endian = "little") {
        true => gdk::MemoryFormat::B8g8r8a8Premultiplied,
        false => gdk::MemoryFormat::A8r8g8b8Premultiplied,
    };
    Some(gdk::MemoryTexture::new(w, h, format, &bytes, stride).upcast())
}

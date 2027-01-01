//! Text as shapes, with fonts that are always there

use tiny_skia::{Path, PathBuilder, Transform};
use ttf_parser::{Face, GlyphId, OutlineBuilder};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Font {
    /// Round letters
    Round,
    /// All characters have the same width.
    Mono,
    /// Like the text of old screens
    Pixel,
    /// Written by hand
    Script,
}

impl Font {
    fn data(self) -> &'static [u8] {
        match self {
            Self::Round => include_bytes!("../../../assets/fonts/Comfortaa-Bold.ttf"),
            Self::Mono => include_bytes!("../../../assets/fonts/FiraMono-Bold.ttf"),
            Self::Pixel => include_bytes!("../../../assets/fonts/pixel/ByoPixelSans-Bold.ttf"),
            Self::Script => include_bytes!("../../../assets/fonts/Tangerine-Bold.ttf"),
        }
    }
}

struct Outline {
    path: PathBuilder,
    x: f32,
    scale: f32,
}

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to(self.x + x * self.scale, -y * self.scale);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to(self.x + x * self.scale, -y * self.scale);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (s, dx) = (self.scale, self.x);
        self.path.quad_to(dx + x1 * s, -y1 * s, dx + x * s, -y * s);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (s, dx) = (self.scale, self.x);
        self.path.cubic_to(
            dx + x1 * s,
            -y1 * s,
            dx + x2 * s,
            -y2 * s,
            dx + x * s,
            -y * s,
        );
    }
    fn close(&mut self) {
        self.path.close();
    }
}

/// The glyph of a letter. Dates and times have spaces that lines can't be broken at, which few fonts know, such as the narrow one
/// before “PM”.
fn glyph(face: &Face, letter: char) -> Option<GlyphId> {
    let letter = match letter {
        '\u{a0}' | '\u{202f}' | '\u{2009}' => ' ',
        other => other,
    };
    face.glyph_index(letter)
}

/// Whether the font has all letters of this text. These fonts are small, so many languages need others.
pub fn has_all(text: &str, font: Font) -> bool {
    let Ok(face) = Face::parse(font.data(), 0) else {
        return false;
    };
    text.chars().all(|c| glyph(&face, c).is_some())
}

/// A line of text with a size of 1. It begins at 0, and stands on 0. Returns how wide it is as well.
pub fn line(text: &str, font: Font) -> (Option<Path>, f32) {
    let Ok(face) = Face::parse(font.data(), 0) else {
        return (None, 0.0);
    };
    let scale = 1.0 / f32::from(face.units_per_em());
    let mut outline = Outline {
        path: PathBuilder::new(),
        x: 0.0,
        scale,
    };
    for c in text.chars() {
        let glyph = glyph(&face, c).unwrap_or_default();
        face.outline_glyph(glyph, &mut outline);
        outline.x += f32::from(face.glyph_hor_advance(glyph).unwrap_or(0)) * scale;
    }
    let width = outline.x;
    (outline.path.finish(), width)
}

/// A line of text with its middle at 0 in both directions. `size` is the height of a line.
pub fn centered(text: &str, font: Font, size: f32) -> Option<Path> {
    let (path, width) = line(text, font);
    path?.transform(Transform::from_row(
        size,
        0.0,
        0.0,
        size,
        -width * size / 2.0,
        size * 0.35,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaces_of_times_are_spaces() {
        assert!(has_all("9:37\u{202f}PM", Font::Round));
        let of = |text| line(text, Font::Round).1;
        assert!((of("9:37\u{202f}PM") - of("9:37 PM")).abs() < 0.001);
    }
}

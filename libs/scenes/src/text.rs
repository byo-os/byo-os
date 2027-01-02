//! Text as shapes, with fonts that are always there

use std::collections::HashMap;
use std::sync::Arc;

use tiny_skia::{Path, PathBuilder, Transform};
use ttf_parser::{Face, GlyphId, OutlineBuilder};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Font {
    /// Round letters
    Round,
    /// All characters have the same width.
    Mono,
    /// Like the text of old screens
    Pixel,
    /// Written by hand
    Script,
    /// Only capital letters, as narrow as on the signs and screens of animated films
    Narrow,
}

impl Font {
    fn data(self) -> &'static [u8] {
        match self {
            Self::Round => include_bytes!("../../../assets/fonts/Comfortaa-Bold.ttf"),
            Self::Mono => include_bytes!("../../../assets/fonts/FiraMono-Bold.ttf"),
            Self::Pixel => include_bytes!("../../../assets/fonts/pixel/ByoPixelSans-Bold.ttf"),
            Self::Script => include_bytes!("../../../assets/fonts/Tangerine-Bold.ttf"),
            Self::Narrow => include_bytes!("../../../assets/fonts/themes/SqueezedCaps.ttf"),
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

/// A letter, or what belongs together, with how far it is from the left, and how wide. Spaces have no shape.
#[derive(Debug, Clone)]
pub struct Part {
    pub x: f32,
    pub wide: f32,
    pub shape: Option<Path>,
}

/// A line of text with a size of 1, which begins at 0 and stands on 0
#[derive(Debug, Clone, Default)]
pub struct Line {
    /// From left to right, also if it is read the other way
    pub parts: Vec<Part>,
    pub wide: f32,
    pub is_rtl: bool,
    /// Its letters can't be moved one by one.
    pub is_joined: bool,
}

impl Line {
    /// The same with whole words instead of letters, for scripts whose letters are joined
    pub fn in_words(&self) -> Self {
        let words = self
            .parts
            .chunk_by(|a, b| a.shape.is_some() == b.shape.is_some());
        let word = |parts: &[Part]| {
            let line = Self {
                parts: parts
                    .iter()
                    .map(|p| Part {
                        x: p.x - parts[0].x,
                        ..p.clone()
                    })
                    .collect(),
                ..Self::default()
            };
            Part {
                x: parts[0].x,
                wide: parts.iter().map(|p| p.wide).sum(),
                shape: line.shape(usize::MAX),
            }
        };
        Self {
            parts: words.map(word).collect(),
            ..*self
        }
    }

    /// The first few parts that someone reads, or all of them, as one shape
    pub fn shape(&self, count: usize) -> Option<Path> {
        let hidden = self.parts.len().saturating_sub(count);
        let shown = match self.is_rtl {
            true => &self.parts[hidden..],
            false => &self.parts[..self.parts.len() - hidden],
        };
        let mut all = PathBuilder::new();
        for part in shown {
            let to = Transform::from_translate(part.x, 0.0);
            if let Some(shape) = part.shape.clone().and_then(|s| s.transform(to)) {
                all.push_path(&shape);
            }
        }
        all.finish()
    }
}

/// Lays out text with the fonts of the system, in lines that are at most so wide, as a part of the size. `None` if it has no letters
/// for some of it.
pub type Writer = Arc<dyn Fn(&str, Font, Option<f32>) -> Option<Vec<Line>> + Send + Sync>;

/// Scripts whose letters have to be joined, moved or put in another order, which needs more than an outline for each
fn is_joined(c: char) -> bool {
    matches!(u32::from(c), 0x0300..=0x036f | 0x0590..=0x10ff | 0x1780..=0x1cff | 0x200c..=0x200f | 0xa800..=0xabff | 0xfb1d..=0xfeff)
}

/// Whether letters of this text can't be moved one by one. Those of Hebrew only go the other way.
pub fn holds_together(text: &str) -> bool {
    text.chars()
        .any(|c| is_joined(c) && !matches!(u32::from(c), 0x0590..=0x05ff))
}

/// Writes text of any language, and remembers what it has written.
#[derive(Clone, Default)]
pub struct Writing {
    writer: Option<Writer>,
    known: HashMap<(String, Font, u32), Option<Arc<Vec<Line>>>>,
}

impl Writing {
    pub fn new(writer: Option<Writer>) -> Self {
        Self {
            writer,
            known: HashMap::new(),
        }
    }

    /// `None` if neither our fonts nor those of the system have all letters
    pub fn lines(&mut self, text: &str, font: Font, width: Option<f32>) -> Option<Arc<Vec<Line>>> {
        let key = (text.to_owned(), font, width.unwrap_or(0.0).to_bits());
        if let Some(known) = self.known.get(&key) {
            return known.clone();
        }
        let lines = if has_all(text, font) && !text.chars().any(is_joined) {
            Some(own_lines(text, font, width))
        } else {
            self.writer.as_ref().and_then(|w| w(text, font, width))
        };
        let lines = lines.filter(|l| !l.is_empty()).map(|mut lines| {
            let is_joined = holds_together(text);
            lines.iter_mut().for_each(|l| l.is_joined = is_joined);
            Arc::new(lines)
        });
        // Numbers that count up would be more and more.
        if self.known.len() >= 256 {
            self.known.clear();
        }
        self.known.insert(key, lines.clone());
        lines
    }

    /// One line. What can't be written has boxes in it.
    pub fn line(&mut self, text: &str, font: Font) -> Line {
        let lines = self.lines(text, font, None);
        let first = lines.and_then(|l| l.first().cloned());
        first.unwrap_or_else(|| own_line(text, font))
    }

    /// As [`centered`]
    pub fn centered(&mut self, text: &str, font: Font, size: f32) -> Option<Path> {
        let line = self.line(text, font);
        let to = Transform::from_row(size, 0.0, 0.0, size, -line.wide * size / 2.0, size * 0.35);
        line.shape(usize::MAX)?.transform(to)
    }
}

fn own_line(text: &str, font: Font) -> Line {
    let mut all = Line::default();
    for c in text.chars() {
        let (shape, wide) = line(c.encode_utf8(&mut [0; 4]), font);
        let x = all.wide;
        all.parts.push(Part { x, wide, shape });
        all.wide += wide;
    }
    all
}

fn own_lines(text: &str, font: Font, width: Option<f32>) -> Vec<Line> {
    let Some(width) = width else {
        return vec![own_line(text, font)];
    };
    // Lines break at spaces, and between characters of Chinese and Japanese.
    let mut words: Vec<String> = vec![String::new()];
    for c in text.chars() {
        let is_alone = matches!(u32::from(c), 0x2e80..=0xa4cf | 0xac00..=0xd7ff);
        if is_alone && words.last().is_some_and(|w| !w.is_empty()) {
            words.push(String::new());
        }
        let word = words.last_mut().expect("there is always one");
        word.push(c);
        if c == ' ' || is_alone {
            words.push(String::new());
        }
    }
    let mut lines = vec![String::new()];
    for word in words {
        let last = lines.last_mut().expect("there is always one");
        if !last.is_empty() && line(&format!("{last}{}", word.trim_end()), font).1 > width {
            lines.push(word);
        } else {
            last.push_str(&word);
        }
    }
    let lines = lines.iter().filter(|l| !l.is_empty());
    lines.map(|l| own_line(l.trim_end(), font)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_break_where_they_can() {
        let mut writing = Writing::default();
        let all = writing
            .lines("one two three", Font::Mono, Some(5.0))
            .unwrap();
        let count = |line: &Line| line.parts.len();
        assert_eq!(all.iter().map(count).collect::<Vec<_>>(), [7, 5]);
        assert!(all.iter().all(|l| l.wide <= 5.0));
        // A word that is too long stays as it is.
        assert_eq!(
            writing
                .lines("onetwothree", Font::Mono, Some(3.0))
                .unwrap()
                .len(),
            1
        );
        // Without fonts of the system, nobody can write this.
        assert!(writing.lines("مرحبا", Font::Round, None).is_none());
    }

    #[test]
    fn letters_come_from_the_side_where_reading_starts() {
        let mut line = own_line("abc", Font::Mono);
        let first = line.shape(1).unwrap().bounds().left();
        line.is_rtl = true;
        assert!(line.shape(1).unwrap().bounds().left() > first + 1.0);
    }

    #[test]
    fn spaces_of_times_are_spaces() {
        assert!(has_all("9:37\u{202f}PM", Font::Round));
        let of = |text| line(text, Font::Round).1;
        assert!((of("9:37\u{202f}PM") - of("9:37 PM")).abs() < 0.001);
    }
}

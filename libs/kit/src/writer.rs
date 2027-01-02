//! Shapes of text in any language, with the fonts of the system, for what is drawn by code, such as screen savers.

use std::sync::{Arc, Mutex, PoisonError};

use byo_scenes::text::{Font, Line, Part, Writer, holds_together};
use parley::{
    FontContext, FontFamily, FontWeight, LayoutContext, OverflowWrap, StyleProperty, layout::Run,
};
use swash::FontRef;
use swash::scale::{ScaleContext, Scaler};
use swash::zeno::{Command, PathData};
use tiny_skia::{Path, PathBuilder};

/// Lines are laid out with this size, and then made smaller.
const SIZE: f32 = 64.0;

struct Letters {
    fonts: FontContext,
    layouts: LayoutContext<()>,
    scales: ScaleContext,
}

fn families(font: Font, text: &str) -> &'static str {
    match font {
        // Few fonts with one width for all have letters that are joined.
        Font::Mono if holds_together(text) => "\"Fira Mono\", sans-serif",
        Font::Round => "Comfortaa, sans-serif",
        Font::Mono => "\"Fira Mono\", monospace, sans-serif",
        Font::Pixel => "\"BYO Pixel Sans\", sans-serif",
        Font::Script => "Tangerine, cursive, sans-serif",
        Font::Narrow => "\"BYO Squeezed Caps\", sans-serif-condensed, sans-serif",
    }
}

impl Letters {
    fn new() -> Option<Self> {
        // This panics on a system without a single font.
        let mut fonts = std::panic::catch_unwind(FontContext::default).ok()?;
        // Ours may not be installed.
        let own = crate::localized::folder().with_file_name("fonts");
        fonts.collection.load_fonts_from_paths([own]);
        Some(Self {
            fonts,
            layouts: LayoutContext::new(),
            scales: ScaleContext::new(),
        })
    }

    fn write(&mut self, text: &str, font: Font, width: Option<f32>) -> Option<Vec<Line>> {
        let mut builder = self
            .layouts
            .ranged_builder(&mut self.fonts, text, 1.0, false);
        builder.push_default(StyleProperty::FontFamily(FontFamily::from(families(
            font, text,
        ))));
        builder.push_default(StyleProperty::FontSize(SIZE));
        builder.push_default(StyleProperty::FontWeight(FontWeight::BOLD));
        builder.push_default(StyleProperty::OverflowWrap(OverflowWrap::Anywhere));
        let mut layout = builder.build(text);
        layout.break_all_lines(width.map(|w| w * SIZE));
        let is_rtl = layout.is_rtl();
        let mut lines = Vec::new();
        for line in layout.lines() {
            let mut all = Line {
                is_rtl,
                ..Line::default()
            };
            for run in line.runs() {
                add(&mut self.scales, &run, &mut all)?;
            }
            // A space at the end of a line isn't a part of it.
            let is_space = |part: &Part| part.shape.is_none();
            if is_rtl {
                let spaces = all.parts.iter().take_while(|p| is_space(p)).count();
                let much: f32 = all.parts.drain(..spaces).map(|p| p.wide).sum();
                all.parts.iter_mut().for_each(|p| p.x -= much);
                all.wide -= much;
            } else {
                while all.parts.last().is_some_and(is_space) {
                    all.wide -= all.parts.pop().map_or(0.0, |p| p.wide);
                }
            }
            lines.push(all);
        }
        Some(lines)
    }
}

/// `None` if the font doesn't have a letter, so nobody sees boxes.
fn add(scales: &mut ScaleContext, run: &Run<'_, ()>, line: &mut Line) -> Option<()> {
    let font = run.font();
    let face = FontRef::from_index(font.data.data(), font.index as usize)?;
    let mut scaler = scales
        .builder(face)
        .size(run.font_size())
        .hint(false)
        .normalized_coords(run.normalized_coords())
        .build();
    for cluster in run.visual_clusters() {
        let (mut path, mut x) = (PathBuilder::new(), 0.0);
        for glyph in cluster.glyphs() {
            if glyph.id == 0 && !cluster.is_space_or_nbsp() {
                return None;
            }
            let id = u16::try_from(glyph.id).ok()?;
            outline(&mut scaler, id, (x + glyph.x, glyph.y), &mut path);
            x += glyph.advance;
        }
        let wide = cluster.advance() / SIZE;
        let (from, shape) = (line.wide, path.finish().and_then(small));
        line.wide += wide;
        match line.parts.last_mut() {
            // A sign that was drawn with another one
            Some(last) if shape.is_none() && !cluster.is_space_or_nbsp() => last.wide += wide,
            _ => line.parts.push(Part {
                x: from,
                wide,
                shape,
            }),
        }
    }
    Some(())
}

fn small(path: Path) -> Option<Path> {
    path.transform(tiny_skia::Transform::from_scale(1.0 / SIZE, 1.0 / SIZE))
}

fn outline(scaler: &mut Scaler<'_>, id: u16, (x, y): (f32, f32), path: &mut PathBuilder) {
    let Some(outline) = scaler.scale_outline(id) else {
        return;
    };
    for command in outline.path().commands() {
        match command {
            Command::MoveTo(p) => path.move_to(x + p.x, y - p.y),
            Command::LineTo(p) => path.line_to(x + p.x, y - p.y),
            Command::QuadTo(a, p) => path.quad_to(x + a.x, y - a.y, x + p.x, y - p.y),
            Command::CurveTo(a, b, p) => {
                path.cubic_to(x + a.x, y - a.y, x + b.x, y - b.y, x + p.x, y - p.y);
            }
            Command::Close => path.close(),
        }
    }
}

/// For `Ask::writer`. The fonts are only looked for when there is something that our own ones don't have.
pub fn writer() -> Writer {
    static LETTERS: Mutex<Option<Option<Letters>>> = Mutex::new(None);
    Arc::new(|text, font, width| {
        let mut letters = LETTERS.lock().unwrap_or_else(PoisonError::into_inner);
        let letters = letters.get_or_insert_with(Letters::new);
        letters.as_mut()?.write(text, font, width)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_and_lines() {
        // All letters are in our own fonts.
        let write = writer();
        let lines = write("Zurück zum Anfang", Font::Round, None).unwrap();
        assert_eq!(lines.len(), 1);
        let own = byo_scenes::text::line("Zurück zum Anfang", Font::Round).1;
        assert!((lines[0].wide - own).abs() < 0.3, "{} {own}", lines[0].wide);
        let lines = write("Zurück zum Anfang", Font::Round, Some(6.0)).unwrap();
        assert!(lines.len() > 1 && lines.iter().all(|l| l.wide <= 6.0));
        // Right to left, where a font has that
        if let Some(lines) = write("مرحبا يا عالم", Font::Round, None) {
            assert!(lines[0].is_rtl && lines[0].shape(1).is_some());
        }
    }
}

//! Turns text into pixels, in the same way as the compositor does while someone still types it.

use std::path::PathBuf;

use parley::{
    Alignment, AlignmentOptions, FontContext, FontFamily, FontStyle, FontWeight, GlyphRun,
    LayoutContext, LineHeight, OverflowWrap, PositionedLayoutItem, StyleProperty,
};
use swash::FontRef;
use swash::scale::image::Content;
use swash::scale::{Render, ScaleContext, Source, StrikeWith};
use swash::zeno::{Angle, Format, Transform, Vector};

use crate::pixels::{CLEAR, Color, Image, mix};

/// How far lines are apart, as a part of the size. The field has the same.
pub const LEADING: f32 = 1.3;

/// What the font of the system is for `font-well`
const OWN: &str = "Inter";
const OWN_MONO: &str = "Geist Mono";
/// So that there always is one
const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter.ttf");

#[derive(Debug, Clone, PartialEq)]
pub struct Font {
    /// As `font-dialog` says it: empty is the font of the system, and `monospace` its other one.
    pub family: String,
    /// In pixels of the picture
    pub size: f32,
    pub weight: f32,
    pub is_italic: bool,
}

impl Default for Font {
    fn default() -> Self {
        Self {
            family: String::new(),
            size: 24.0,
            weight: 400.0,
            is_italic: false,
        }
    }
}

impl Font {
    /// For `font-family`, also of the field
    pub fn list(&self) -> String {
        match &*self.family {
            "" => format!("\"{OWN}\", sans-serif"),
            "monospace" => format!("\"{OWN_MONO}\", monospace"),
            // It wouldn't be a name any more.
            name if name.contains(['"', '\\', '$']) => "sans-serif".to_owned(),
            name => format!("\"{name}\", sans-serif"),
        }
    }
}

/// All fonts that there are. Finding them takes a moment, so they are only looked for when there is text.
pub struct Letters {
    fonts: FontContext,
    layouts: LayoutContext<()>,
    scales: ScaleContext,
}

/// Where the fonts of BYO/OS are, which may not be installed
fn folders() -> Vec<PathBuf> {
    let set = std::env::var_os("BYO_ASSETS").map(PathBuf::from);
    let own = std::env::current_exe().ok();
    // In a checkout, programs are in `target/debug`.
    let near = own.and_then(|own| Some(own.parent()?.join("../../assets")));
    let all = [set, near].into_iter().flatten();
    all.map(|folder| folder.join("fonts"))
        .filter(|folder| folder.is_dir())
        .collect()
}

impl Letters {
    /// `None` if the system can't say which fonts there are.
    pub fn new() -> Option<Self> {
        // This panics on a system without a single font.
        let mut fonts = std::panic::catch_unwind(FontContext::default).ok()?;
        fonts.collection.load_fonts_from_paths(folders());
        fonts.collection.register_fonts(INTER.to_vec().into(), None);
        Some(Self {
            fonts,
            layouts: LayoutContext::new(),
            scales: ScaleContext::new(),
        })
    }

    /// `width` is where lines break. What doesn't fit into `height` is cut off.
    pub fn draw(
        &mut self,
        text: &str,
        font: &Font,
        (width, height): (u32, u32),
        color: Color,
        is_smooth: bool,
    ) -> Image {
        let mut image = Image::new(width.max(1), height.max(1), CLEAR);
        let family = font.list();
        let style = match font.is_italic {
            true => FontStyle::Italic,
            false => FontStyle::Normal,
        };
        let mut builder = self
            .layouts
            .ranged_builder(&mut self.fonts, text, 1.0, true);
        builder.push_default(StyleProperty::FontFamily(FontFamily::from(&*family)));
        builder.push_default(StyleProperty::FontSize(font.size));
        builder.push_default(StyleProperty::FontWeight(FontWeight::new(font.weight)));
        builder.push_default(StyleProperty::FontStyle(style));
        let leading = LineHeight::FontSizeRelative(LEADING);
        builder.push_default(StyleProperty::LineHeight(leading));
        builder.push_default(StyleProperty::OverflowWrap(OverflowWrap::Anywhere));
        let mut layout = builder.build(text);
        layout.break_all_lines(Some(width as f32));
        layout.align(Alignment::Start, AlignmentOptions::default());
        for line in layout.lines() {
            for item in line.items() {
                if let PositionedLayoutItem::GlyphRun(run) = item {
                    self::draw(&mut self.scales, &run, color, is_smooth, &mut image);
                }
            }
        }
        image
    }
}

fn draw(
    scales: &mut ScaleContext,
    glyphs: &GlyphRun<'_, ()>,
    color: Color,
    is_smooth: bool,
    image: &mut Image,
) {
    let run = glyphs.run();
    let font = run.font();
    let Some(face) = FontRef::from_index(font.data.data(), font.index as usize) else {
        return;
    };
    let size = run.font_size();
    let synthesis = run.synthesis();
    let mut scaler = scales
        .builder(face)
        .size(size)
        .hint(false)
        .normalized_coords(run.normalized_coords())
        .build();
    let sources = [
        Source::ColorOutline(0),
        Source::ColorBitmap(StrikeWith::BestFit),
        Source::Outline,
    ];
    let skew = synthesis.skew().map(|degrees| {
        let none = Angle::from_degrees(0.0);
        Transform::skew(Angle::from_degrees(degrees), none)
    });
    let bold = if synthesis.embolden() {
        size / 40.0
    } else {
        0.0
    };
    for glyph in glyphs.positioned_glyphs() {
        let Ok(id) = u16::try_from(glyph.id) else {
            continue;
        };
        // Lines are on whole pixels, but letters can be between them.
        let (x, y) = (glyph.x.floor(), glyph.y.round());
        let drawn = Render::new(&sources)
            .format(Format::Alpha)
            .offset(Vector::new(glyph.x - x, 0.0))
            .transform(skew)
            .embolden(bold)
            .render(&mut scaler, id);
        let Some(drawn) = drawn else {
            continue;
        };
        let place = drawn.placement;
        let (left, top) = (x as i32 + place.left, y as i32 - place.top);
        let width = place.width as i32;
        for (row, column) in (0..place.height as i32).flat_map(|y| (0..width).map(move |x| (y, x)))
        {
            let (x, y) = (left + column, top + row);
            if !image.area().has(x, y) {
                continue;
            }
            let from = (row * width + column) as usize;
            let (color, cover) = match drawn.content {
                Content::Mask => (Some(color), drawn.data.get(from).copied()),
                // Emoji have their own colors.
                Content::Color | Content::SubpixelMask => {
                    let data = drawn.data.get(from * 4..from * 4 + 4);
                    (data.and_then(|data| data.try_into().ok()), Some(255))
                }
            };
            let (Some(color), Some(cover)) = (color, cover) else {
                continue;
            };
            let cover = match (is_smooth, cover) {
                (true, cover) => cover,
                (false, 128..) => 255,
                (false, _) => 0,
            };
            let at = image.index(x, y);
            image.pixels[at] = mix(image.pixels[at], color, cover);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixels::BLACK;

    #[test]
    fn families() {
        let mut font = Font::default();
        assert_eq!(font.list(), "\"Inter\", sans-serif");
        font.family = "Lato".into();
        assert_eq!(font.list(), "\"Lato\", sans-serif");
        font.family = "a\", b".into();
        assert_eq!(font.list(), "sans-serif");
    }

    #[test]
    fn writing() {
        // Without any font, there is nothing to test.
        let Some(mut letters) = Letters::new() else {
            return;
        };
        let font = Font::default();
        let mut draw =
            |text: &str, is_smooth| letters.draw(text, &font, (200, 80), BLACK, is_smooth);
        assert_eq!(draw(" ", true), Image::new(200, 80, CLEAR));
        let image = draw("Hello", true);
        let seen = image.pixels.iter().filter(|p| p[3] != 0).count();
        assert!((100..3000).contains(&seen), "{seen}");
        // One line is about so high, and so wide.
        let is_empty = |y: i32| (0..200).all(|x| image.get(x, y) == Some(CLEAR));
        assert!((32..80).all(is_empty) && !(0..32).all(is_empty));
        let hard = draw("Hello", false);
        assert!(hard.pixels.iter().all(|p| [0, 255].contains(&p[3])));
        // Two lines
        let image = draw("a\nb", true);
        assert!((32..64).any(|y| (0..200).any(|x| image.get(x, y) != Some(CLEAR))));
    }
}

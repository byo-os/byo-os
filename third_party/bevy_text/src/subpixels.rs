//! BYO/OS: letters for displays whose pixels are a red, a green and a blue strip next to each other, which can be used as three pixels.

use swash::scale::{Render, ScaleContext, Source, image::Content};
use swash::zeno::{Format, Transform};

use crate::GlyphFont;

/// A letter with three parts for each pixel
#[derive(Clone, Debug)]
pub struct FineGlyph {
    /// From where the letter begins, in pixels
    pub left: i32,
    /// From the baseline, where less is higher
    pub top: i32,
    /// In pixels
    pub width: u32,
    /// How much of each third of a pixel is covered, row by row
    pub parts: Vec<u8>,
}

/// How much those next to a third get of it. With less, one would see the colors, as nobody's eyes are good enough to see
/// that they are at different places. These are the ones that FreeType has.
const SPREAD: [u32; 5] = [0x08, 0x4d, 0x56, 0x4d, 0x08];

/// Draws letters of fonts. It is faster if it is kept.
#[derive(Default)]
pub struct FineCx(ScaleContext);

impl std::fmt::Debug for FineCx {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "FineCx")
    }
}

impl FineCx {
    /// None if it isn't there, or has no outline, as emoji
    pub fn glyph(&mut self, font: &GlyphFont, glyph: u16) -> Option<FineGlyph> {
        let data = font.font.data.as_ref();
        let file = swash::FontRef::from_index(data, font.font.index as usize)?;
        let mut scaler = (self.0.builder(file))
            .size(font.size)
            .hint(false)
            .normalized_coords(font.coords.iter())
            .build();
        let image = Render::new(&[Source::Outline])
            .format(Format::Alpha)
            .transform(Some(Transform::scale(3.0, 1.0)))
            .render(&mut scaler, glyph)?;
        if image.content != Content::Mask {
            return None;
        }
        let place = image.placement;
        let old = place.width as usize;
        // Whole pixels, with at least two thirds on each side for what they spread
        let left = (place.left - 2).div_euclid(3);
        let before = (place.left - left * 3) as usize;
        let width = (before + old + 2).div_ceil(3);
        let mut parts = vec![0; width * 3 * place.height as usize];
        if old > 0 {
            for (row, new) in image.data.chunks_exact(old).zip(parts.chunks_exact_mut(width * 3)) {
                for (x, part) in new.iter_mut().enumerate() {
                    let around = SPREAD.iter().enumerate();
                    let sum: u32 = around
                        .map(|(i, share)| {
                            let from = (x + i).checked_sub(before + 2);
                            share * u32::from(from.and_then(|x| row.get(x)).copied().unwrap_or(0))
                        })
                        .sum();
                    *part = (sum / 256).min(255) as u8;
                }
            }
        }
        Some(FineGlyph {
            left,
            top: -place.top,
            width: width as u32,
            parts,
        })
    }
}

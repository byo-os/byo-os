//! BYO/OS: letters with smooth edges for displays that aren't sharp. They are drawn for where they begin within a pixel, as one
//! that is moved by a part of a pixel afterwards is blurred, and their flat strokes are put onto whole rows. The pixels of most
//! LCDs are a red, a green and a blue strip next to each other, which can be used as three pixels.

use bevy_asset::RenderAssetUsages;
use bevy_image::Image;
use bevy_math::Vec2;
use skrifa::instance::{LocationRef, NormalizedCoord, Size};
use skrifa::outline::{
    Engine, GlyphStyles, HintingInstance, HintingOptions, SmoothMode, Target,
};
use skrifa::raw::TableProvider;
use skrifa::{FontRef, MetadataProvider, Tag};
use swash::zeno::{Mask, Transform};
use wgpu_types::{Extent3d, TextureDimension, TextureFormat};

/// In how many places within a pixel a letter can begin
pub(crate) const PLACES: i32 = 4;

/// How many sizes of fonts are kept
const KEPT: usize = 32;

/// How letters are drawn. If this changes, those in `FontAtlasSet` have to go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    /// Whether flat strokes are put onto whole rows
    pub is_hinted: bool,
    /// Whether the blue strip is the first one
    pub is_bgr: bool,
    /// From 0 to 1: with more, letters are sharper, but one sees more of the colors of strips.
    pub sharpness: f32,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            is_hinted: false,
            is_bgr: false,
            sharpness: 0.5,
        }
    }
}

impl Style {
    /// How much those next to a strip get of what covers it. With less, one sees the colors, as nobody's eyes are good enough to see
    /// that they are at different places. In the middle are the ones that FreeType has.
    fn spread(&self) -> [f32; 5] {
        const SOFT: [f32; 5] = [1.0 / 9.0, 2.0 / 9.0, 3.0 / 9.0, 2.0 / 9.0, 1.0 / 9.0];
        const USUAL: [f32; 5] = [0.031, 0.302, 0.334, 0.302, 0.031];
        const SHARP: [f32; 5] = [0.0, 0.15, 0.7, 0.15, 0.0];
        let at = self.sharpness.clamp(0.0, 1.0) * 2.0;
        let (from, to, by) = match at < 1.0 {
            true => (SOFT, USUAL, at),
            false => (USUAL, SHARP, at - 1.0),
        };
        std::array::from_fn(|i| from[i] + (to[i] - from[i]) * by)
    }
}

#[derive(PartialEq)]
struct Key {
    font: (u64, u32),
    size: u32,
    coords: Vec<i16>,
}

/// What was found out about fonts
#[derive(Default)]
pub struct SmoothCx {
    /// How all of them are drawn
    pub style: Style,
    styles: Vec<((u64, u32), GlyphStyles)>,
    sizes: Vec<(Key, Option<HintingInstance>)>,
}

impl SmoothCx {
    /// A letter that begins so many parts of a pixel after one, and where its picture is. `id` stands for the font.
    /// None if it has no outline.
    pub(crate) fn glyph(
        &mut self,
        (data, id, index): (&[u8], u64, u32),
        size: f32,
        coords: &[i16],
        glyph: u16,
        place: u8,
        has_strips: bool,
    ) -> Option<(Image, Vec2, bool)> {
        let font = FontRef::from_index(data, index).ok()?;
        let location: Vec<_> = coords.iter().map(|c| NormalizedCoord::from_bits(*c)).collect();
        let key = Key {
            font: (id, index),
            size: size.to_bits(),
            coords: coords.to_vec(),
        };
        let at = match self.sizes.iter().position(|(k, _)| *k == key) {
            _ if !self.style.is_hinted => None,
            Some(at) => Some(at),
            None => {
                if self.sizes.len() >= KEPT {
                    self.sizes.remove(0);
                }
                let new = self.hints(&font, key.font, size, &location);
                self.sizes.push((key, new));
                Some(self.sizes.len() - 1)
            }
        };
        let hints = at.and_then(|at| self.sizes[at].1.as_ref());
        let path = crate::hard::outline(&font, size, &location, hints, glyph.into())?;
        if path.is_empty() {
            return None;
        }
        let strips = if has_strips { 3.0 } else { 1.0 };
        let by = f32::from(place) / PLACES as f32;
        let to_pixels = Transform::new(strips, 0.0, 0.0, 1.0, by * strips, 0.0);
        let (mask, area) = Mask::new(&path[..]).transform(Some(to_pixels)).render();
        let (width, height) = (area.width as usize, area.height as usize);
        if width == 0 || height == 0 {
            return None;
        }
        let rows = mask.chunks_exact(width);
        let (pixels, left, width) = if has_strips {
            self.strips(rows, area.left, width)
        } else {
            let pixels = rows.flatten().flat_map(|a| [255, 255, 255, *a]).collect();
            (pixels, area.left, width)
        };
        let size = Extent3d {
            width: width as u32,
            height: height as u32,
            depth_or_array_layers: 1,
        };
        let image = Image::new(
            size,
            TextureDimension::D2,
            pixels,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::MAIN_WORLD,
        );
        Some((image, Vec2::new(left as f32, area.top as f32), true))
    }

    /// How much of each strip is covered, as red, green and blue, and all three as alpha. Also, where it begins, and how wide it
    /// is, in whole pixels.
    fn strips<'a>(
        &self,
        rows: impl Iterator<Item = &'a [u8]>,
        left: i32,
        width: usize,
    ) -> (Vec<u8>, i32, usize) {
        let spread = self.style.spread();
        // With at least two strips on each side for what they spread
        let first = (left - 2).div_euclid(3);
        let before = (left - first * 3) as usize;
        let pixels = (before + width + 2).div_ceil(3);
        let mut all = Vec::with_capacity(pixels * 4);
        for row in rows {
            let strip = |x: usize| -> f32 {
                let parts = spread.iter().enumerate();
                let shares = parts.map(|(i, share)| {
                    let from = (x + i).checked_sub(before + 2);
                    share * f32::from(from.and_then(|x| row.get(x)).copied().unwrap_or(0))
                });
                shares.sum()
            };
            for pixel in 0..pixels {
                let [r, g, b] = [0, 1, 2].map(|i| strip(pixel * 3 + i).min(255.0));
                let mean = (r + g + b) / 3.0;
                let (r, b) = if self.style.is_bgr { (b, r) } else { (r, b) };
                all.extend([r, g, b, mean].map(|v| v.round() as u8));
            }
        }
        (all, first, pixels)
    }

    /// Only flat strokes are moved. Upright ones stay where they are, so letters keep their shape and width.
    fn hints(
        &mut self,
        font: &FontRef,
        id: (u64, u32),
        size: f32,
        location: &[NormalizedCoord],
    ) -> Option<HintingInstance> {
        let outlines = font.outline_glyphs();
        // As in `hard`
        let has_hints = font.data_for_tag(Tag::new(b"fpgm")).is_some();
        let has_others = font.data_for_tag(Tag::new(b"glyf")).is_none();
        let engine = if has_hints || has_others {
            Engine::AutoFallback
        } else {
            let known = self.styles.iter().find(|(k, _)| *k == id);
            let styles = known.map(|(_, styles)| styles.clone()).unwrap_or_else(|| {
                if self.styles.len() >= KEPT {
                    self.styles.remove(0);
                }
                let new = GlyphStyles::new(&outlines);
                self.styles.push((id, new.clone()));
                new
            });
            Engine::Auto(Some(styles))
        };
        let target = Target::Smooth {
            mode: SmoothMode::Light,
            symmetric_rendering: false,
            preserve_linear_metrics: true,
        };
        let options = HintingOptions { engine, target };
        HintingInstance::new(&outlines, Size::new(size), LocationRef::new(location), options).ok()
    }
}

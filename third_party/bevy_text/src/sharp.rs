//! BYO/OS: the letters of a text that is shown larger than it was laid out, in the size that they are seen in. Where they are
//! stays as it is, so lines are the same.

use core::hash::BuildHasher;

use bevy_asset::Assets;
use bevy_image::Image;
use bevy_math::Vec2;
use bevy_platform::hash::FixedHasher;
use swash::FontRef;

use crate::{
    font_atlas::{add_texture_to_atlas, get_outlined_glyph_texture},
    get_glyph_atlas_info,
    smooth::PLACES,
    FontAtlasKey, FontAtlasSet, FontHinting, FontSmoothing, GlyphCacheKey, PositionedGlyph, ScaleCx,
    TextLayoutInfo,
};

/// All letters with pictures that are so many times as large. Their places are, too, so whoever draws them has to make all of it
/// smaller by as much. Without smooth edges, letters are made of whole pixels, and should stay so.
///
/// `from` is how far after a whole pixel the text begins on the screen. As in `smooth`, each letter is drawn for the part of a pixel that
/// it begins at, and then put at a whole one.
pub fn sharp_glyphs(
    info: &TextLayoutInfo,
    (times, from): (f32, Vec2),
    smoothing: FontSmoothing,
    atlases: &mut FontAtlasSet,
    textures: &mut Assets<Image>,
    scale_cx: &mut ScaleCx,
) -> Vec<PositionedGlyph> {
    let mut all = Vec::with_capacity(info.glyphs.len());
    for (index, font) in info.fonts.iter().enumerate() {
        let data = &font.font;
        let Some(font_ref) = FontRef::from_index(data.data.as_ref(), data.index as usize) else {
            continue;
        };
        let size = font.size * times;
        let key = FontAtlasKey {
            id: data.data.id() as u32,
            index: data.index,
            font_size_bits: size.to_bits(),
            variations_hash: FixedHasher.hash_one(&font.coords[..]),
            hinting: FontHinting::Disabled,
            font_smoothing: smoothing,
        };
        let atlases = atlases.entry(key).or_default();
        let ScaleCx(context, _, smooth) = &mut *scale_cx;
        let mut scaler = context
            .builder_with_id(font_ref, [data.data.id(), data.index.into()])
            .size(size)
            .hint(false)
            .normalized_coords(font.coords.iter())
            .build();
        for glyph in info.glyphs.iter().filter(|g| g.font_index as usize == index) {
            // Where it begins, on the line that letters stand on
            let old = &glyph.atlas_info;
            let start = glyph.position - old.rect.size() / 2.0 - old.offset + glyph.rest;
            let start = start * times + from;
            let (glyph_id, is_turned) = (glyph.glyph, glyph.is_turned);
            let parts = (start.x * PLACES as f32).round() as i32;
            let (start, place) = match is_turned {
                // Its line goes down, and it is only drawn for whole pixels.
                true => (Vec2::new(start.x.round(), start.y), 0),
                false => {
                    let whole = Vec2::new(parts.div_euclid(PLACES) as f32, start.y.round());
                    (whole, parts.rem_euclid(PLACES) as u8)
                }
            };
            let cache_key = GlyphCacheKey {
                glyph_id,
                is_turned,
                place,
            };
            let atlas_info = get_glyph_atlas_info(atlases, cache_key).or_else(|| {
                // What has colors stays as it is.
                let mut texture =
                    get_outlined_glyph_texture(&mut scaler, glyph_id, smoothing, is_turned).ok()?;
                let data = (data.data.as_ref(), data.data.id(), data.index);
                let has_strips = smoothing == FontSmoothing::Strips;
                if texture.2
                    && !is_turned
                    && let Some(new) =
                        smooth.glyph(data, size, &font.coords, glyph_id, place, has_strips)
                {
                    texture = new;
                }
                add_texture_to_atlas(atlases, textures, texture, smoothing, cache_key).ok()
            });
            let Some(mut atlas_info) = atlas_info else {
                continue;
            };
            atlas_info.has_strips = atlas_info.is_alpha_mask && smoothing == FontSmoothing::Strips;
            all.push(PositionedGlyph {
                position: start - from + atlas_info.offset + atlas_info.rect.size() / 2.0,
                atlas_info,
                rest: Vec2::ZERO,
                ..glyph.clone()
            });
        }
    }
    all
}

//! BYO/OS: the letters of a text that is shown larger than it was laid out, in the size that they are seen in. Where they are
//! stays as it is, so lines are the same.

use core::hash::BuildHasher;

use bevy_asset::Assets;
use bevy_image::Image;
use bevy_math::Vec2;
use bevy_platform::hash::FixedHasher;
use swash::FontRef;

use crate::{
    add_glyph_to_atlas, get_glyph_atlas_info, FontAtlasKey, FontAtlasSet, FontHinting,
    FontSmoothing, GlyphCacheKey, PositionedGlyph, ScaleCx, TextLayoutInfo,
};

/// All letters with pictures that are so many times as large. Their places are, too, so whoever draws them has to make all of it
/// smaller by as much. Without smooth edges, letters are made of whole pixels, and should stay so.
pub fn sharp_glyphs(
    info: &TextLayoutInfo,
    times: f32,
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
            font_smoothing: FontSmoothing::AntiAliased,
        };
        let atlases = atlases.entry(key).or_default();
        let mut scaler = (scale_cx.0)
            .builder_with_id(font_ref, [data.data.id(), data.index.into()])
            .size(size)
            .hint(false)
            .normalized_coords(font.coords.iter())
            .build();
        for glyph in info.glyphs.iter().filter(|g| g.font_index as usize == index) {
            let cache_key = GlyphCacheKey {
                glyph_id: glyph.glyph,
                is_turned: glyph.is_turned,
            };
            let atlas_info = get_glyph_atlas_info(atlases, cache_key).or_else(|| {
                let (id, is_turned) = (glyph.glyph, glyph.is_turned);
                let smoothing = FontSmoothing::AntiAliased;
                add_glyph_to_atlas(atlases, textures, &mut scaler, smoothing, id, is_turned).ok()
            });
            let Some(atlas_info) = atlas_info else {
                continue;
            };
            // Where it begins, on the line that letters stand on
            let old = &glyph.atlas_info;
            let start: Vec2 = glyph.position - old.rect.size() / 2.0 - old.offset;
            all.push(PositionedGlyph {
                position: start * times + atlas_info.offset + atlas_info.rect.size() / 2.0,
                atlas_info,
                ..glyph.clone()
            });
        }
    }
    all
}

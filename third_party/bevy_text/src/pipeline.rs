use bevy_asset::Assets;
use bevy_color::Color;
use bevy_ecs::{
    component::Component, entity::Entity, reflect::ReflectComponent, resource::Resource,
    system::ResMut,
};
use bevy_image::prelude::*;
use bevy_log::warn_once;
use bevy_math::{Rect, Vec2};
use bevy_platform::hash::FixedHasher;
use bevy_reflect::{std_traits::ReflectDefault, Reflect};
use core::hash::BuildHasher;
use parley::style::{OverflowWrap, TextWrapMode, WordBreak};
use parley::{
    Alignment, AlignmentOptions, FontFamily, FontFamilyName, Layout, PositionedLayoutItem,
    StyleProperty,
};
use swash::FontRef;

use crate::smooth::PLACES;
use crate::vertical::{self, Cell};
use crate::{
    error::TextError,
    get_glyph_atlas_info,
    parley_context::{FontCx, LayoutCx, ScaleCx},
    ComputedTextBlock, Font, FontAtlasKey, FontAtlasSet, FontFeatureTag, FontFeatures, FontHinting,
    FontSmoothing, FontSource, Justify, LetterSpacing, LineBreak, LineHeight, PositionedGlyph,
    TextBounds, TextEntity, TextFont, TextLayout, Turn, Writing,
};
use crate::{RemSize, TextBrush};

struct TextSectionView<'a> {
    index: usize,
    entity: Entity,
    text_item: TextElement<'a>,
    logical_font_size: f32,
}

/// The `TextPipeline` is used to layout and render text blocks (see `Text`/`Text2d`).
#[derive(Resource, Default)]
pub struct TextPipeline {
    /// Buffered vec for collecting text sections.
    ///
    /// See <https://users.rust-lang.org/t/how-to-cache-a-vectors-capacity/94478/10>.
    sections_buffer: Vec<TextSectionView<'static>>,
    /// Buffered string for concatenated text content.
    text_buffer: String,
}

/// The collected data `TextPipeline` needs from a single entity to add it to a text layout.
///
/// Each `TextElement` corresponds to either a root text entity, a [`TextSpan`](crate::TextSpan) or an [`InlineBox`](crate::InlineBox).
#[derive(Debug, Clone)]
pub enum TextElement<'a> {
    /// Text contributed by a root text entity or a [`TextSpan`](crate::TextSpan).
    Text {
        /// The text.
        text: &'a str,
        /// The font face and variations.
        font: &'a TextFont,
        /// Text color.
        color: Color,
        /// Line height.
        line_height: LineHeight,
        /// Letter spacing.
        letter_spacing: LetterSpacing,
    },
    /// Space reserved in the layout by an [`InlineBox`](crate::InlineBox).
    Box(&'a crate::InlineBox),
}

impl TextPipeline {
    /// Shapes and lays out text spans into the computed buffer.
    ///
    /// Negative or 0.0 font sizes will not be laid out.
    pub fn update_buffer<'a>(
        &mut self,
        fonts: &Assets<Font>,
        text_spans: impl Iterator<Item = (Entity, usize, TextElement<'a>)>,
        linebreak: LineBreak,
        justify: Justify,
        bounds: TextBounds,
        scale_factor: f32,
        computed: &mut ComputedTextBlock,
        font_cx: &mut FontCx,
        layout_cx: &mut LayoutCx,
        logical_viewport_size: Vec2,
        base_rem_size: RemSize,
    ) -> Result<(), TextError> {
        computed.entities.clear();
        computed.struts.clear();
        computed.cells.clear();
        computed.needs_rerender = false;
        computed.uses_rem_sizes = false;
        computed.uses_viewport_sizes = false;

        if scale_factor <= 0.0 {
            warn_once!("Text scale factor is <= 0.0. No text will be displayed.");
            return Err(TextError::DegenerateScaleFactor);
        }

        let mut sections: Vec<TextSectionView<'_>> = core::mem::take(&mut self.sections_buffer)
            .into_iter()
            .map(|_| -> TextSectionView<'_> { unreachable!() })
            .collect();

        let result = {
            for (index, (entity, depth, item)) in text_spans.enumerate() {
                match item {
                    TextElement::Text {
                        text,
                        font: text_font,
                        ..
                    } => {
                        match text_font.font_size {
                            crate::FontSize::Vw(_)
                            | crate::FontSize::Vh(_)
                            | crate::FontSize::VMin(_)
                            | crate::FontSize::VMax(_) => computed.uses_viewport_sizes = true,
                            crate::FontSize::Rem(_) => computed.uses_rem_sizes = true,
                            _ => (),
                        }

                        computed.entities.push(TextEntity {
                            entity,
                            depth,
                            font_smoothing: text_font.font_smoothing,
                        });

                        if text.is_empty() {
                            continue;
                        }

                        if matches!(text_font.font, FontSource::Handle(_))
                            && text_font.font.resolve_font_family(fonts).is_err()
                        {
                            return Err(TextError::NoSuchFont);
                        }

                        let logical_font_size = text_font
                            .font_size
                            .eval(logical_viewport_size, base_rem_size);

                        if logical_font_size <= 0.0 {
                            warn_once!(
                        "Text span {entity} has a font size <= 0.0. Nothing will be displayed."
                    );
                            continue;
                        }

                        const WARN_FONT_SIZE: f32 = 1000.0;
                        if logical_font_size > WARN_FONT_SIZE {
                            warn_once!(
                        "Text span {entity} has an excessively large font size ({} with scale factor {}). \
                        Extremely large font sizes will cause performance issues with font atlas \
                        generation and high memory usage.",
                        logical_font_size,
                        scale_factor,
                    );
                        }

                        sections.push(TextSectionView {
                            entity,
                            index,
                            text_item: item,
                            logical_font_size,
                        });
                    }
                    TextElement::Box(_inline_box) => {
                        computed.entities.push(TextEntity {
                            entity,
                            depth,
                            font_smoothing: FontSmoothing::default(),
                        });

                        sections.push(TextSectionView {
                            entity,
                            index,
                            text_item: item,
                            logical_font_size: 0.,
                        });
                    }
                }
            }

            self.text_buffer.clear();
            for section in &sections {
                match section.text_item {
                    TextElement::Text { text, .. } => {
                        self.text_buffer.push_str(text);
                    }
                    TextElement::Box(_inline_box) => {}
                }
            }

            // BYO/OS: see `hard`.
            layout_cx.0.has_whole_advances = sections.iter().any(|s| match s.text_item {
                TextElement::Text { font, .. } => font.font_smoothing == FontSmoothing::None,
                TextElement::Box(_) => false,
            });
            let text = self.text_buffer.as_str();
            let layout = &mut computed.layout;
            // BYO/OS: see `vertical.rs`
            let writing = computed.place.writing;
            let turns = match writing.is_vertical() {
                true => vertical::parts(text, computed.combine_digits),
                false => Vec::new(),
            };
            let has_cells = turns.iter().any(|t| matches!(t.1, Turn::Together(_)));
            // BYO/OS: see `ComputedTextBlock::line_box`.
            let mut probes: Vec<(u32, FontFamily<'static>, f32, &TextFont)> = Vec::new();

            let plain = FontFeatures::builder()
                .set(FontFeatureTag::STANDARD_LIGATURES, 0)
                .set(FontFeatureTag::CONTEXTUAL_LIGATURES, 0)
                .set(FontFeatureTag::CONTEXTUAL_ALTERNATES, 0)
                .build();
            // BYO/OS: again once it is known how wide digits are that share a place
            loop {
                probes.clear();
                let mut builder =
                    layout_cx
                        .0
                        .ranged_builder(&mut (*font_cx), text, scale_factor, true);

                match linebreak {
                    LineBreak::AnyCharacter => {
                        builder.push_default(StyleProperty::WordBreak(WordBreak::BreakAll));
                    }
                    LineBreak::WordOrCharacter => {
                        builder.push_default(StyleProperty::OverflowWrap(OverflowWrap::Anywhere));
                    }
                    LineBreak::NoWrap => {
                        builder.push_default(StyleProperty::TextWrapMode(TextWrapMode::NoWrap));
                    }
                    LineBreak::WordBoundary => {
                        builder.push_default(StyleProperty::WordBreak(WordBreak::Normal));
                    }
                }

                let mut start = 0;
                for section in &sections {
                    match &section.text_item {
                        TextElement::Text {
                            text,
                            font: text_font,
                            color: _,
                            line_height,
                            letter_spacing,
                        } => {
                            let end = start + text.len();
                            let range = start..end;
                            start = end;

                            if range.is_empty() {
                                continue;
                            }

                            let text_font: &TextFont = text_font;
                            let resolved_family = text_font.font.resolve_font_family(fonts)?;

                            // All fonts have the letters of ASCII.
                            if !text.is_ascii()
                                && let Some(first) = first_family(&resolved_family)
                            {
                                let index = section.index as u32;
                                probes.push((index, first, section.logical_font_size, text_font));
                            }

                            builder.push(StyleProperty::FontFamily(resolved_family), range.clone());
                            builder.push(
                                StyleProperty::Brush(TextBrush::new(
                                    section.index as u32,
                                    text_font.font_smoothing,
                                )),
                                range.clone(),
                            );
                            builder.push(
                                StyleProperty::FontSize(section.logical_font_size),
                                range.clone(),
                            );
                            builder
                                .push(StyleProperty::LineHeight(line_height.eval()), range.clone());
                            builder.push(
                                StyleProperty::LetterSpacing(letter_spacing.eval(base_rem_size)),
                                range.clone(),
                            );
                            builder.push(
                                StyleProperty::FontWeight(text_font.weight.into()),
                                range.clone(),
                            );
                            builder.push(
                                StyleProperty::FontWidth(text_font.width.into()),
                                range.clone(),
                            );
                            builder.push(
                                StyleProperty::FontStyle(text_font.style.into()),
                                range.clone(),
                            );
                            // BYO/OS: letters that are joined, or change next to others, have no drawing of their own, and no space for what makes
                            // them special. Other scripts can't do without that.
                            let is_hard = text_font.font_smoothing == FontSmoothing::None;
                            let is_plain = |c: char| c < '\u{590}' || !c.is_alphabetic();
                            let features = match is_hard && text.chars().all(is_plain) {
                                true => &plain,
                                false => &text_font.font_features,
                            };
                            builder
                                .push(StyleProperty::FontFeatures(features.into()), range.clone());
                            builder.push(
                                StyleProperty::FontVariations((&text_font.font_variations).into()),
                                range.clone(),
                            );
                            // BYO/OS: see `TextFont::language`
                            let language = text_font.language.as_deref();
                            if let Some(Ok(language)) = language.map(parley::style::Language::parse)
                            {
                                builder.push(StyleProperty::Locale(Some(language)), range.clone());
                            }
                            for (part, turn) in &turns {
                                let part = part.start.max(range.start)..part.end.min(range.end);
                                if part.is_empty() || *turn == Turn::Turned {
                                    continue;
                                }
                                let mut brush =
                                    TextBrush::new(section.index as u32, text_font.font_smoothing);
                                brush.turn = *turn;
                                builder.push(StyleProperty::Brush(brush), part.clone());
                                if let Turn::Together(number) = turn {
                                    let cell = computed.cells.iter().find(|c| c.number == *number);
                                    let spacing = cell.map_or(0.0, |c| c.spacing / scale_factor);
                                    builder.push(StyleProperty::LetterSpacing(spacing), part);
                                } else {
                                    let features =
                                        features.with(FontFeatureTag::new(b"vert"));
                                    builder.push(
                                        StyleProperty::FontFeatures((&features).into()),
                                        part,
                                    );
                                }
                            }
                        }
                        TextElement::Box(inline_box) => {
                            let size = inline_box.size * scale_factor;
                            builder.push_inline_box(parley::InlineBox {
                                id: section.entity.to_bits(),
                                kind: inline_box.kind.into(),
                                index: start,
                                width: size.x,
                                height: size.y,
                            });
                        }
                    };
                }

                builder.build_into(layout, text);
                if !has_cells || !computed.cells.is_empty() {
                    break;
                }
                layout.break_all_lines(None);
                computed.cells.extend(cells_of(layout));
                if computed.cells.is_empty() {
                    break;
                }
            }
            layout_with_bounds(layout, bounds.exchanged(writing), justify);
            for (index, family, size, font) in probes {
                let mut probe = Layout::new();
                let mut builder =
                    layout_cx
                        .0
                        .ranged_builder(&mut (*font_cx), " ", scale_factor, true);
                builder.push_default(StyleProperty::FontFamily(family));
                builder.push_default(StyleProperty::FontSize(size));
                builder.push_default(StyleProperty::FontWeight(font.weight.into()));
                builder.push_default(StyleProperty::FontWidth(font.width.into()));
                builder.push_default(StyleProperty::FontStyle(font.style.into()));
                builder.push_default(StyleProperty::FontVariations(
                    (&font.font_variations).into(),
                ));
                builder.build_into(&mut probe, " ");
                probe.break_all_lines(None);
                if let Some(line) = probe.get(0) {
                    let metrics = line.metrics();
                    computed
                        .struts
                        .push((index, metrics.ascent, metrics.descent));
                }
            }
            Ok(())
        };

        sections.clear();
        self.sections_buffer = sections
            .into_iter()
            .map(|_| -> TextSectionView<'static> { unreachable!() })
            .collect();

        result
    }

    /// Queues text for measurement.
    pub fn create_text_measure<'a>(
        &mut self,
        entity: Entity,
        fonts: &Assets<Font>,
        text_spans: impl Iterator<Item = (Entity, usize, TextElement<'a>)>,
        scale_factor: f32,
        layout: &TextLayout,
        computed: &mut ComputedTextBlock,
        font_system: &mut FontCx,
        layout_cx: &mut LayoutCx,
        logical_viewport_size: Vec2,
        base_rem_size: RemSize,
    ) -> Result<TextMeasureInfo, TextError> {
        // BYO/OS: the page is turned if lines are vertical. What is measured here is always about the lines.
        computed.place.writing = layout.writing;
        computed.combine_digits = layout.combine_digits;
        let min_content_bounds = TextBounds::new_horizontal(0.0).exchanged(layout.writing);

        computed.needs_rerender = false;

        self.update_buffer(
            fonts,
            text_spans,
            layout.linebreak,
            layout.justify,
            min_content_bounds,
            scale_factor,
            computed,
            font_system,
            layout_cx,
            logical_viewport_size,
            base_rem_size,
        )?;

        let layout_buffer = &mut computed.layout;
        let min_width_content_size = buffer_dimensions(layout_buffer);

        layout_with_bounds(layout_buffer, TextBounds::UNBOUNDED, layout.justify);
        let max_width_content_size = buffer_dimensions(layout_buffer);

        Ok(TextMeasureInfo {
            min: min_width_content_size,
            max: max_width_content_size,
            entity,
        })
    }

    /// Update [`TextLayoutInfo`] with the new [`PositionedGlyph`] layout.
    pub fn update_text_layout_info(
        &mut self,
        layout_info: &mut TextLayoutInfo,
        font_atlas_set: &mut FontAtlasSet,
        textures: &mut Assets<Image>,
        computed: &mut ComputedTextBlock,
        scale_cx: &mut ScaleCx,
        bounds: TextBounds,
        justify: Justify,
        hinting: FontHinting,
    ) -> Result<(), TextError> {
        computed.needs_rerender = false;
        layout_info.clear();

        // BYO/OS: see `vertical.rs`
        let writing = computed.place.writing;
        let is_vertical = writing.is_vertical();
        layout_with_bounds(&mut computed.layout, bounds.exchanged(writing), justify);
        computed.place.width = bounds.width.unwrap_or(computed.layout.height());
        let layout = &computed.layout;
        layout_info.scale_factor = layout.scale();

        for (line_index, line) in layout.lines().enumerate() {
            // BYO/OS: letters of other fonts don't move the line.
            let line_box = computed.line_box(line_index);
            let line_shift = line_box.map_or(0.0, |b| b.baseline - line.metrics().baseline);
            let (top, bottom) = line_box.map_or((0.0, 0.0), |b| (b.min, b.max));
            let baseline = line_box.map_or(0.0, |b| b.baseline);
            // The middle of a vertical line. Everything in it is around that, whatever font it has.
            let middle_of_line = match writing {
                Writing::VerticalRl => computed.place.width - (top + bottom) / 2.0,
                _ => (top + bottom) / 2.0,
            };
            let mut cell_start = (0, 0.0, 0.0);
            // Lines that are centered or at the right start at a whole pixel, too, so that they aren't blurred.
            let start = line.metrics().offset;
            let start_shift = start.round() - start;
            for item in line.items() {
                match item {
                    PositionedLayoutItem::GlyphRun(glyph_run) => {
                        let section_index = glyph_run.style().brush.section_index;
                        let font_smoothing = glyph_run.style().brush.font_smoothing;
                        let run = glyph_run.run();
                        let font = run.font();
                        let font_size = run.font_size();
                        let coords = run.normalized_coords();
                        let is_same = |f: &GlyphFont| {
                            f.font == *font && f.size == font_size && f.coords == *coords
                        };
                        let known = layout_info.fonts.iter().position(is_same);
                        let font_index = known.unwrap_or(layout_info.fonts.len()) as u32;
                        if known.is_none() {
                            layout_info.fonts.push(GlyphFont {
                                font: font.clone(),
                                size: font_size,
                                coords: coords.to_vec(),
                            });
                        }
                        let variations_hash = FixedHasher.hash_one(coords);
                        let font_atlas_key = FontAtlasKey {
                            id: font.data.id() as u32,
                            index: font.index,
                            font_size_bits: font_size.to_bits(),
                            variations_hash,
                            hinting,
                            font_smoothing,
                        };

                        let Some(font_ref) =
                            FontRef::from_index(font.data.as_ref(), font.index as usize)
                        else {
                            return Err(TextError::NoSuchFont);
                        };

                        let turn = glyph_run.style().brush.turn;
                        let middle = match is_vertical {
                            true => vertical::middle(&font_ref, &mut scale_cx.0) * font_size,
                            false => 0.0,
                        };
                        let mut last_upright = (0.0, Vec2::ZERO);
                        let mut maybe_scaler = None;

                        // BYO/OS: glyphs that are all whole pixels wide are those of a font that is made of
                        // pixels. After one of another font, they would be between two of them, and blurred.
                        let is_whole = |x: f32| (x - x.round()).abs() < 0.01;
                        let mut glyphs = glyph_run.positioned_glyphs();
                        let has_pixels = glyphs.all(|g| is_whole(g.advance));
                        let run_start = glyph_run.offset() + start_shift;
                        let run_shift = match has_pixels {
                            true => start_shift + run_start.round() - run_start,
                            false => start_shift,
                        };

                        for glyph in glyph_run.positioned_glyphs() {
                            let Ok(glyph_id) = u16::try_from(glyph.id) else {
                                continue;
                            };

                            let is_upright = match turn {
                                Turn::Turned => false,
                                Turn::Upright | Turn::Together(_) => true,
                                Turn::IfReplaced => vertical::is_replaced(&font_ref, glyph_id),
                            };
                            let is_turned = is_vertical && !is_upright;

                            let font_atlases = font_atlas_set.entry(font_atlas_key).or_default();

                            // BYO/OS: where it begins, in parts of a pixel. It is drawn for that, and then put at a
                            // whole one, as it would be blurred otherwise.
                            let is_smooth = font_smoothing != FontSmoothing::None;
                            let parts = match is_smooth && !is_vertical {
                                true => ((glyph.x + run_shift) * PLACES as f32).round() as i32,
                                false => 0,
                            };
                            let place = parts.rem_euclid(PLACES) as u8;

                            let mut atlas_info = match get_glyph_atlas_info(
                                font_atlases,
                                crate::GlyphCacheKey {
                                    glyph_id,
                                    is_turned,
                                    place,
                                },
                            ) {
                                Some(info) => info,
                                None => {
                                    if maybe_scaler.is_none() {
                                        let font_id = [font.data.id(), font.index.into()];
                                        let hint = hinting.is_enabled()
                                            && !is_vertical
                                            && font_smoothing == FontSmoothing::AntiAliased;
                                        maybe_scaler = Some(
                                            scale_cx
                                                .0
                                                .builder_with_id(font_ref, font_id)
                                                .size(font_size)
                                                .hint(hint)
                                                .normalized_coords(coords)
                                                .build(),
                                        );
                                    }
                                    let scaler = maybe_scaler.as_mut().unwrap();
                                    // BYO/OS: see `hard`. What has colors stays as it is.
                                    let mut texture = crate::font_atlas::get_outlined_glyph_texture(
                                        scaler,
                                        glyph_id,
                                        font_smoothing,
                                        is_turned,
                                    );
                                    if font_smoothing == FontSmoothing::None
                                        && matches!(texture, Ok((_, _, true)))
                                        && let Some(glyph) = scale_cx.1.glyph(
                                            (font.data.as_ref(), font.data.id(), font.index),
                                            font_size,
                                            coords,
                                            glyph_id,
                                        )
                                    {
                                        texture = Ok(crate::font_atlas::hard_glyph_texture(&glyph, is_turned));
                                    }
                                    if is_smooth
                                        && !is_vertical
                                        && matches!(texture, Ok((_, _, true)))
                                        && let Some(smooth) = scale_cx.2.glyph(
                                            (font.data.as_ref(), font.data.id(), font.index),
                                            font_size,
                                            coords,
                                            glyph_id,
                                            place,
                                            font_smoothing == FontSmoothing::Strips,
                                        )
                                    {
                                        texture = Ok(smooth);
                                    }
                                    let added = texture.and_then(|texture| {
                                        crate::font_atlas::add_texture_to_atlas(
                                            font_atlases,
                                            textures,
                                            texture,
                                            font_smoothing,
                                            crate::GlyphCacheKey {
                                                glyph_id,
                                                is_turned,
                                                place,
                                            },
                                        )
                                    });
                                    match added {
                                        // BYO/OS: fonts with pictures have none for their space.
                                        Err(TextError::FailedToGetGlyphImage(_)) => continue,
                                        added => added?,
                                    }
                                }
                            };

                            atlas_info.has_strips = atlas_info.is_alpha_mask
                                && font_smoothing == FontSmoothing::Strips;

                            let mut glyph_pos =
                                Vec2::new(glyph.x + run_shift, glyph.y + line_shift);
                            if is_vertical {
                                // How far it is above what letters stand on, and where in the line
                                let (rise, at) = (baseline - glyph_pos.y, glyph_pos.x);
                                glyph_pos = if is_turned {
                                    Vec2::new((middle_of_line - middle).round() + rise, at)
                                } else if let Turn::Together(number) = turn
                                    && let Some(cell) =
                                        computed.cells.iter().find(|c| c.number == number)
                                {
                                    if cell_start.0 != number {
                                        cell_start = (number, at, 0.0);
                                    }
                                    let (_, start, before) = cell_start;
                                    cell_start.2 += cell.spacing;
                                    Vec2::new(
                                        (middle_of_line - cell.width / 2.0).round() + at
                                            - start
                                            - before,
                                        (start + font_size / 2.0 + middle).round(),
                                    )
                                } else if glyph.advance > 0.0 {
                                    let half = glyph.advance / 2.0;
                                    let x = (middle_of_line - half).round();
                                    let y = (at + half + middle).round();
                                    last_upright = (at, Vec2::new(x, y));
                                    Vec2::new(x, y - rise)
                                } else {
                                    // An accent, which belongs to what is before it
                                    let (start, place) = last_upright;
                                    place + Vec2::new(at - start, -rise)
                                };
                            }
                            let size = atlas_info.rect.size();

                            // BYO/OS: what is lost below
                            let rest = match is_smooth && !is_vertical {
                                true => Vec2::new(
                                    glyph_pos.x - parts.div_euclid(PLACES) as f32,
                                    glyph_pos.y - glyph_pos.y.round(),
                                ),
                                false => Vec2::ZERO,
                            };

                            layout_info.glyphs.push(PositionedGlyph {
                                position: size / 2.
                                    + if font_smoothing == FontSmoothing::None {
                                        // BYO/OS: what is nearly whole is.
                                        (glyph_pos + 0.01).floor()
                                    } else if !is_vertical {
                                        // BYO/OS: the rest of it is in the picture.
                                        Vec2::new(parts.div_euclid(PLACES) as f32, glyph_pos.y.round())
                                    } else {
                                        glyph_pos
                                    }
                                    + atlas_info.offset,
                                atlas_info,
                                section_index,
                                line_index: line_index as u32,
                                glyph: glyph_id,
                                is_turned,
                                rest,
                                font_index,
                            });
                        }

                        let bounds = Rect::new(
                            glyph_run.offset(),
                            line.metrics().block_min_coord,
                            glyph_run.offset() + glyph_run.advance(),
                            line.metrics().block_max_coord,
                        );
                        if is_vertical {
                            let metrics = run.metrics();
                            layout_info.run_geometry.push(RunGeometry {
                                section_index,
                                bounds: computed.place.to_page((top, bottom), bounds),
                                strikethrough_y: middle_of_line - metrics.strikethrough_size / 2.0,
                                strikethrough_thickness: metrics.strikethrough_size,
                                // At the right, in Mongolian and Japanese
                                underline_y: (middle_of_line + font_size * 0.54).round(),
                                // The same for all fonts in a line
                                underline_thickness: (font_size / 14.0).round().max(1.0),
                                is_vertical,
                            });
                            continue;
                        }
                        layout_info.run_geometry.push(RunGeometry {
                            section_index,
                            bounds,
                            strikethrough_y: glyph_run.baseline() + line_shift
                                - run.metrics().strikethrough_offset,
                            strikethrough_thickness: run.metrics().strikethrough_size,
                            underline_y: glyph_run.baseline() + line_shift
                                - run.metrics().underline_offset,
                            underline_thickness: run.metrics().underline_size,
                            is_vertical,
                        });
                    }
                    PositionedLayoutItem::InlineBox(inline_box) => {
                        let min = Vec2::new(inline_box.x, inline_box.y);
                        layout_info.inline_boxes.push((
                            Entity::from_bits(inline_box.id),
                            inline_box.kind.into(),
                            Rect {
                                min,
                                max: min + Vec2::new(inline_box.width, inline_box.height),
                            },
                        ));
                    }
                }
            }
        }

        layout_info.size =
            writing.exchanged(Vec2::new(layout.full_width(), layout.height()).ceil());

        Ok(())
    }
}

/// BYO/OS: a font with its size in physical pixels, and where it is on each of its axes
#[derive(Clone, Debug, PartialEq)]
pub struct GlyphFont {
    /// Its file
    pub font: parley::FontData,
    /// In physical pixels
    pub size: f32,
    /// From -1 to 1 for each axis, as in `avar`, times 16384
    pub coords: Vec<i16>,
}

/// BYO/OS: the font that a text is meant to have, without those for the letters that are missing in it
fn first_family(family: &FontFamily<'_>) -> Option<FontFamily<'static>> {
    let name = match family {
        FontFamily::Single(name) => name,
        FontFamily::List(all) => all.first()?,
        FontFamily::Source(_) => return None,
    };
    Some(FontFamily::Single(match name {
        FontFamilyName::Named(name) => FontFamilyName::Named(name.clone().into_owned().into()),
        FontFamilyName::Generic(generic) => FontFamilyName::Generic(*generic),
    }))
}

/// Render information for a corresponding text block.
///
/// Contains scaled glyphs and their size. Generated via [`TextPipeline::update_text_layout_info`] when an entity has
/// [`TextLayout`] and [`ComputedTextBlock`] components.
#[derive(Component, Clone, Debug, Reflect)]
#[reflect(Component, Default, Debug, Clone)]
pub struct TextLayoutInfo {
    /// The target scale factor for this text layout
    pub scale_factor: f32,
    /// Scaled and positioned glyphs in screenspace
    pub glyphs: Vec<PositionedGlyph>,
    /// BYO/OS: the fonts that these are of
    #[reflect(ignore)]
    pub fonts: Vec<GlyphFont>,
    /// Geometry of each text run used to render text decorations like background colors, strikethrough, and underline.
    /// A run in `bevy_text` is a contiguous sequence of glyphs on a line that share the same text attributes like font,
    /// font size, and line height. A text entity that extends over multiple lines will have multiple corresponding runs.
    ///
    /// The coordinates are unscaled and relative to the top left corner of the text layout.
    pub run_geometry: Vec<RunGeometry>,
    /// The size of the text layout in physical pixels
    pub size: Vec2,
    /// Cursor visibility, size and position for editing
    pub cursor: Option<(bool, Rect)>,
    /// Selection rects
    pub selection_rects: Vec<Rect>,
    /// Underline rects for the active IME preedit/compose region.
    /// Should only have values when composition is in progress.
    pub preedit_underline_rects: Vec<Rect>,
    /// inline boxes
    pub inline_boxes: Vec<(Entity, crate::InlineBoxKind, Rect)>,
}

impl TextLayoutInfo {
    /// Clear the layout, retaining capacity
    pub fn clear(&mut self) {
        self.scale_factor = 1.;
        self.glyphs.clear();
        self.fonts.clear();
        self.inline_boxes.clear();
        self.run_geometry.clear();
        self.size = Vec2::ZERO;
        self.cursor = None;
        self.selection_rects.clear();
        self.preedit_underline_rects.clear();
    }
}

impl Default for TextLayoutInfo {
    fn default() -> Self {
        Self {
            scale_factor: 1.,
            glyphs: Default::default(),
            fonts: Default::default(),
            run_geometry: Default::default(),
            size: Vec2::ZERO,
            cursor: None,
            selection_rects: Default::default(),
            preedit_underline_rects: Default::default(),
            inline_boxes: Default::default(),
        }
    }
}

/// Geometry of a text run used to render text decorations like background colors, strikethrough, and underline.
/// A run in `bevy_text` is a contiguous sequence of glyphs on a line that share the same text attributes like font,
/// font size, and line height.
#[derive(Default, Debug, Clone, Reflect)]
pub struct RunGeometry {
    /// The index of the text entity in [`ComputedTextBlock`] that this run belongs to.
    pub section_index: u32,
    /// Bounding box around the text run.
    pub bounds: Rect,
    /// Y position of the strikethrough in the text layout.
    pub strikethrough_y: f32,
    /// Strikethrough stroke thickness.
    pub strikethrough_thickness: f32,
    /// Y position of the underline in the text layout.
    pub underline_y: f32,
    /// Underline stroke thickness.
    pub underline_thickness: f32,
    /// BYO/OS: lines go from top to bottom, so that what is called `y` here is from the left.
    pub is_vertical: bool,
}

impl RunGeometry {
    /// Returns the center of the strikethrough in the text layout.
    pub fn strikethrough_position(&self) -> Vec2 {
        self.at(self.strikethrough_y + 0.5 * self.strikethrough_thickness)
    }

    /// Returns the size of the strikethrough.
    pub fn strikethrough_size(&self) -> Vec2 {
        self.long(self.strikethrough_thickness)
    }

    /// Returns the center of the underline in the text layout.
    pub fn underline_position(&self) -> Vec2 {
        self.at(self.underline_y + 0.5 * self.underline_thickness)
    }

    /// Returns the size of the underline.
    pub fn underline_size(&self) -> Vec2 {
        self.long(self.underline_thickness)
    }

    /// BYO/OS: the middle of a line along the run
    fn at(&self, across: f32) -> Vec2 {
        if self.is_vertical {
            Vec2::new(across, self.bounds.center().y)
        } else {
            Vec2::new(self.bounds.center().x, across)
        }
    }

    /// BYO/OS: the size of a line along the run
    fn long(&self, thickness: f32) -> Vec2 {
        if self.is_vertical {
            Vec2::new(thickness, self.bounds.height())
        } else {
            Vec2::new(self.bounds.width(), thickness)
        }
    }
}

/// Size information for a corresponding [`ComputedTextBlock`] component.
///
/// Generated via [`TextPipeline::create_text_measure`].
#[derive(Debug)]
pub struct TextMeasureInfo {
    /// Minimum size for a text area in pixels, to be used when laying out widgets with taffy.
    pub min: Vec2,
    /// Maximum size for a text area in pixels, to be used when laying out widgets with taffy.
    pub max: Vec2,
    /// The entity that is measured.
    pub entity: Entity,
}

impl TextMeasureInfo {
    /// Computes the size of the text area within the provided bounds.
    pub fn compute_size(
        &mut self,
        bounds: TextBounds,
        computed: &mut ComputedTextBlock,
        _font_system: &mut FontCx,
    ) -> Vec2 {
        // Note that this arbitrarily adjusts the buffer layout. We assume the buffer is always 'refreshed'
        // whenever a canonical state is required.
        let layout = &mut computed.layout;
        layout.break_all_lines(bounds.width);
        layout.align(Alignment::Start, AlignmentOptions::default());
        buffer_dimensions(layout)
    }
}

/// BYO/OS: how wide digits are that share a place, and how much closer they are in the line because of that
fn cells_of(layout: &Layout<TextBrush>) -> Vec<Cell> {
    let mut cells: Vec<(Cell, f32, f32)> = Vec::new();
    for item in layout.lines().flat_map(|l| l.items()) {
        let PositionedLayoutItem::GlyphRun(run) = item else {
            continue;
        };
        let Turn::Together(number) = run.style().brush.turn else {
            continue;
        };
        let (width, count) = (run.advance(), run.glyphs().count() as f32);
        match cells.last_mut().filter(|c| c.0.number == number) {
            Some(cell) => {
                cell.0.width += width;
                cell.1 += count;
            }
            None => {
                let cell = Cell {
                    number,
                    width,
                    spacing: 0.0,
                };
                cells.push((cell, count, run.run().font_size()));
            }
        }
    }
    let cells = cells.into_iter().map(|(mut cell, count, size)| {
        cell.spacing = (size - cell.width) / count.max(1.0);
        cell
    });
    cells.collect()
}

fn layout_with_bounds(layout: &mut Layout<TextBrush>, bounds: TextBounds, justify: Justify) {
    layout.break_all_lines(bounds.width);
    layout.align(justify.into(), AlignmentOptions::default());
}

/// Calculate the size of the text area for the given buffer.
fn buffer_dimensions(buffer: &Layout<TextBrush>) -> Vec2 {
    let size = Vec2::new(buffer.full_width(), buffer.height());
    if size.is_finite() {
        size.ceil()
    } else {
        Vec2::ZERO
    }
}

/// Discards stale data cached in the font system.
pub(crate) fn trim_source_cache(mut font_cx: ResMut<FontCx>) {
    // A trim age of 2 was found to reduce frame time variance vs age of 1 when tested with dynamic text.
    // See https://github.com/bevyengine/bevy/pull/15037
    //
    // We assume only text updated frequently benefits from the shape cache (e.g. animated text, or
    // text that is dynamically measured for UI).
    font_cx.source_cache.prune(2, false);
}

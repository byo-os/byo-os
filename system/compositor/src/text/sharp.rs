//! Letters in the size that one sees them in, if the view that they are in has a `scale`. The text isn't laid out again for that,
//! so lines stay as they are. See “Larger and smaller” in `TEXT.md`.

use bevy::math::Affine2;
#[cfg(feature = "gpu")]
use bevy::math::Mat2;
use bevy::prelude::*;
use bevy::text::smooth::Style;
use bevy::text::{
    FontAtlasSet, FontSmoothing, PositionedGlyph, ScaleCx, TextLayoutInfo, sharp_glyphs,
};
use bevy::ui::UiGlobalTransform;
use bevy::window::RequestRedraw;
#[cfg(feature = "gpu")]
use bevy::{
    render::Extract,
    ui_render::{ExtractedGlyph, ExtractedUiItem, ExtractedUiNode, ExtractedUiNodes},
};

use crate::render::detail;

/// Something is as large as it will be if it has been so for so many frames. Until then, letters are those from before.
const STILL: u8 = 3;
/// What is pressed gets this small for a moment, and nobody would see a difference.
const NEARLY_ONE: std::ops::Range<f32> = 0.94..1.01;
/// Below this, [`detail`] draws all of it with more pixels instead.
const LEAST: f32 = 0.75;
/// Nobody sees more of letters that are so many pixels high.
const LARGEST: f32 = 400.0;
/// Pictures of letters in so many sizes are kept.
const MOST_SIZES: usize = 48;

/// Pictures of these letters
#[derive(Resource, Default)]
pub struct Pictures {
    atlases: FontAtlasSet,
    /// What they were drawn with
    style: Style,
}

impl Pictures {
    pub fn atlases(&self) -> &FontAtlasSet {
        &self.atlases
    }
}

#[derive(Component)]
pub struct Sharp {
    /// How much larger the letters are than they were laid out. They are only used if it isn't 1.
    times: f32,
    /// How far after a whole pixel the text began when they were drawn
    from: Vec2,
    glyphs: Vec<PositionedGlyph>,
    /// What both should be, and for how many frames that was so
    wanted: (f32, Vec2),
    still: u8,
}

impl Sharp {
    /// The letters, and how many times they are as large as those of the text. So are their places.
    pub fn glyphs(&self) -> Option<(&[PositionedGlyph], f32)> {
        (self.times != 1.0).then_some((&self.glyphs, self.times))
    }
}

/// How much larger letters should be than they were laid out, if that is so many pixels
fn wanted(scale: f32, size: f32) -> f32 {
    if !scale.is_finite() || scale < LEAST || NEARLY_ONE.contains(&scale) {
        return 1.0;
    }
    scale.min((LARGEST / size).max(1.0))
}

/// How far after a whole pixel of the screen something begins. It doesn't matter if it is turned.
fn part_of_pixel(place: Affine2, times: f32) -> Vec2 {
    let (x, y) = (place.matrix2.x_axis, place.matrix2.y_axis);
    let is_upright =
        x.abs_diff_eq(Vec2::new(times, 0.0), 1e-3) && y.abs_diff_eq(Vec2::new(0.0, times), 1e-3);
    if !is_upright || !place.translation.is_finite() {
        return Vec2::ZERO;
    }
    let part = place.translation - place.translation.floor();
    // As good as whole
    Vec2::select(part.cmpgt(Vec2::splat(0.99)), Vec2::ZERO, part)
}

#[allow(clippy::type_complexity)]
pub fn sharpen(
    mut commands: Commands,
    mut texts: Query<(
        Entity,
        Ref<TextLayoutInfo>,
        &TextFont,
        (&UiGlobalTransform, &ComputedNode),
        &InheritedVisibility,
        &mut TextColor,
        Option<&mut Sharp>,
    )>,
    mut pictures: ResMut<Pictures>,
    mut images: ResMut<Assets<Image>>,
    mut scale_cx: ResMut<ScaleCx>,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    // Those that aren't used any more are only found by beginning again.
    let is_full = pictures.atlases.len() > MOST_SIZES || pictures.style != scale_cx.2.style;
    if is_full {
        pictures.atlases.clear();
        pictures.style = scale_cx.2.style;
    }
    for (entity, info, font, (transform, node), visibility, mut color, sharp) in &mut texts {
        let size = info.fonts.iter().map(|f| f.size).fold(1.0, f32::max);
        // Letters of whole pixels stay as they are.
        let can = visibility.get() && font.font_smoothing != FontSmoothing::None;
        let wanted = match can {
            true => wanted(detail::scale_of(transform.matrix2), size),
            false => 1.0,
        };
        let from = match wanted == 1.0 {
            true => Vec2::ZERO,
            false => {
                let place = Affine2::from(*transform);
                let corner = Affine2::from_translation(node.content_box().min);
                part_of_pixel(place * corner, wanted)
            }
        };
        let mut draw = |times| {
            // So that it is drawn again
            color.set_changed();
            let atlases = &mut pictures.atlases;
            let smoothing = font.font_smoothing;
            sharp_glyphs(
                &info,
                (times, from),
                smoothing,
                atlases,
                &mut images,
                &mut scale_cx,
            )
        };
        let Some(mut sharp) = sharp else {
            if wanted != 1.0 {
                // What is new is so from the start.
                let is_new = info.is_changed();
                let times = if is_new { wanted } else { 1.0 };
                commands.entity(entity).insert(Sharp {
                    times,
                    from,
                    glyphs: if is_new { draw(times) } else { Vec::new() },
                    wanted: (wanted, from),
                    still: 0,
                });
                redraw.write(RequestRedraw);
            }
            continue;
        };
        let is_same = |times: f32, place: Vec2| {
            // Nobody sees less, and it would be drawn anew for nothing.
            times == wanted && place.abs_diff_eq(from, 0.05)
        };
        if !is_same(sharp.wanted.0, sharp.wanted.1) {
            sharp.wanted = (wanted, from);
            sharp.still = 0;
        }
        let is_done = is_same(sharp.times, sharp.from);
        let waits = !is_done && sharp.still < STILL && !info.is_changed();
        let times = match waits {
            true => {
                sharp.still += 1;
                redraw.write(RequestRedraw);
                sharp.times
            }
            false => wanted,
        };
        if times == 1.0 && wanted == 1.0 {
            color.set_changed();
            commands.entity(entity).remove::<Sharp>();
        } else if (!is_done && !waits) || is_full || info.is_changed() {
            sharp.glyphs = if times == 1.0 {
                Vec::new()
            } else {
                draw(times)
            };
            sharp.times = times;
            sharp.from = from;
        }
    }
}

/// Exchange the letters that Bevy would draw.
#[cfg(feature = "gpu")]
pub fn extract(
    mut commands: Commands,
    mut extracted: ResMut<ExtractedUiNodes>,
    texts: Extract<
        Query<(
            &Sharp,
            &bevy::text::ComputedTextBlock,
            &TextColor,
            &ComputedNode,
            &UiGlobalTransform,
        )>,
    >,
    sections: Extract<Query<&TextColor>>,
) {
    let extracted = &mut *extracted;
    for changed in &extracted.changed {
        let Ok((sharp, block, color, node, transform)) = texts.get(changed.entity()) else {
            continue;
        };
        let (Some((glyphs, times)), Some((_, nodes))) =
            (sharp.glyphs(), extracted.uinodes.get_mut(changed))
        else {
            continue;
        };
        let place = Affine2::from(*transform) * Affine2::from_translation(node.content_box().min);
        let mut old = None;
        nodes.retain(|entity, node| {
            // Shadows are next to that, and don't need it.
            let is_text = matches!(node.item, ExtractedUiItem::Glyphs { .. })
                && node.transform.abs_diff_eq(place, 1e-3);
            if is_text {
                commands.entity(*entity).despawn();
                old.get_or_insert((node.z_order, node.clip.clone()));
            }
            !is_text
        });
        let Some((z_order, clip)) = old else {
            continue;
        };
        let mut transform = place * Affine2::from_scale(Vec2::splat(1.0 / times));
        // Only what has exactly this size gets strips.
        if transform.matrix2.abs_diff_eq(Mat2::IDENTITY, 1e-3) {
            transform.matrix2 = Mat2::IDENTITY;
        }
        let color_of = |section: u32| {
            let entity = block.entities().get(section as usize)?.entity;
            sections.get(entity).ok()
        };
        for run in glyphs.chunk_by(|a, b| a.atlas_info.texture == b.atlas_info.texture) {
            let all = run.iter().map(|glyph| ExtractedGlyph {
                color: match glyph.atlas_info.is_alpha_mask {
                    true => color_of(glyph.section_index).unwrap_or(color).to_linear(),
                    false => LinearRgba::WHITE,
                },
                translation: glyph.position,
                rect: glyph.atlas_info.rect,
                is_letter: glyph.atlas_info.is_alpha_mask,
                has_strips: glyph.atlas_info.has_strips,
            });
            let node = ExtractedUiNode {
                z_order,
                clip: clip.clone(),
                image: run[0].atlas_info.texture,
                transform,
                item: ExtractedUiItem::Glyphs {
                    glyphs: all.collect(),
                },
            };
            nodes.insert(commands.spawn_empty().id(), node);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{app, send, wait_for_letters};

    /// The same letters at the same places, with more pixels
    #[test]
    fn letters_are_as_sharp_as_they_are_large() {
        let mut app = app();
        send(
            &mut app,
            "+view v class=\"w-40 flex-col\" scale=2 { +text t content=\"Some words in a few lines, and more of them\" }",
        );
        wait_for_letters(&mut app);
        let look = |app: &mut App| {
            let world = app.world_mut();
            let mut all = world.query::<(&TextLayoutInfo, Option<&Sharp>)>();
            let found = all.iter(world).find(|(i, _)| !i.glyphs.is_empty());
            let (info, sharp) = found.expect("there is a text");
            let lines = info.glyphs.iter().map(|g| g.line_index).max();
            let sharp = sharp.and_then(Sharp::glyphs).map(|(glyphs, times)| {
                assert_eq!(glyphs.len(), info.glyphs.len());
                for (new, old) in glyphs.iter().zip(&info.glyphs) {
                    let far = new.position / times - old.position - old.rest;
                    assert!(far.abs().max_element() <= 1.0, "{far}");
                }
                let high = |all: &[PositionedGlyph]| {
                    let all = all.iter().map(|g| g.atlas_info.rect.height());
                    all.fold(0.0, f32::max)
                };
                assert!(high(glyphs) > high(&info.glyphs) * (times - 0.3));
                times
            });
            (lines, sharp)
        };
        let (lines, times) = look(&mut app);
        assert_eq!(times, Some(2.0));
        // While it changes, they stay as they are.
        send(&mut app, "@view v scale=3");
        assert_eq!(look(&mut app), (lines, Some(2.0)));
        (0..5).for_each(|_| app.update());
        assert_eq!(look(&mut app), (lines, Some(3.0)));
        send(&mut app, "@view v scale=1");
        (0..5).for_each(|_| app.update());
        assert_eq!(look(&mut app), (lines, None));
    }

    #[test]
    fn how_large_letters_are() {
        for (scale, size, times) in [
            (1.0, 16.0, 1.0),
            (1.5, 16.0, 1.5),
            (0.8, 16.0, 0.8),
            // A button that is pressed
            (0.95, 16.0, 1.0),
            // All of it gets more pixels then.
            (0.5, 16.0, 1.0),
            (30.0, 40.0, 10.0),
            (2.0, 500.0, 1.0),
            (0.0, 16.0, 1.0),
            (f32::NAN, 16.0, 1.0),
        ] {
            assert_eq!(wanted(scale, size), times, "{scale} {size}");
        }
    }
}

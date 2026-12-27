//! Shadows without blur are rings around something. Bevy only makes them half as wide as they say, and those of what
//! is wide even less above and below it, so this makes them right after it has extracted them. `ring-2` and so on stay
//! as they are, as everything was made to look good with those.

use bevy::math::Vec2;
use bevy::prelude::*;
use bevy::render::sync_world::MainEntity;
use bevy::render::{Extract, ExtractSchedule, RenderApp};
use bevy::ui::{BoxShadow, ComputedUiRenderTargetInfo, ResolvedBorderRadius};
use bevy::ui_render::RenderUiSystems;
use bevy::ui_render::box_shadow::ExtractedBoxShadows;

use crate::props::view::ViewProps;

pub struct RingsPlugin;

impl Plugin for RingsPlugin {
    fn build(&self, app: &mut App) {
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.add_systems(
                ExtractSchedule,
                widen.after(RenderUiSystems::ExtractBoxShadows),
            );
        }
    }
}

/// How large a ring is, with its corners. Corners that aren't round stay like that.
fn ring(size: Vec2, radius: &ResolvedBorderRadius, spread: f32) -> (Vec2, ResolvedBorderRadius) {
    let round = |radius: Vec2| match radius.min_element() > 0.0 {
        true => (radius + spread).max(Vec2::ZERO),
        false => radius,
    };
    let radius = ResolvedBorderRadius {
        top_left: round(radius.top_left),
        top_right: round(radius.top_right),
        bottom_left: round(radius.bottom_left),
        bottom_right: round(radius.bottom_right),
    };
    (size + 2.0 * spread, radius)
}

fn widen(
    mut extracted: ResMut<ExtractedBoxShadows>,
    nodes: Extract<
        Query<(
            &ComputedNode,
            &BoxShadow,
            &ComputedUiRenderTargetInfo,
            &ViewProps,
        )>,
    >,
) {
    for (entity, (_, drawn)) in &mut extracted.box_shadows {
        let entity: &MainEntity = entity;
        let Ok((node, shadows, target, props)) = nodes.get(entity.id()) else {
            continue;
        };
        // Those that can't be seen aren't among them.
        let shown = shadows.iter().filter(|s| !s.color.is_fully_transparent());
        if shown.clone().count() != drawn.len() {
            continue;
        }
        // That of `ring-2` is the last one.
        let ours = shadows.len() - usize::from(props.tw_ring.is_some()).min(shadows.len());
        let shown = shadows.iter().enumerate();
        let shown = shown.filter(|(_, s)| !s.color.is_fully_transparent());
        for ((i, shadow), drawn) in shown.zip(drawn.values_mut()) {
            if i >= ours {
                continue;
            }
            let Val::Px(spread) = shadow.spread_radius else {
                continue;
            };
            if spread <= 0.0 || drawn.blur_radius > 0.0 {
                continue;
            }
            let spread = spread * target.scale_factor();
            let (size, radius) = ring(node.size(), &node.border_radius, spread);
            (drawn.size, drawn.bounds, drawn.radius) = (size, size, radius);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rings_are_as_wide_on_all_sides() {
        let round = ResolvedBorderRadius {
            top_left: Vec2::splat(4.0),
            ..default()
        };
        let (size, radius) = ring(Vec2::new(60.0, 20.0), &round, 3.0);
        assert_eq!(size, Vec2::new(66.0, 26.0));
        assert_eq!(radius.top_left, Vec2::splat(7.0));
        assert_eq!(radius.top_right, Vec2::ZERO);
    }
}

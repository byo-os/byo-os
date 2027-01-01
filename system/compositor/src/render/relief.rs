//! Relief: views that are raised from what is below, or pressed into it, with an edge that a lamp
//! shines on. See `RELIEF.md`.
//!
//! Bubbles are drawn here as well.
//!
//! Only the edge is drawn, over the background, so it costs one small quad, and no texture as an
//! effect of a group would.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
#[cfg(feature = "gpu")]
use bevy::{
    render::render_resource::*,
    shader::ShaderRef,
    ui_render::prelude::{UiMaterial, UiMaterialKey},
};

use super::group::Effects;
use crate::gpu::MaterialNode;
use crate::props::types::ByoShadow;
use crate::scale::Scale;
use crate::screens::Screens;
use crate::style::theme;

/// How wide the edge is for its height
const EDGE: f32 = 1.2;

/// The light leans to the pointer within this distance, in logical pixels.
const REACH: f32 = 240.0;

#[cfg_attr(feature = "gpu", derive(AsBindGroup))]
#[derive(Asset, TypePath, Clone, Debug)]
pub struct ReliefMaterial {
    #[cfg_attr(feature = "gpu", uniform(0))]
    params: Params,
}

#[cfg_attr(feature = "gpu", derive(ShaderType))]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Params {
    color: Vec4,
    lean: Vec2,
    height: f32,
    edge: f32,
    bubble: f32,
    is_light: f32,
    is_matte: f32,
    film: f32,
    depth: f32,
    cross: f32,
}

impl ReliefMaterial {
    /// The same for [`crate::software`]
    pub fn drawn(&self, shape: byo_raster::RoundBox) -> byo_raster::Relief {
        let p = self.params;
        byo_raster::Relief {
            shape,
            color: p.color,
            lean: p.lean,
            height: p.height,
            edge: p.edge,
            bubble: p.bubble,
            is_light: p.is_light,
            is_matte: p.is_matte,
            film: p.film,
            depth: p.depth,
            cross: p.cross,
            kept: std::sync::OnceLock::new(),
        }
    }
}

#[cfg(feature = "gpu")]
impl UiMaterial for ReliefMaterial {
    fn fragment_shader() -> ShaderRef {
        "embedded://byo_compositor/render/relief.wgsl".into()
    }

    fn specialize(descriptor: &mut RenderPipelineDescriptor, _: UiMaterialKey<Self>) {
        let targets = descriptor.fragment.iter_mut().flat_map(|f| &mut f.targets);
        for target in targets.flatten() {
            target.blend = Some(BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        }
    }
}

/// What is left of the colors of a bubble in something `matte`, where they also stay closer to
/// the edge
const MATTE_FILM: f32 = 0.35;

/// See [`bubble_depth`], in logical pixels
const BUBBLE_DEPTH: f32 = 15.0;

/// How far from the edge a bubble looks like one, in physical pixels: up to the middle of buttons,
/// but only at the rim of menus and so on, which are solid inside.
pub fn bubble_depth(size: Vec2, scale: f32) -> f32 {
    (size.min_element() / 2.0).clamp(1.0, BUBBLE_DEPTH * scale)
}

/// How much one sees of a bubble. In the dark, the same light stands out much more.
/// What has a strong color itself can ask for more than 1.
pub fn bubble_strength(bubble: f32) -> f32 {
    let most = match theme::current().is_light {
        true => 0.7,
        false => 0.3,
    };
    (bubble.max(0.0) * most).min(1.0)
}

/// How wide the edge of something is, in logical pixels
pub fn edge(relief: f32) -> f32 {
    relief.abs() * EDGE
}

/// The shadow of something raised, if it has no other. It only just lifts it, and is even
/// fainter if everything is light.
pub fn shadow(relief: f32) -> Option<ByoShadow> {
    let (alpha, size) = match theme::current().is_light {
        true => (0.16, 0.75),
        false => (0.4, 1.0),
    };
    let lift = (0.7 + 0.22 * relief.min(6.0)) * size;
    (relief > 0.0).then(|| ByoShadow {
        color: Color::srgba(0.16, 0.13, 0.24, alpha),
        x_offset: Val::Px(0.45 * lift),
        y_offset: Val::Px(0.7 * lift),
        blur_radius: Val::Px(1.6 * lift),
        ..default()
    })
}

/// How much the light at a point leans to the pointer
fn lean(at: Vec2, pointer: Option<Vec2>, scale: f32) -> Vec2 {
    let Some(offset) = pointer.map(|p| (p - at) / (REACH * scale)) else {
        return Vec2::ZERO;
    };
    let rest = (1.0 - offset.length()).max(0.0);
    // Nothing right above it, the most halfway, and nothing again far from it
    offset * rest * rest * (3.0 - 2.0 * rest) * 2.0
}

/// PostUpdate system: give those with relief a material that draws it.
#[allow(clippy::type_complexity)]
pub fn draw_reliefs(
    nodes: Query<(
        Entity,
        &Effects,
        &BackgroundColor,
        &ComputedNode,
        &UiGlobalTransform,
        Option<&MaterialNode<ReliefMaterial>>,
    )>,
    windows: Query<&Window, With<PrimaryWindow>>,
    (display, screens): (Res<Scale>, Option<Res<Screens>>),
    mut materials: ResMut<Assets<ReliefMaterial>>,
    mut commands: Commands,
) {
    let pointer = windows
        .single()
        .ok()
        .and_then(Window::physical_cursor_position);
    let pointer = pointer.filter(|_| !theme::current().has_reduced_motion);
    // In pixels that are drawn, as everything else
    let pointer = pointer.map(|at| at * display.ratio());
    let pointer = match screens.filter(|s| s.plane().is_some()) {
        Some(screens) => (screens.mouse_drawn()).filter(|_| !theme::current().has_reduced_motion),
        None => pointer,
    };
    for (entity, effects, background, node, transform, old) in &nodes {
        let bubble = bubble_strength(effects.bubble);
        let color = match effects.cross > 0.0 {
            true => effects.cross_color,
            false => background.0,
        };
        let is_raised = effects.relief.abs() >= 0.01 && !color.is_fully_transparent();
        let is_cross = effects.cross > 0.0 && !color.is_fully_transparent();
        let is_flat = !is_raised && !is_cross && bubble < 0.01;
        if is_flat {
            if old.is_some() {
                commands
                    .entity(entity)
                    .remove::<MaterialNode<ReliefMaterial>>();
            }
            continue;
        }
        let scale = node.inverse_scale_factor.recip();
        let height = effects.relief * scale;
        let half = node.size.min_element() / 2.0;
        let params = Params {
            color: color.to_linear().to_vec4(),
            lean: lean(transform.translation, pointer, scale),
            height,
            edge: edge(height).clamp(1.0, half.max(1.0)),
            bubble,
            film: effects.film.clamp(0.0, 1.0) * if effects.is_matte { MATTE_FILM } else { 1.0 },
            depth: bubble_depth(node.size * effects.arms(), scale),
            cross: effects.cross,
            is_light: f32::from(u8::from(theme::current().is_light)),
            is_matte: f32::from(u8::from(effects.is_matte)),
        };
        let Some(old) = old else {
            let material = materials.add(ReliefMaterial { params });
            commands.entity(entity).insert(MaterialNode(material));
            continue;
        };
        if materials.get(&old.0).is_some_and(|m| m.params != params)
            && let Some(mut material) = materials.get_mut(&old.0)
        {
            material.params = params;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_light_leans_to_what_is_near() {
        let at = Vec2::new(100.0, 100.0);
        assert_eq!(lean(at, None, 1.0), Vec2::ZERO);
        assert_eq!(lean(at, Some(at), 1.0), Vec2::ZERO);
        assert_eq!(lean(at, Some(Vec2::new(900.0, 100.0)), 1.0), Vec2::ZERO);
        let near = lean(at, Some(Vec2::new(200.0, 100.0)), 1.0);
        assert!(near.x > 0.2 && near.x < 1.0 && near.y == 0.0, "{near}");
    }

    /// Without what is after an `@if` that isn't true
    fn with(code: &str, name: &str, is_set: bool) -> String {
        let (yes, no) = (format!("@if({name})"), format!("@if(!{name})"));
        let mut lines = code.lines();
        let mut left = String::new();
        while let Some(line) = lines.next() {
            let is_true = match line.trim() {
                l if l == yes => is_set,
                l if l == no => !is_set,
                _ => {
                    left += line;
                    left += "\n";
                    continue;
                }
            };
            let mut depth = 0;
            while !is_true && let Some(line) = lines.next() {
                depth += line.matches('{').count();
                depth -= line.matches('}').count();
                if depth == 0 && line.ends_with(['}', ';']) {
                    break;
                }
            }
        }
        left
    }

    #[test]
    fn shaders_can_be_read() {
        let group = include_str!("group.wesl");
        for (name, code) in [
            ("relief", include_str!("relief.wgsl")),
            ("edges", include_str!("edges.wgsl")),
            ("splash", include_str!("splash.wgsl")),
            ("group", &with(group, "SHADOW_ATOP", false)),
            ("group with atop", &with(group, "SHADOW_ATOP", true)),
            ("blur", include_str!("blur.wgsl")),
            ("buffer", include_str!("../buffer/convert.wgsl")),
            ("reduce", include_str!("reduce.wgsl")),
            ("turn", include_str!("turn.wgsl")),
        ] {
            if let Err(error) = naga::front::wgsl::parse_str(code) {
                panic!("{name}: {}", error.emit_to_string(code));
            }
        }
    }

    #[test]
    fn only_what_is_raised_has_a_shadow() {
        assert!(shadow(2.0).is_some());
        assert!(shadow(0.0).is_none());
        assert!(shadow(-1.0).is_none());
    }
}

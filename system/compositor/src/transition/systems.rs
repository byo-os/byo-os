//! ECS systems that advance transitions. The `reconcile_*` systems start them.

use bevy::prelude::*;
use bevy::window::RequestRedraw;

use crate::components::LayerPlane;
use crate::gpu::{MeshMaterial3d, StandardMaterial};
use crate::plugin::WorldScale;
use crate::props::layer::LayerProps;
use crate::props::window::WindowProps;
use crate::render::layer::LayerRender;
use crate::style::{self, tailwind::TransformStyle};

use super::state::ActiveTransitions;

/// Maximum delta time per tick frame. Prevents transitions from jumping or
/// completing in a single frame when the app wakes after a long idle in
/// `desktop_app()` reactive mode.
pub const MAX_TICK_DELTA: f32 = 1.0 / 30.0; // ~33ms, ensures at least ~30 visual steps

/// Keep drawing while something moves. This runs after transitions were started,
/// too, because otherwise nothing would wake us up to advance them.
pub fn redraw_transitions(
    active: Query<&ActiveTransitions>,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    if active.iter().any(|a| a.is_running()) {
        redraw.write(RequestRedraw);
    }
}

/// Advance the transitions of views and ttys.
pub fn tick_node_transitions(
    mut query: Query<(&mut ActiveTransitions, style::NodeStyle)>,
    time: Res<Time>,
) {
    let delta = time.delta_secs().min(MAX_TICK_DELTA);
    for (mut active, mut style) in &mut query {
        if active.is_running() {
            for (prop, value) in active.tick(delta) {
                style.write(prop, &value);
            }
        }
    }
}

/// Advance window transitions.
pub fn tick_window_transitions(
    mut query: Query<(&mut ActiveTransitions, &WindowProps, &mut Transform)>,
    world_scale: Res<WorldScale>,
    time: Res<Time>,
) {
    let delta = time.delta_secs().min(MAX_TICK_DELTA);
    for (mut active, props, mut transform) in &mut query {
        if active.is_running() {
            active.tick(delta);
            let class = TransformStyle::from_class(props.class.as_deref());
            let order_z = style::window_order_z(props, &class);
            *transform = style::compose_transform(&active, order_z, world_scale.0);
        }
    }
}

/// Advance layer transitions.
pub fn tick_layer_transitions(
    mut query: Query<(&mut ActiveTransitions, &LayerProps, &LayerRender)>,
    mut planes: Query<(&mut Transform, &MeshMaterial3d<StandardMaterial>), With<LayerPlane>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    world_scale: Res<WorldScale>,
    time: Res<Time>,
) {
    let delta = time.delta_secs().min(MAX_TICK_DELTA);
    for (mut active, props, render) in &mut query {
        if !active.is_running() {
            continue;
        }
        let values = active.tick(delta);
        let Ok((mut transform, material)) = planes.get_mut(render.plane) else {
            continue;
        };
        let class = TransformStyle::from_class(props.class.as_deref());
        let order_z = style::layer_order_z(props, &class);
        transform.set_if_neq(style::compose_transform(&active, order_z, world_scale.0));

        // Changing a material uploads it to the GPU again.
        if values
            .iter()
            .any(|(prop, _)| style::is_material_prop(*prop))
            && let Some(mut material) = materials.get_mut(&material.0)
        {
            for (prop, value) in &values {
                style::write_material_value(&mut material, *prop, value);
            }
        }
    }
}

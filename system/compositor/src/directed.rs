//! A ring around what has the focus while someone goes from one thing to the next with a controller, as buttons and so on don't
//! all show it themselves.

use bevy::prelude::*;
use bevy::ui::UiGlobalTransform;

use crate::events::seat::Seats;
use crate::id_map::IdMap;
use crate::locked::{BELOW, Locked};
use crate::props::types::Focusable;
use crate::props::view::ViewProps;
use crate::style::theme;

const WIDTH: f32 = 3.0;
/// Between what has the focus and the ring
const GAP: f32 = 2.0;

#[derive(Component)]
pub struct Ring;

pub fn draw(
    seats: Option<Res<Seats>>,
    ids: Res<IdMap>,
    locked: Option<Res<Locked>>,
    nodes: Query<(&ComputedNode, &UiGlobalTransform, &InheritedVisibility), Without<Ring>>,
    views: Query<&ViewProps>,
    mut rings: Query<(Entity, &mut Node, &mut BorderColor), With<Ring>>,
    mut commands: Commands,
) {
    let mut wanted = Vec::new();
    for id in seats.iter().flat_map(|s| s.directed()) {
        let Some(entity) = ids.get_entity(id).filter(|_| locked.is_none()) else {
            continue;
        };
        // Lists and text fields show by themselves where one is.
        let is_own = |v: &ViewProps| matches!(v.focusable, Focusable::Yes | Focusable::Tab);
        if views.get(entity).is_ok_and(is_own) {
            continue;
        }
        let Ok((node, transform, is_visible)) = nodes.get(entity) else {
            continue;
        };
        let scale = node.inverse_scale_factor;
        let middle = transform.transform_point2(Vec2::ZERO) * scale;
        let size = transform.transform_vector2(node.size()).abs() * scale;
        if !is_visible.get() || size.min_element() < 1.0 {
            continue;
        }
        let out = GAP + WIDTH;
        let corner = middle - size / 2.0 - out;
        let radius = node.border_radius.top_left.x * scale;
        wanted.push((corner, size + 2.0 * out, radius + out));
    }
    let color = theme::current().color("accent").unwrap_or(Color::WHITE);
    let mut wanted = wanted.into_iter();
    for (entity, mut node, mut border) in &mut rings {
        match wanted.next() {
            Some(place) => {
                node.set_if_neq(ring(place));
                border.set_if_neq(BorderColor::all(color));
            }
            None => commands.entity(entity).despawn(),
        }
    }
    for place in wanted {
        commands.spawn((
            Ring,
            ring(place),
            BorderColor::all(color),
            BELOW,
            Pickable::IGNORE,
        ));
    }
}

fn ring((corner, size, radius): (Vec2, Vec2, f32)) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: Val::Px(corner.x),
        top: Val::Px(corner.y),
        width: Val::Px(size.x),
        height: Val::Px(size.y),
        border: UiRect::all(Val::Px(WIDTH)),
        border_radius: BorderRadius::all(Val::Px(radius.max(5.0))),
        ..default()
    }
}

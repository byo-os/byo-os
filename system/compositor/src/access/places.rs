//! `?places`: where everything is that one sees, all at once, for numbers next to controls, for what is below a finger and so on.
//! `?measure` would have to be asked for each of them.

use bevy::prelude::*;
use bevy::ui::{CalculatedClip, ComputedUiTargetCamera, UiGlobalTransform, UiStack};

use crate::id_map::IdMap;
use crate::io::StdoutEmitter;
use crate::props::view::ViewProps;
use crate::render::group::{aabb, clipped};
use crate::screens::Screens;
use crate::tree::ByoNode;

/// More than this isn't on any screen, unless someone wants to keep the compositor busy.
const MOST: usize = 4000;

#[derive(Message)]
pub struct PlacesRequest {
    pub seq: u64,
    /// Only what is in this view. All there is for something that isn't one, such as a pointer
    pub target: String,
    /// Only what is there, in the plane of all screens
    pub at: Option<Vec2>,
}

type Shown<'a> = (
    &'a ByoNode,
    &'a ComputedNode,
    &'a UiGlobalTransform,
    &'a InheritedVisibility,
    &'a ComputedUiTargetCamera,
    Option<&'a CalculatedClip>,
);

/// PostUpdate system: the first one is in front.
pub fn respond(
    mut requests: MessageReader<PlacesRequest>,
    stack: Res<UiStack>,
    ids: Res<IdMap>,
    screens: Res<Screens>,
    nodes: Query<Shown>,
    views: Query<(), With<ViewProps>>,
    parents: Query<&ByoNode>,
    locked: Option<Res<crate::locked::Locked>>,
    emitter: Res<StdoutEmitter>,
) {
    for request in requests.read() {
        let around = ids
            .get_entity(&request.target)
            .filter(|e| views.contains(*e));
        let is_inside = |entity: Entity| {
            let Some(around) = around else {
                return true;
            };
            let mut at = Some(entity);
            while let Some(entity) = at {
                if entity == around {
                    return true;
                }
                at = parents.get(entity).ok().and_then(|n| n.parent);
            }
            false
        };
        // Nobody gets to know what is behind the lock.
        let is_behind = |entity: Entity| {
            let node = |e: &Entity| parents.get(*e).ok();
            let mut path = std::iter::successors(Some(entity), |e| node(e)?.parent);
            locked.is_some() && !path.any(|e| node(&e).is_some_and(|n| n.kind == "lock"))
        };
        let camera = screens.camera();
        let mut lines = Vec::new();
        for entity in stack.uinodes.iter().rev() {
            let Ok((node, computed, transform, visible, target, clip)) = nodes.get(*entity) else {
                continue;
            };
            let Some(id) = node.id.as_ref().filter(|_| visible.get()) else {
                continue;
            };
            // What is in a layer has places of its own.
            if camera.is_some() && target.get() != camera {
                continue;
            }
            let area = clipped(aabb(transform, computed.size() / 2.0), clip);
            let scale = computed.inverse_scale_factor;
            let (min, size) = (area.min * scale, area.size() * scale);
            if size.min_element() < 1.0 {
                continue;
            }
            let is_there = request
                .at
                .is_none_or(|at| Rect::from_corners(min, min + size).contains(at));
            if !is_there || !is_inside(*entity) || is_behind(*entity) {
                continue;
            }
            lines.push(format!(
                "{id} {:.1} {:.1} {:.1} {:.1}",
                min.x, min.y, size.x, size.y
            ));
            if lines.len() == MOST {
                break;
            }
        }
        let (seq, all) = (request.seq, lines.join("\n"));
        emitter.frame(|em| byo::byo_write!(em, .places {seq} all={all.as_str()}));
    }
}

//! Pointers with several screens. Bevy says where they are in a window. As everything is drawn into
//! one picture, they have to be on that.

use bevy::camera::NormalizedRenderTarget;
use bevy::ecs::entity::ContainsEntity;
use bevy::picking::backend::{HitData, PointerHits};
use bevy::picking::pointer::{Location, PointerAction, PointerId, PointerInput, PointerLocation};
use bevy::prelude::*;
use bevy::ui::{CalculatedClip, ComputedUiTargetCamera, UiGlobalTransform, UiStack};
use bevy::window::{PrimaryWindow, WindowRef};

use crate::access::look::Looks;

use super::{FollowsMonitors, Screen, Screens, turn};

/// First system: put what pointers do, and where they are, on the plane.
pub fn to_plane(
    mut screens: ResMut<Screens>,
    windows: Query<&Window>,
    primary: Query<Entity, With<PrimaryWindow>>,
    (follows, looks): (Option<Res<FollowsMonitors>>, Option<Res<Looks>>),
    mut inputs: MessageMutator<PointerInput>,
    mut pointers: Query<(&PointerId, &mut PointerLocation)>,
) {
    let screens = screens.bypass_change_detection();
    let is_there = |id: &u64| pointers.iter().any(|(p, _)| *p == PointerId::Touch(*id));
    screens.fingers.retain(|id, _| is_there(id));
    let target = screens
        .plane()
        .map(|plane| NormalizedRenderTarget::Image(plane.target()));
    // The phone in someone's hand has fingers, and the mouse belongs to the monitors. If each screen is a window of another
    // desktop, there is one mouse for all of them.
    let is_apart = follows.is_some() && screens.is_mouse_apart();
    let place = |screens: &Screens, location: &Location, is_mouse: bool| {
        let NormalizedRenderTarget::Window(window) = &location.target else {
            return None;
        };
        let scale = windows.get(window.entity()).ok()?.scale_factor();
        let at = location.position * scale;
        if !is_mouse || !is_apart {
            let at = screens.from_window(window.entity(), at, |_| true)?;
            // A finger is on what one sees. The mouse is, too, as `look` moves it there.
            let seen = looks.as_ref().filter(|_| !is_mouse);
            let seen = seen.and_then(|looks| Some(looks.through(at, screens.at(at)?)));
            return Some(seen.unwrap_or(at));
        }
        let is_desktop = |s: &Screen| !s.is_phone();
        let new = screens.from_window(window.entity(), at, is_desktop);
        // It is in the window of the phone.
        let new = new.or(screens.mouse).unwrap_or_default();
        Some(screens.onto(new, is_desktop))
    };

    for input in inputs.read() {
        let is_mouse = input.pointer_id == PointerId::Mouse;
        let is_in_window = matches!(input.location.target, NormalizedRenderTarget::Window(_));
        let new = match &target {
            None => None,
            // Bevy only knows where the mouse was in the window that it was in last.
            Some(_) if is_mouse && !matches!(input.action, PointerAction::Move { .. }) => {
                screens.mouse
            }
            Some(_) => place(screens, &input.location, is_mouse),
        };
        if let (Some(new), PointerId::Touch(id)) = (new, input.pointer_id) {
            screens.fingers.insert(id, new - input.location.position);
        }
        if let (Some(new), Some(target)) = (new, &target) {
            input.location = Location {
                target: target.clone(),
                position: new,
            };
        }
        let turned = new.filter(|_| is_in_window).and_then(|at| screens.at(at));
        if let Some(turn) = turned.map(|s| s.turn).filter(|turn| *turn != 0) {
            match &mut input.action {
                PointerAction::Move { delta } => *delta = turn::way_to_content(*delta, turn),
                PointerAction::Scroll { x, y, .. } => {
                    let by = turn::way_to_content(Vec2::new(*x, *y), turn);
                    (*x, *y) = (by.x, by.y);
                }
                _ => {}
            }
        }
        if let (true, PointerAction::Move { delta }) = (is_mouse, &mut input.action) {
            let new = input.location.position;
            if let (Some(old), Some(_)) = (screens.mouse, &target) {
                *delta = new - old;
            }
            screens.mouse = Some(new);
        }
    }

    // Those that don't move have to be right, too, if the number of screens or their size has
    // changed, as well as new fingers.
    for (id, mut pointer) in &mut pointers {
        let Some(location) = &mut pointer.bypass_change_detection().location else {
            continue;
        };
        match (&target, &location.target) {
            (Some(target), NormalizedRenderTarget::Window(_)) => {
                if let Some(new) = place(screens, location, *id == PointerId::Mouse) {
                    location.position = new;
                    location.target = target.clone();
                }
            }
            (Some(target), old) if target != old => location.target = target.clone(),
            (None, NormalizedRenderTarget::Image(_)) => {
                let window = WindowRef::Primary.normalize(primary.single().ok());
                if let Some(window) = window {
                    location.target = NormalizedRenderTarget::Window(window);
                }
            }
            _ => {}
        }
    }
}

/// PreUpdate system: find what is below pointers on screens to the left of the main one, or above
/// it. Bevy only looks where the coordinates aren't negative, as in a window.
#[allow(clippy::type_complexity)]
pub fn pick_beyond(
    screens: Res<Screens>,
    pointers: Query<(&PointerId, &PointerLocation)>,
    stack: Res<UiStack>,
    nodes: Query<(
        &ComputedNode,
        &UiGlobalTransform,
        &InheritedVisibility,
        &ComputedUiTargetCamera,
        Option<&Pickable>,
        Option<&CalculatedClip>,
    )>,
    mut output: MessageWriter<PointerHits>,
) {
    let (Some(plane), Some(camera)) = (screens.plane(), screens.camera) else {
        return;
    };
    let target = NormalizedRenderTarget::Image(plane.target());
    let known = Rect::from_corners(Vec2::ZERO, plane.size.as_vec2());
    for (pointer, location) in &pointers {
        let Some(location) = location.location().filter(|l| l.target == target) else {
            continue;
        };
        let at = location.position * plane.density;
        if known.contains(at) {
            continue;
        }
        let parts = stack.partition.iter().rev();
        let parts = parts.map(|range| &stack.uinodes[range.clone()]);
        // All in one part are drawn by the camera of the first one, see `pick_by_window`.
        let parts = parts.filter(|part| {
            let first = part.first().and_then(|first| nodes.get(*first).ok());
            first.is_some_and(|node| node.3.get() == Some(camera))
        });
        let mut picks = Vec::new();
        for entity in parts.flat_map(|part| part.iter().rev().copied()) {
            let Ok((node, transform, visible, _, pickable, clip)) = nodes.get(entity) else {
                continue;
            };
            let is_hit = node.size() != Vec2::ZERO
                && visible.get()
                && node.contains_point(*transform, at)
                && clip.is_none_or(|clip| clip.contains_point(at));
            if !is_hit {
                continue;
            }
            let place = transform.inverse().transform_point2(at) / node.size();
            let depth = picks.len() as f32 * 0.00001;
            let hit = HitData::new(camera, depth, Some(place.extend(0.0)), None);
            picks.push((entity, hit));
            if pickable.is_none_or(|p| p.should_block_lower) {
                break;
            }
        }
        // The same as that of Bevy for this camera
        output.write(PointerHits::new(*pointer, picks, 0.5));
    }
}

//! `pointer-lock` on a view that has the focus: the mouse stays where it is, and the view
//! gets how far it moves instead.

use bevy::input::mouse::MouseMotion;
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::{PointerId, PointerLocation};
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};

use byo::protocol::EventKind;

use super::observers::{Dispatcher, only_over};
use super::seat::Seats;
use crate::id_map::IdMap;
use crate::locked::Locked;
use crate::props::view::ViewProps;
use crate::screens::window_of_mouse;

/// The view that has the mouse, as of the start of the frame, and where that was.
#[derive(Resource, Default)]
pub struct PointerLock(pub Option<(Entity, Vec2)>);

impl PointerLock {
    /// If it is about that pointer.
    pub fn of(&self, pointer: &PointerId) -> Option<(Entity, Vec2)> {
        self.0.filter(|_| *pointer == PointerId::Mouse)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn update_lock(
    mut lock: ResMut<PointerLock>,
    mut hover: ResMut<HoverMap>,
    seats: Option<Res<Seats>>,
    locked: Option<Res<Locked>>,
    ids: Res<IdMap>,
    views: Query<&ViewProps>,
    parents: Query<&ChildOf>,
    pointers: Query<(&PointerId, &PointerLocation)>,
    mut windows: Query<(Entity, &Window, &mut CursorOptions, Has<PrimaryWindow>)>,
) {
    let all = windows.iter().map(|(e, w, _, is_main)| (e, w, is_main));
    let found = window_of_mouse(all).and_then(|w| windows.get_mut(w).ok());
    let Some((_, window, mut options, _)) = found else {
        return;
    };
    let focus = seats.as_ref().and_then(|s| s.pointer_focus());
    let entity = focus.and_then(|id| ids.get_entity(id)).filter(|e| {
        // Whoever uses the mouse sees that it gets locked.
        let has_been = lock.0.is_some_and(|(locked, _)| locked == *e);
        let hits = hover.get(&PointerId::Mouse);
        let is_over = |hit: &Entity| *hit == *e || parents.iter_ancestors(*hit).any(|a| a == *e);
        window.focused
            && locked.is_none()
            && views.get(*e).is_ok_and(|v| v.pointer_lock)
            && (has_been || hits.is_some_and(|h| h.keys().any(is_over)))
    });
    let at = || {
        let mouse = pointers.iter().find(|(id, _)| **id == PointerId::Mouse);
        let location = mouse.and_then(|(_, l)| l.location.as_ref());
        location.map_or(Vec2::ZERO, |l| l.position)
    };
    match entity {
        Some(entity) if lock.0.is_none_or(|(locked, _)| locked != entity) => {
            lock.0 = Some((entity, at()));
            // Where that isn't possible, it moves without anyone being told.
            options.grab_mode = CursorGrabMode::Locked;
        }
        None if lock.0.is_some() => {
            lock.0 = None;
            options.grab_mode = CursorGrabMode::None;
        }
        _ => {}
    }
    if let Some((entity, _)) = lock.0 {
        only_over(&mut hover, PointerId::Mouse, entity);
    }
}

/// Tell the view how far the mouse has moved.
pub fn send_movement(
    lock: Res<PointerLock>,
    mut motion: MessageReader<MouseMotion>,
    dispatcher: Dispatcher,
) {
    let moved: Vec2 = motion.read().map(|m| m.delta).sum();
    if let Some((entity, _)) = lock.0
        && moved != Vec2::ZERO
    {
        dispatcher.send_movement(entity, EventKind::PointerMove, moved);
    }
}

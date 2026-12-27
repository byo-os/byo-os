//! Apps that want to know how far the mouse moves, and not where it is: games, mostly.

use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::pointer_constraints::{PointerConstraint, with_pointer_constraint};

use crate::state::State;

impl State {
    /// Whether the pointer of someone stays where it is.
    pub fn is_locked(&self, who: usize, surface: &WlSurface) -> bool {
        let pointer = &self.people[who].pointer;
        with_pointer_constraint(surface, pointer, |c| {
            c.is_some_and(|c| c.is_active() && matches!(*c, PointerConstraint::Locked(_)))
        })
    }

    /// Lock the pointers of those who have the focus where the app wants it. There is
    /// no event if it doesn't want that any more.
    pub fn update_locks(&mut self) {
        for who in 0..self.people.len() {
            let person = &self.people[who];
            let hover = person.hover.clone();
            let has_focus = hover.is_some() && person.focus.last() == hover.as_ref();
            let surface = person.pointer.current_focus();
            let root = hover
                .as_ref()
                .and_then(|id| self.roots.iter().find(|r| r.id == *id));
            // The pointer can't be kept in a part of the screen, or on one of several.
            let screen = self.outputs.main().area().size;
            let is_only = !self.outputs.has_several();
            let fills_screen = is_only && root.is_some_and(|r| r.geometry.size == screen);
            let placed = root.zip(surface.as_ref());
            let placed = placed.and_then(|(r, s)| r.surfaces.iter().find(|p| p.surface == *s));
            let is_locked = placed.is_some_and(|placed| {
                let on_surface = person.last_on_body - placed.rect.loc;
                with_pointer_constraint(&placed.surface, &person.pointer, |constraint| {
                    let Some(constraint) = constraint else {
                        return false;
                    };
                    let is_lock = matches!(*constraint, PointerConstraint::Locked(_));
                    let is_possible = is_lock || fills_screen;
                    let is_in = match constraint.region() {
                        Some(region) => region.contains(on_surface.to_i32_floor()),
                        None => true,
                    };
                    match (constraint.is_active(), has_focus) {
                        (true, false) => constraint.deactivate(),
                        (false, true) if is_in && is_possible => constraint.activate(),
                        (is_active, _) => return is_active && is_lock,
                    }
                    has_focus && is_lock
                })
            });
            let locked = hover.filter(|_| is_locked);
            if self.people[who].locked == locked {
                continue;
            }
            let old = std::mem::replace(&mut self.people[who].locked, locked.clone());
            for (id, is_locked) in [(old, false), (locked, true)] {
                if let Some(id) = id
                    && let Some(root) = self.root(&id)
                {
                    root.is_locked = is_locked;
                    self.refresh(&id);
                }
            }
        }
    }
}

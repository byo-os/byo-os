//! Dragging something from one place to another.
//!
//! The window where it started has captured the pointer, so we have to find out what is below.
//! Only our own windows are considered. Others can't take anything yet.

use smithay::input::Seat;
use smithay::reexports::wayland_server::protocol::wl_data_source::WlDataSource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{IsAlive, Logical, Point};
use smithay::wayland::compositor::{SurfaceAttributes, with_states};
use smithay::wayland::selection::data_device::{ClientDndGrabHandler, ServerDndGrabHandler};

use byo::Prop;

use crate::content::Content;
use crate::out::length;
use crate::root::Root;
use crate::state::State;

/// In front of everything else.
const ORDER: &str = "2000000";

pub struct Drag {
    pub source: Option<WlDataSource>,
    icon: Option<WlSurface>,
    /// Where the icon is relative to the pointer.
    offset: Point<i32, Logical>,
    is_shown: bool,
    /// The window that had the pointer is gone. The next one that gets an event takes it.
    pub is_loose: bool,
    /// Whether one of our windows is below.
    pub is_over_ours: bool,
    /// There was another one, and Smithay has yet to say that it is over.
    has_replaced: bool,
}

impl ClientDndGrabHandler for State {
    fn started(&mut self, source: Option<WlDataSource>, icon: Option<WlSurface>, seat: Seat<Self>) {
        let who = self.people.iter().position(|p| p.seat == seat);
        if let Some(who) = who {
            let has_replaced = self.people[who].drag.is_some();
            self.end_drag(who);
            self.people[who].drag = Some(Drag {
                source: source.clone(),
                icon,
                offset: Point::default(),
                is_shown: false,
                is_loose: false,
                is_over_ours: false,
                has_replaced,
            });
        }
        if let Some((who, source)) = who.zip(source.clone()) {
            self.lend_from_wayland(who, source);
        }
        if let Some((xdnd, source)) = self.x11.xdnd.as_mut().zip(source)
            && let Some(who) = who
            && let Err(e) = xdnd.start(who, source)
        {
            tracing::warn!("can't drag this to X11 apps: {e}");
        }
    }

    fn dropped(&mut self, _: Option<WlSurface>, _: bool, seat: Seat<Self>) {
        let Some(who) = self.people.iter().position(|p| p.seat == seat) else {
            return;
        };
        let drag = self.people[who].drag.as_mut();
        if !drag.is_some_and(|d| std::mem::take(&mut d.has_replaced)) {
            self.end_drag(who);
        }
    }
}

impl ServerDndGrabHandler for State {}

impl State {
    pub fn end_drag(&mut self, who: usize) {
        self.let_go_of_dragged(who);
        self.take_back_from(who);
        let Some(drag) = self.people[who].drag.take() else {
            return;
        };
        self.out.batch(|em| {
            if drag.is_shown {
                em.destroy("view", &format!("drag{who}"))?;
            }
            match drag.icon.filter(|i| i.alive()) {
                Some(icon) => Content::of(&icon, |c| c.hide(em)),
                None => Ok(()),
            }
        });
    }

    /// The client has drawn what is being dragged.
    pub fn drag_icon_changed(&mut self, surface: &WlSurface) {
        let moved = with_states(surface, |states| {
            let mut attributes = states.cached_state.get::<SurfaceAttributes>();
            attributes.current().buffer_delta.take()
        });
        let callbacks = Content::of(surface, |c| std::mem::take(&mut c.callbacks));
        self.finish_soon(callbacks);
        for who in 0..self.people.len() {
            if let Some(drag) = &mut self.people[who].drag
                && drag.icon.as_ref() == Some(surface)
            {
                let moved = moved.unwrap_or_default();
                drag.offset.x = drag.offset.x.saturating_add(moved.x);
                drag.offset.y = drag.offset.y.saturating_add(moved.y);
                self.show_drag(who);
            }
        }
    }

    pub fn show_drag(&mut self, who: usize) {
        let person = &mut self.people[who];
        let at = person.last;
        let Some(drag) = &mut person.drag else {
            return;
        };
        let Some(icon) = drag.icon.as_ref().filter(|i| i.alive()) else {
            return;
        };
        let at = at + drag.offset.to_f64();
        let id = format!("drag{who}");
        Content::of(icon, |content| {
            if !content.has_buffer() {
                return;
            }
            drag.is_shown = true;
            let mut props = vec![
                Prop::val("class", "absolute pointer-events-none"),
                Prop::val("order", ORDER),
                length("left", at.x),
                length("top", at.y),
                length("width", content.size.w),
                length("height", content.size.h),
            ];
            props.extend(content.picture());
            self.out.batch(|em| {
                content.write_buffer(em)?;
                em.upsert("view", &id, &props)
            });
        });
    }

    /// The surface at a point of the screen, and where it begins.
    pub fn surface_at(
        &self,
        at: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>, String)> {
        self.surface_below(at, |_| true)
    }

    /// Only consider some of them.
    pub fn surface_below(
        &self,
        at: Point<f64, Logical>,
        is_it: impl Fn(&Root) -> bool,
    ) -> Option<(WlSurface, Point<f64, Logical>, String)> {
        // Those on top are last.
        let mut roots = self.roots.iter().filter(|r| r.is_mapped && is_it(r)).rev();
        roots.find_map(|root| {
            let origin = self.origin(&root.id);
            let (surface, place) = root.hit(at - origin)?;
            Some((surface, origin + place, root.id.clone()))
        })
    }
}

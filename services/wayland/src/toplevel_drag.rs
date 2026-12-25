//! `xdg-toplevel-drag`: a window that comes along when something is dragged, such as a tab
//! that was torn off.

use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel;
use smithay::reexports::wayland_protocols::xdg::toplevel_drag::v1::server::{
    xdg_toplevel_drag_manager_v1::{self, XdgToplevelDragManagerV1 as Manager},
    xdg_toplevel_drag_v1::{self, XdgToplevelDragV1},
};
use smithay::reexports::wayland_server::protocol::wl_data_source::WlDataSource;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, backend::ClientId,
};
use smithay::utils::{Logical, Point};

use crate::root::{Role, Root};
use crate::state::State;

/// A drag that a window comes along with.
pub struct ToplevelDrag {
    resource: XdgToplevelDragV1,
    source: WlDataSource,
    window: Option<XdgToplevel>,
    /// Where the pointer is on it.
    offset: Point<i32, Logical>,
}

impl ToplevelDrag {
    fn is_for(&self, root: &Root) -> bool {
        let window = match &root.role {
            Role::Toplevel(window) => window.xdg_toplevel(),
            _ => return false,
        };
        self.window.as_ref() == Some(window)
    }
}

pub fn create_global(display: &DisplayHandle) {
    display.create_global::<State, Manager, ()>(1, ());
}

impl State {
    fn dragged(&self, who: usize) -> Option<&ToplevelDrag> {
        let source = self.people[who].drag.as_ref()?.source.as_ref()?;
        self.toplevel_drags.iter().find(|d| d.source == *source)
    }

    /// Whether something is moved by a drag, and can't be what it is for.
    pub fn is_dragged(&self, who: usize, root: &Root) -> bool {
        self.dragged(who).is_some_and(|d| d.is_for(root))
    }

    /// Put the window where the pointer is.
    pub fn move_dragged(&mut self, who: usize) {
        let Some(drag) = self.dragged(who) else {
            return;
        };
        let at = self.people[who].last.to_i32_round() - drag.offset;
        let index = self.roots.iter().position(|r| drag.is_for(r));
        let Some(root) = index.map(|i| &mut self.roots[i]) else {
            return;
        };
        root.asked = Some(at);
        if root.is_mapped {
            let id = root.id.clone();
            self.refresh(&id);
        }
    }

    /// The window stays where it is now.
    pub fn let_go_of_dragged(&mut self, who: usize) {
        self.move_dragged(who);
        let Some(drag) = self.dragged(who) else {
            return;
        };
        let index = self.roots.iter().position(|r| drag.is_for(r));
        if let Some(index) = index {
            self.roots[index].asked = None;
        }
    }
}

impl GlobalDispatch<Manager, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        manager: New<Manager>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(manager, ());
    }
}

impl Dispatch<Manager, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &Manager,
        request: xdg_toplevel_drag_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        use xdg_toplevel_drag_manager_v1::Request;
        if let Request::GetXdgToplevelDrag { id, data_source } = request {
            state.toplevel_drags.push(ToplevelDrag {
                resource: data_init.init(id, ()),
                source: data_source,
                window: None,
                offset: Point::default(),
            });
        }
    }
}

impl Dispatch<XdgToplevelDragV1, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        resource: &XdgToplevelDragV1,
        request: xdg_toplevel_drag_v1::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let xdg_toplevel_drag_v1::Request::Attach {
            toplevel,
            x_offset,
            y_offset,
        } = request
        else {
            return;
        };
        let mut drags = state.toplevel_drags.iter_mut();
        let Some(drag) = drags.find(|d| d.resource == *resource) else {
            return;
        };
        drag.window = Some(toplevel);
        let [x, y] = [x_offset, y_offset].map(|n| n.clamp(-1_000_000, 1_000_000));
        drag.offset = (x, y).into();
        for who in 0..state.people.len() {
            state.move_dragged(who);
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, resource: &XdgToplevelDragV1, _: &()) {
        state.toplevel_drags.retain(|d| d.resource != *resource);
    }
}

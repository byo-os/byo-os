//! `wlr-foreign-toplevel-management` and `ext-foreign-toplevel-list`: panels show which
//! windows there are, and switch between them.

use std::collections::HashMap;

use byo::Prop;
use smithay::input::Seat;
use smithay::output::Output;
use smithay::reexports::wayland_protocols_wlr::foreign_toplevel::v1::server::{
    zwlr_foreign_toplevel_handle_v1::{
        self, State as WindowState, ZwlrForeignToplevelHandleV1 as Handle,
    },
    zwlr_foreign_toplevel_manager_v1::{self, ZwlrForeignToplevelManagerV1 as Manager},
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::wayland::foreign_toplevel_list::{
    ForeignToplevelHandle, ForeignToplevelListHandler, ForeignToplevelListState,
};

use crate::root::Root;
use crate::sandbox::is_trusted;
use crate::state::State;

/// What panels know about a window.
#[derive(Clone, PartialEq, Default)]
struct Info {
    title: String,
    app: String,
    parent: Option<String>,
    states: Vec<WindowState>,
    outputs: Vec<Output>,
}

impl Info {
    fn of(root: &Root, outputs: Vec<Output>) -> Self {
        let states = [
            (root.mode == "maximized", WindowState::Maximized),
            (root.is_minimized, WindowState::Minimized),
            (root.is_active, WindowState::Activated),
            (root.mode == "fullscreen", WindowState::Fullscreen),
        ];
        Self {
            title: root.title.clone(),
            app: root.app.clone(),
            parent: root.parent.clone(),
            states: states.iter().filter(|s| s.0).map(|s| s.1).collect(),
            outputs,
        }
    }
}

struct Window {
    info: Info,
    /// One for each panel.
    handles: Vec<Handle>,
    listed: ForeignToplevelHandle,
}

pub struct Taskbars {
    panels: Vec<Manager>,
    list: ForeignToplevelListState,
    windows: HashMap<String, Window>,
}

impl Taskbars {
    pub fn new(display: &DisplayHandle) -> Self {
        display.create_global::<State, Manager, ()>(3, ());
        Self {
            panels: Vec::new(),
            list: ForeignToplevelListState::new_with_filter::<State>(display, is_trusted),
            windows: HashMap::new(),
        }
    }

    fn handle_for(&self, id: &str, client: &Client) -> Option<Handle> {
        let handles = &self.windows.get(id)?.handles;
        let is_theirs = |h: &&Handle| h.client().as_ref() == Some(client);
        handles.iter().find(is_theirs).cloned()
    }

    fn send(&self, handle: &Handle, info: &Info, old: Option<&Info>) {
        if old.is_none_or(|o| o.title != info.title) {
            handle.title(info.title.clone());
        }
        if old.is_none_or(|o| o.app != info.app) {
            handle.app_id(info.app.clone());
        }
        if old.is_none_or(|o| o.states != info.states) {
            let has_fullscreen = handle.version() >= 2;
            let states = info.states.iter();
            let states = states.filter(|s| has_fullscreen || **s != WindowState::Fullscreen);
            handle.state(states.flat_map(|s| (*s as u32).to_ne_bytes()).collect());
        }
        if let Some(client) = handle.client() {
            let was = old.map(|o| o.outputs.as_slice()).unwrap_or_default();
            let new = info.outputs.iter().filter(|o| !was.contains(o));
            for output in new.flat_map(|o| o.client_outputs(&client)) {
                handle.output_enter(&output);
            }
            let left = was.iter().filter(|o| !info.outputs.contains(o));
            for output in left.flat_map(|o| o.client_outputs(&client)) {
                handle.output_leave(&output);
            }
        }
        if handle.version() >= 3
            && old.map_or(info.parent.is_some(), |o| o.parent != info.parent)
            && let Some(client) = handle.client()
        {
            let parent = info.parent.as_ref();
            handle.parent(parent.and_then(|p| self.handle_for(p, &client)).as_ref());
        }
        handle.done();
    }
}

impl State {
    /// Tell panels what has changed.
    pub fn update_taskbars(&mut self) {
        let shown = |r: &&Root| r.is_mapped && r.kind() == "app-window";
        let infos = self.roots.iter().filter(shown);
        let infos: Vec<_> = infos
            .map(|r| (r.id.clone(), Info::of(r, self.outputs_of(r))))
            .collect();
        let bars = &mut self.taskbars;
        let is_gone = |id: &String| !infos.iter().any(|(i, _)| i == id);
        let gone: Vec<_> = bars
            .windows
            .keys()
            .filter(|id| is_gone(id))
            .cloned()
            .collect();
        for window in gone.iter().filter_map(|id| bars.windows.remove(id)) {
            window.handles.iter().for_each(|h| h.closed());
            bars.list.remove_toplevel(&window.listed);
        }
        for (id, info) in infos {
            let bars = &mut self.taskbars;
            let Some(window) = bars.windows.get_mut(&id) else {
                let listed = bars.list.new_toplevel::<Self>(&info.title, &info.app);
                let window = Window {
                    info,
                    handles: Vec::new(),
                    listed,
                };
                bars.windows.insert(id.clone(), window);
                for panel in bars.panels.clone() {
                    self.show_window(&panel, &id);
                }
                continue;
            };
            if window.info == info {
                continue;
            }
            let old = std::mem::replace(&mut window.info, info.clone());
            if (&old.title, &old.app) != (&info.title, &info.app) {
                window.listed.send_title(&info.title);
                window.listed.send_app_id(&info.app);
                window.listed.send_done();
            }
            for handle in &bars.windows[&id].handles {
                bars.send(handle, &info, Some(&old));
            }
        }
    }
}

impl State {
    /// A panel knows another output now, so it can hear which windows are on that.
    pub fn taskbar_output_bound(&self, output: &Output, resource: &WlOutput) {
        let windows = self.taskbars.windows.values();
        for window in windows.filter(|w| w.info.outputs.contains(output)) {
            let theirs = |h: &&Handle| h.id().same_client_as(&resource.id());
            for handle in window.handles.iter().filter(theirs) {
                handle.output_enter(resource);
                handle.done();
            }
        }
    }

    fn show_window(&mut self, panel: &Manager, id: &str) {
        let Some(client) = panel.client() else {
            return;
        };
        let version = panel.version();
        let made =
            client.create_resource::<Handle, String, State>(&self.display, version, id.to_owned());
        let Ok(handle) = made else {
            return;
        };
        panel.toplevel(&handle);
        let bars = &mut self.taskbars;
        let info = bars.windows[id].info.clone();
        bars.send(&handle, &info, None);
        let window = bars.windows.get_mut(id).expect("it is there");
        window.handles.push(handle);
    }
}

impl GlobalDispatch<Manager, ()> for State {
    fn bind(
        state: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<Manager>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        let panel = data_init.init(resource, ());
        state.taskbars.panels.push(panel.clone());
        // Dialogs come after their parents.
        let mut ids: Vec<_> = state.taskbars.windows.keys().cloned().collect();
        ids.sort_by_key(|id| (id.len(), id.clone()));
        for id in ids {
            state.show_window(&panel, &id);
        }
    }

    fn can_view(client: Client, _: &()) -> bool {
        is_trusted(&client)
    }
}

impl Dispatch<Manager, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        manager: &Manager,
        request: zwlr_foreign_toplevel_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        if let zwlr_foreign_toplevel_manager_v1::Request::Stop = request {
            state.taskbars.panels.retain(|p| p != manager);
            manager.finished();
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, manager: &Manager, _: &()) {
        state.taskbars.panels.retain(|p| p != manager);
    }
}

impl Dispatch<Handle, String> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &Handle,
        request: zwlr_foreign_toplevel_handle_v1::Request,
        id: &String,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        use zwlr_foreign_toplevel_handle_v1::Request;
        let mut props = Vec::new();
        let what = match request {
            Request::SetMaximized => "maximize",
            Request::UnsetMaximized => "unmaximize",
            Request::SetMinimized => "minimize",
            Request::UnsetMinimized => "activate",
            Request::Activate { seat } => {
                let seat = Seat::from_resource(&seat).and_then(|s| state.seat_of(&s));
                props.extend(seat.map(|p| Prop::val("seat", p.name.as_str())));
                "activate"
            }
            Request::Close => "close",
            Request::SetFullscreen { output } => {
                let screen = state.screen_of(output.as_ref());
                if let Some(screen) = screen.filter(|_| state.taskbars.windows.contains_key(id)) {
                    let to = [Prop::val("to", screen)];
                    state.out.message("to-screen", id, &to);
                }
                "fullscreen"
            }
            Request::UnsetFullscreen => "unfullscreen",
            _ => return,
        };
        if state.taskbars.windows.contains_key(id) {
            state.out.message(what, id, &props);
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, handle: &Handle, id: &String) {
        if let Some(window) = state.taskbars.windows.get_mut(id) {
            window.handles.retain(|h| h != handle);
        }
    }
}

impl ForeignToplevelListHandler for State {
    fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelListState {
        &mut self.taskbars.list
    }
}

smithay::delegate_foreign_toplevel_list!(State);

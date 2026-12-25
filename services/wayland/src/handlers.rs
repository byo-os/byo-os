//! What the protocols of clients ask for.

use byo::Prop;
use smithay::input::pointer::{CursorImageStatus, PointerHandle};
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::reexports::wayland_protocols::xdg::decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::ResizeEdge;
use smithay::reexports::wayland_protocols_misc::server_decoration::server::org_kde_kwin_server_decoration::{
    Mode as KdeMode, OrgKdeKwinServerDecoration,
};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_output::WlOutput;
use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, Resource, WEnum};
use smithay::utils::{Logical, Point, Serial};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    CompositorClientState, CompositorHandler, CompositorState, with_states,
};
use smithay::wayland::fractional_scale::FractionalScaleHandler;
use smithay::wayland::idle_inhibit::IdleInhibitHandler;
use smithay::wayland::keyboard_shortcuts_inhibit::{
    KeyboardShortcutsInhibitHandler, KeyboardShortcutsInhibitState,
};
use smithay::wayland::output::OutputHandler;
use smithay::wayland::pointer_constraints::PointerConstraintsHandler;
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::selection::data_device::{
    DataDeviceHandler, DataDeviceState, set_data_device_focus,
};
use smithay::wayland::selection::primary_selection::{
    PrimarySelectionHandler, PrimarySelectionState, set_primary_focus,
};
use smithay::wayland::selection::{ext_data_control, wlr_data_control};
use smithay::wayland::shell::kde::decoration::{KdeDecorationHandler, KdeDecorationState};
use smithay::wayland::shell::xdg::decoration::XdgDecorationHandler;
use smithay::wayland::shell::xdg::dialog::XdgDialogHandler;
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState,
    XdgToplevelSurfaceData,
};
use smithay::wayland::tablet_manager::TabletSeatHandler;
use smithay::wayland::xdg_activation::{
    XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData,
};
use smithay::wayland::xdg_foreign::{XdgForeignHandler, XdgForeignState};
use smithay::{
    delegate_compositor, delegate_cursor_shape, delegate_data_device, delegate_fractional_scale,
    delegate_idle_inhibit, delegate_kde_decoration, delegate_keyboard_shortcuts_inhibit,
    delegate_output, delegate_pointer_constraints, delegate_pointer_gestures,
    delegate_presentation, delegate_primary_selection, delegate_relative_pointer, delegate_seat,
    delegate_single_pixel_buffer, delegate_viewporter, delegate_xdg_activation,
    delegate_xdg_decoration, delegate_xdg_dialog, delegate_xdg_foreign, delegate_xdg_shell,
};

use smithay::reexports::wayland_protocols_misc::zwp_virtual_keyboard_v1::server::zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1;
use smithay::wayland::virtual_keyboard::{
    VirtualKeyboardManagerGlobalData, VirtualKeyboardManagerState,
};

use crate::content::Content;
use crate::input::Focus;
use crate::root::Role;
use crate::state::{State, client_state};

/// Old permissions to come to the front don't count.
const ACTIVATION_SECONDS: u64 = 10;

impl CompositorHandler for State {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        client_state(client)
    }

    fn new_surface(&mut self, surface: &WlSurface) {
        let number = Content::of(surface, |c| c.number);
        self.surfaces.insert(number, surface.clone());
        self.send_scale(surface);
        self.wait_for_gpu(surface);
        self.wait_for_time(surface);
    }

    fn commit(&mut self, surface: &WlSurface) {
        State::commit(self, surface);
    }

    fn destroyed(&mut self, surface: &WlSurface) {
        self.surface_destroyed(surface);
    }
}

impl FractionalScaleHandler for State {
    fn new_fractional_scale(&mut self, surface: WlSurface) {
        self.send_scale(&surface);
    }
}

// -- Windows ---------------------------------------------------------------------

impl State {
    /// Ask the window daemon for something, or remember to do that once there is a window.
    pub fn ask(&mut self, surface: &WlSurface, what: &'static str, props: &[Prop]) {
        let Some(root) = self.root_of(surface) else {
            return;
        };
        if root.is_mapped {
            let id = root.id.clone();
            self.out.message(what, &id, props);
        } else {
            root.wishes.push(what);
        }
    }

    pub fn move_popup(&mut self, popup: &PopupSurface, positioner: PositionerState) {
        let geometry = self.place_popup(popup, positioner);
        popup.with_pending_state(|state| {
            state.positioner = positioner;
            state.geometry = geometry;
        });
        if let Some(root) = self.root_of(popup.wl_surface()) {
            root.at = geometry.loc.to_f64();
        }
    }

    fn seat_prop(&self, seat: &WlSeat) -> Vec<Prop> {
        let seat = Seat::from_resource(seat);
        let person = seat.and_then(|s| self.seat_of(&s));
        person
            .map(|p| Prop::val("seat", p.name.as_str()))
            .into_iter()
            .collect()
    }

    fn set_framed(&mut self, surface: &WlSurface, is_framed: bool) {
        Content::of(surface, |c| c.is_framed = is_framed);
        let Some(root) = self.root_of(surface) else {
            return;
        };
        root.is_framed = is_framed;
        if root.is_mapped {
            let id = root.id.clone();
            self.refresh(&id);
        }
    }
}

impl XdgShellHandler for State {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.shell
    }

    fn new_toplevel(&mut self, toplevel: ToplevelSurface) {
        let surface = toplevel.wl_surface().clone();
        self.add_root(Role::Toplevel(toplevel), surface);
    }

    fn new_popup(&mut self, popup: PopupSurface, positioner: PositionerState) {
        let geometry = self.place_popup(&popup, positioner);
        popup.with_pending_state(|state| {
            state.positioner = positioner;
            state.geometry = geometry;
        });
        let parent = popup.get_parent_surface().and_then(|p| self.id_of(&p));
        let surface = popup.wl_surface().clone();
        let root = self.add_root(Role::Popup(popup), surface);
        root.parent = parent;
        root.at = geometry.loc.to_f64();
    }

    fn reposition_request(&mut self, popup: PopupSurface, positioner: PositionerState, token: u32) {
        self.move_popup(&popup, positioner);
        popup.send_repositioned(token);
    }

    fn grab(&mut self, popup: PopupSurface, seat: WlSeat, _: Serial) {
        let seat = Seat::from_resource(&seat);
        let who = seat.and_then(|s| self.people.iter().position(|p| p.seat == s));
        let (Some(who), Some(root)) = (who, self.root_of(popup.wl_surface())) else {
            popup.send_popup_done();
            return;
        };
        root.is_menu = true;
        let id = root.id.clone();
        let client = popup.wl_surface().client();
        if client.is_none_or(|c| !self.is_in_use(&c.id())) {
            popup.send_popup_done();
            return;
        }
        self.people[who].menus.push(id);
        self.update_focus(who);
    }

    fn toplevel_destroyed(&mut self, toplevel: ToplevelSurface) {
        self.remove_root(toplevel.wl_surface());
    }

    fn popup_destroyed(&mut self, popup: PopupSurface) {
        self.remove_root(popup.wl_surface());
    }

    fn move_request(&mut self, toplevel: ToplevelSurface, seat: WlSeat, _: Serial) {
        let seat = self.seat_prop(&seat);
        self.ask(toplevel.wl_surface(), "move", &seat);
    }

    fn resize_request(
        &mut self,
        toplevel: ToplevelSurface,
        seat: WlSeat,
        _: Serial,
        edges: ResizeEdge,
    ) {
        let edges = match edges {
            ResizeEdge::Top => "top",
            ResizeEdge::Bottom => "bottom",
            ResizeEdge::Left => "left",
            ResizeEdge::Right => "right",
            ResizeEdge::TopLeft => "top-left",
            ResizeEdge::TopRight => "top-right",
            ResizeEdge::BottomLeft => "bottom-left",
            ResizeEdge::BottomRight => "bottom-right",
            _ => return,
        };
        let mut props = self.seat_prop(&seat);
        props.push(Prop::val("edges", edges));
        self.ask(toplevel.wl_surface(), "resize", &props);
    }

    fn maximize_request(&mut self, toplevel: ToplevelSurface) {
        self.ask(toplevel.wl_surface(), "maximize", &[]);
    }

    fn unmaximize_request(&mut self, toplevel: ToplevelSurface) {
        self.ask(toplevel.wl_surface(), "unmaximize", &[]);
    }

    fn fullscreen_request(&mut self, toplevel: ToplevelSurface, _: Option<WlOutput>) {
        self.ask(toplevel.wl_surface(), "fullscreen", &[]);
    }

    fn unfullscreen_request(&mut self, toplevel: ToplevelSurface) {
        self.ask(toplevel.wl_surface(), "unfullscreen", &[]);
    }

    fn minimize_request(&mut self, toplevel: ToplevelSurface) {
        self.ask(toplevel.wl_surface(), "minimize", &[]);
    }

    fn app_id_changed(&mut self, toplevel: ToplevelSurface) {
        self.title_changed(toplevel);
    }

    fn title_changed(&mut self, toplevel: ToplevelSurface) {
        let names = with_states(toplevel.wl_surface(), |states| {
            let data = states.data_map.get::<XdgToplevelSurfaceData>()?;
            let data = data.lock().ok()?;
            Some((data.title.clone(), data.app_id.clone()))
        });
        let (title, app) = names.unwrap_or_default();
        if let Some(root) = self.root_of(toplevel.wl_surface()) {
            root.title = title.unwrap_or_default();
            root.app = app.unwrap_or_default();
            if root.is_mapped {
                let id = root.id.clone();
                self.refresh(&id);
            }
        }
    }

    fn parent_changed(&mut self, toplevel: ToplevelSurface) {
        let parent = toplevel.parent().and_then(|p| self.id_of(&p));
        if let Some(root) = self.root_of(toplevel.wl_surface()) {
            root.parent = parent;
            if root.is_mapped {
                let id = root.id.clone();
                self.refresh(&id);
            }
        }
    }
}

impl XdgDialogHandler for State {
    fn modal_changed(&mut self, toplevel: ToplevelSurface, is_modal: bool) {
        let Some(root) = self.root_of(toplevel.wl_surface()) else {
            return;
        };
        root.is_modal = is_modal;
        if root.is_mapped {
            let id = root.id.clone();
            self.refresh(&id);
        }
    }
}

impl XdgDecorationHandler for State {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        XdgDecorationHandler::request_mode(self, toplevel, Mode::ServerSide);
    }

    fn request_mode(&mut self, toplevel: ToplevelSurface, mode: Mode) {
        toplevel.with_pending_state(|s| s.decoration_mode = Some(mode));
        if toplevel.is_initial_configure_sent() {
            toplevel.send_pending_configure();
        }
        self.set_framed(toplevel.wl_surface(), mode == Mode::ServerSide);
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        XdgDecorationHandler::request_mode(self, toplevel, Mode::ServerSide);
    }
}

impl KdeDecorationHandler for State {
    fn kde_decoration_state(&self) -> &KdeDecorationState {
        &self.kde_decoration
    }

    fn new_decoration(&mut self, surface: &WlSurface, _: &OrgKdeKwinServerDecoration) {
        self.set_framed(surface, true);
    }

    fn request_mode(
        &mut self,
        surface: &WlSurface,
        decoration: &OrgKdeKwinServerDecoration,
        mode: WEnum<KdeMode>,
    ) {
        if let WEnum::Value(mode) = mode {
            decoration.mode(mode);
            self.set_framed(surface, mode == KdeMode::Server);
        }
    }
}

impl XdgActivationHandler for State {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.activation
    }

    fn token_created(&mut self, _: XdgActivationToken, data: XdgActivationTokenData) -> bool {
        data.client_id.is_some_and(|c| self.is_in_use(&c))
    }

    fn request_activation(
        &mut self,
        _: XdgActivationToken,
        data: XdgActivationTokenData,
        surface: WlSurface,
    ) {
        if data.timestamp.elapsed().as_secs() < ACTIVATION_SECONDS {
            let seat = data.serial.map(|(_, seat)| self.seat_prop(&seat));
            self.ask(&surface, "activate", &seat.unwrap_or_default());
        }
    }
}

impl XdgForeignHandler for State {
    fn xdg_foreign_state(&mut self) -> &mut XdgForeignState {
        &mut self.foreign
    }
}

// -- Seats -----------------------------------------------------------------------

impl SeatHandler for State {
    type KeyboardFocus = Focus;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Self> {
        &mut self.seats
    }

    fn focus_changed(&mut self, seat: &Seat<Self>, focus: Option<&Focus>) {
        let surface = focus.and_then(|f| f.wl_surface());
        let client = surface
            .as_ref()
            .and_then(|s| self.display.get_client(s.id()).ok());
        set_data_device_focus(&self.display, seat, client.clone());
        set_primary_focus(&self.display, seat, client);
        self.set_focused(seat, surface.map(|s| s.into_owned()));
    }

    fn cursor_image(&mut self, seat: &Seat<Self>, cursor: CursorImageStatus) {
        self.set_cursor(seat, cursor);
    }
}

impl TabletSeatHandler for State {}

impl PointerConstraintsHandler for State {
    fn new_constraint(&mut self, _: &WlSurface, _: &PointerHandle<Self>) {}

    fn cursor_position_hint(
        &mut self,
        _: &WlSurface,
        _: &PointerHandle<Self>,
        _: Point<f64, Logical>,
    ) {
    }
}

impl KeyboardShortcutsInhibitHandler for State {
    fn keyboard_shortcuts_inhibit_state(&mut self) -> &mut KeyboardShortcutsInhibitState {
        &mut self.shortcuts_inhibit
    }
}

impl IdleInhibitHandler for State {
    fn inhibit(&mut self, surface: WlSurface) {
        Content::of(&surface, |c| c.keeps_awake += 1);
        if let Some(id) = self.id_of(&surface) {
            self.refresh(&id);
        }
    }

    fn uninhibit(&mut self, surface: WlSurface) {
        if !surface.is_alive() {
            return;
        }
        Content::of(&surface, |c| {
            c.keeps_awake = c.keeps_awake.saturating_sub(1)
        });
        if let Some(id) = self.id_of(&surface) {
            self.refresh(&id);
        }
    }
}

// -- Clipboard and dragging ------------------------------------------------------

impl DataDeviceHandler for State {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device
    }
}

impl PrimarySelectionHandler for State {
    fn primary_selection_state(&self) -> &PrimarySelectionState {
        &self.primary_selection
    }
}

impl ext_data_control::DataControlHandler for State {
    fn data_control_state(&self) -> &ext_data_control::DataControlState {
        &self.data_control
    }
}

impl wlr_data_control::DataControlHandler for State {
    fn data_control_state(&self) -> &wlr_data_control::DataControlState {
        &self.wlr_data_control
    }
}

impl OutputHandler for State {}

impl BufferHandler for State {
    // The compositor may still read it. The descriptor stays open for that.
    fn buffer_destroyed(&mut self, _: &WlBuffer) {}
}

smithay::delegate_alpha_modifier!(State);
delegate_compositor!(State);
smithay::delegate_content_type!(State);
// The keyboards themselves are in `input_method`.
smithay::reexports::wayland_server::delegate_global_dispatch!(State: [
    ZwpVirtualKeyboardManagerV1: VirtualKeyboardManagerGlobalData
] => VirtualKeyboardManagerState);
smithay::reexports::wayland_server::delegate_dispatch!(State: [
    ZwpVirtualKeyboardManagerV1: ()
] => VirtualKeyboardManagerState);
delegate_cursor_shape!(State);
smithay::delegate_data_control!(State);
smithay::delegate_ext_data_control!(State);
delegate_data_device!(State);
delegate_fractional_scale!(State);
delegate_idle_inhibit!(State);
delegate_kde_decoration!(State);
delegate_keyboard_shortcuts_inhibit!(State);
delegate_output!(State);
delegate_pointer_constraints!(State);
delegate_pointer_gestures!(State);
delegate_presentation!(State);
delegate_primary_selection!(State);
delegate_relative_pointer!(State);
delegate_seat!(State);
delegate_single_pixel_buffer!(State);
delegate_viewporter!(State);
delegate_xdg_activation!(State);
delegate_xdg_decoration!(State);
delegate_xdg_dialog!(State);
delegate_xdg_foreign!(State);
delegate_xdg_shell!(State);

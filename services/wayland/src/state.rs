//! Everything there is, and what clients ask for.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use byo::Prop;
use smithay::input::{Seat, SeatState};
use smithay::output::{self, Output, PhysicalProperties, Scale, Subpixel};
use smithay::reexports::calloop::LoopHandle;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind;
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State as WindowState;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{Client, DisplayHandle, Resource};
use smithay::utils::{Logical, Physical, Point, Rectangle, Size, Transform};
use smithay::wayland::compositor::{
    self, CompositorClientState, CompositorState, get_parent, is_sync_subsurface,
    send_surface_state, with_states, with_surface_tree_upward,
};
use smithay::wayland::cursor_shape::CursorShapeManagerState;
use smithay::wayland::fractional_scale::{FractionalScaleManagerState, with_fractional_scale};
use smithay::wayland::idle_inhibit::IdleInhibitManagerState;
use smithay::wayland::keyboard_shortcuts_inhibit::KeyboardShortcutsInhibitState;
use smithay::wayland::output::OutputManagerState;
use smithay::wayland::pointer_constraints::PointerConstraintsState;
use smithay::wayland::pointer_gestures::PointerGesturesState;
use smithay::wayland::presentation::{PresentationState, Refresh};
use smithay::wayland::relative_pointer::RelativePointerManagerState;
use smithay::wayland::selection::data_device::DataDeviceState;
use smithay::wayland::selection::primary_selection::PrimarySelectionState;
use smithay::wayland::selection::ext_data_control::DataControlState;
use smithay::wayland::selection::wlr_data_control::DataControlState as WlrDataControlState;
use smithay::wayland::shell::wlr_layer::WlrLayerShellState;
use smithay::wayland::shell::kde::decoration::KdeDecorationState;
use smithay::wayland::shell::xdg::decoration::XdgDecorationState;
use smithay::wayland::shell::xdg::dialog::XdgDialogState;
use smithay::wayland::shell::xdg::{PopupSurface, PositionerState, XdgShellState};
use smithay::wayland::single_pixel_buffer::SinglePixelBufferState;
use smithay::wayland::socket::ListeningSocketSource;
use smithay::wayland::alpha_modifier::AlphaModifierState;
use smithay::wayland::content_type::ContentTypeState;
use smithay::wayland::security_context::SecurityContextState;
use smithay::wayland::virtual_keyboard::VirtualKeyboardManagerState;
use smithay::wayland::viewporter::ViewporterState;
use smithay::wayland::xdg_activation::XdgActivationState;

use crate::bridge::Bridge;
use crate::capture::Captures;
use crate::clipboard::Clipboards;
use crate::content::{Callbacks, Content};
use crate::dmabuf::Gpu;
use crate::input::Person;
use crate::input_method::{self, InputMethods};
use crate::menus::{self, MenuBars};
use crate::out::{Out, flag, number, prop};
use crate::root::{Role, Root};
use crate::sandbox::is_trusted;
use crate::taskbar::Taskbars;
use crate::text_input::TextInput;
use crate::toplevel_drag::{self, ToplevelDrag};
use crate::xwayland::X11;
use crate::{capture, color, idle, shm, text_input, timing};

/// The monotonic clock, which the compositor uses, too.
const CLOCK: u32 = libc::CLOCK_MONOTONIC as u32;

/// How long to wait before a request is sent again that nobody could answer.
const RETRY: Duration = Duration::from_millis(100);

#[derive(Default)]
pub struct ClientState {
    pub compositor: CompositorClientState,
    pub is_sandboxed: bool,
}

impl smithay::reexports::wayland_server::backend::ClientData for ClientState {}

pub struct State {
    /// The name of this process, as others see it.
    pub client: String,
    pub out: Out,
    pub display: DisplayHandle,
    pub handle: LoopHandle<'static, State>,

    pub compositor: CompositorState,
    pub shell: XdgShellState,
    pub layer_shell: WlrLayerShellState,
    pub kde_decoration: KdeDecorationState,
    pub seats: SeatState<State>,
    pub data_device: DataDeviceState,
    pub primary_selection: PrimarySelectionState,
    /// Whether the middle button pastes what was selected last.
    pub has_primary: bool,
    pub data_control: DataControlState,
    pub wlr_data_control: WlrDataControlState,
    pub activation: XdgActivationState,
    pub shortcuts_inhibit: KeyboardShortcutsInhibitState,

    pub output: Output,
    pub screen: Size<f64, Logical>,
    /// The one that clients draw at. It is always whole.
    pub scale: f64,
    /// The real pixels of the display, and how many of them there are for a logical one. Pictures of
    /// the screen have these.
    pub pixels: Option<(Size<i32, Physical>, f64)>,
    /// The time between two frames.
    pub refresh: Duration,
    /// What panels leave of it.
    pub free: Rectangle<i32, Logical>,

    /// Those that were active last are at the end.
    pub roots: Vec<Root>,
    next_root: u32,
    pub surfaces: HashMap<u32, WlSurface>,
    pub people: Vec<Person>,
    pub text_inputs: Vec<TextInput>,
    pub input_methods: InputMethods,
    pub toplevel_drags: Vec<ToplevelDrag>,
    pub bridge: Bridge,
    pub x11: X11,
    pub gpu: Gpu,
    pub socket: String,
    /// The socket until clients may use it.
    pub listener: Option<ListeningSocketSource>,
    /// What to start when everything is ready.
    pub program: Vec<String>,
    /// How many files programs may have open.
    pub file_limit: Option<libc::rlimit>,
    pub clipboards: Clipboards,
    pub taskbars: Taskbars,
    pub captures: Captures,
    pub menu_bars: MenuBars,
    /// Whether people use Command as on a Mac.
    pub has_mac_keys: bool,
    pub xsettings: crate::xsettings::Settings,
    pub idle: idle::Wishes,
    /// Who waits for which frame: the object, and what to tell them.
    frames: HashMap<u64, (String, Callbacks)>,
}

impl State {
    pub fn new(
        client: String,
        out: Out,
        display: DisplayHandle,
        handle: LoopHandle<'static, State>,
        has_primary: bool,
    ) -> Self {
        let d = &display;
        shm::create_global(d);
        capture::create_globals(d);
        idle::create_globals(d);
        text_input::create_global(d);
        input_method::create_global(d);
        toplevel_drag::create_global(d);
        color::create_global(d);
        menus::create_globals(d);
        crate::controls::create_global(d);
        crate::foreign::create_globals(d);
        XdgDecorationState::new::<Self>(d);
        ViewporterState::new::<Self>(d);
        FractionalScaleManagerState::new::<Self>(d);
        PresentationState::new::<Self>(d, CLOCK);
        SinglePixelBufferState::new::<Self>(d);
        CursorShapeManagerState::new::<Self>(d);
        RelativePointerManagerState::new::<Self>(d);
        PointerConstraintsState::new::<Self>(d);
        PointerGesturesState::new::<Self>(d);
        IdleInhibitManagerState::new::<Self>(d);
        XdgDialogState::new::<Self>(d);
        AlphaModifierState::new::<Self>(d);
        // For screens that change with it, which there aren't.
        ContentTypeState::new::<Self>(d);
        SecurityContextState::new::<Self, _>(d, is_trusted);
        VirtualKeyboardManagerState::new::<Self, _>(d, is_trusted);
        OutputManagerState::new_with_xdg_output::<Self>(d);
        let output = Output::new(
            "BYO-1".into(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "BYO/OS".into(),
                model: "Screen".into(),
            },
        );
        output.create_global::<Self>(d);
        use smithay::reexports::wayland_protocols_misc::server_decoration::server::org_kde_kwin_server_decoration_manager::Mode;
        let primary_selection =
            PrimarySelectionState::new_with_filter::<Self, _>(d, move |_| has_primary);
        let mut state = Self {
            client,
            has_primary,
            compositor: CompositorState::new_v6::<Self>(d),
            shell: XdgShellState::new::<Self>(d),
            layer_shell: WlrLayerShellState::new_with_filter::<Self, _>(d, is_trusted),
            kde_decoration: KdeDecorationState::new::<Self>(d, Mode::Server),
            seats: SeatState::new(),
            data_device: DataDeviceState::new::<Self>(d),
            data_control: DataControlState::new::<Self, _>(d, Some(&primary_selection), is_trusted),
            wlr_data_control: WlrDataControlState::new::<Self, _>(
                d,
                Some(&primary_selection),
                is_trusted,
            ),
            primary_selection,
            activation: XdgActivationState::new::<Self>(d),
            shortcuts_inhibit: KeyboardShortcutsInhibitState::new::<Self>(d),
            output,
            screen: (1280.0, 800.0).into(),
            scale: 1.0,
            pixels: None,
            refresh: Duration::from_micros(16_667),
            free: Rectangle::default(),
            roots: Vec::new(),
            next_root: 0,
            surfaces: HashMap::new(),
            people: Vec::new(),
            text_inputs: Vec::new(),
            input_methods: InputMethods::default(),
            toplevel_drags: Vec::new(),
            bridge: Bridge::default(),
            x11: X11::default(),
            gpu: Gpu::default(),
            socket: String::new(),
            listener: None,
            program: Vec::new(),
            file_limit: None,
            clipboards: Clipboards::default(),
            taskbars: Taskbars::new(&display),
            captures: Captures::default(),
            menu_bars: MenuBars::default(),
            has_mac_keys: false,
            xsettings: Default::default(),
            idle: idle::Wishes::new(),
            frames: HashMap::new(),
            out,
            display,
            handle,
        };
        timing::create_globals(&state);
        // Until we know better.
        state.set_output();
        state.person("compositor:seat");
        state
    }

    // -- The screen --------------------------------------------------------------

    pub fn set_screen(&mut self, props: &[Prop]) {
        let size = number(props, "width").zip(number(props, "height"));
        self.screen = size.map_or(self.screen, Size::from);
        self.scale = number(props, "scale").unwrap_or(self.scale);
        self.set_output();
        self.send_capture_size();
        self.scale_x11();
        let surfaces: Vec<_> = self.surfaces.values().cloned().collect();
        for surface in surfaces {
            self.send_scale(&surface);
        }
        self.arrange_layers(None);
    }

    /// From the `display` object of the compositor
    pub fn set_display(&mut self, props: &[Prop]) {
        let size = number(props, "width").zip(number(props, "height"));
        self.pixels = size.zip(number(props, "scale")).map(|(size, scale)| {
            let size: Size<f64, Physical> = size.into();
            (size.to_i32_round(), scale)
        });
        self.send_capture_size();
    }

    pub fn set_output(&mut self) {
        // It is only sent again to X11 if this has changed before.
        if let Some(client) = &self.x11.client {
            client_state(client).set_client_scale(self.scale);
        }
        let pixels = self.screen.upscale(self.scale).to_i32_round();
        let mode = output::Mode {
            size: (pixels.w, pixels.h).into(),
            // In thousandths of a hertz.
            refresh: (1e12 / self.refresh.as_nanos().max(1) as f64).round() as i32,
        };
        for old in self.output.modes() {
            if old != mode {
                self.output.delete_mode(old);
            }
        }
        self.output.change_current_state(
            Some(mode),
            Some(Transform::Normal),
            Some(Scale::Fractional(self.scale)),
            Some((0, 0).into()),
        );
        self.output.set_preferred(mode);
    }

    pub fn send_scale(&self, surface: &WlSurface) {
        with_states(surface, |states| {
            send_surface_state(surface, states, self.scale.ceil() as i32, Transform::Normal);
            with_fractional_scale(states, |s| s.set_preferred_scale(self.scale));
        });
    }

    // -- Windows -----------------------------------------------------------------

    pub fn root(&mut self, id: &str) -> Option<&mut Root> {
        self.roots.iter_mut().find(|r| r.id == id)
    }

    pub fn root_of(&mut self, surface: &WlSurface) -> Option<&mut Root> {
        let mut surface = surface.clone();
        while let Some(parent) = get_parent(&surface) {
            surface = parent;
        }
        self.roots.iter_mut().find(|r| r.surface == surface)
    }

    pub fn id_of(&mut self, surface: &WlSurface) -> Option<String> {
        self.root_of(surface).map(|r| r.id.clone())
    }

    pub fn add_root(&mut self, role: Role, surface: WlSurface) -> &mut Root {
        let letter = if matches!(role, Role::Popup(_)) {
            'p'
        } else {
            'w'
        };
        let id = format!("{letter}{}", self.next_root);
        self.next_root += 1;
        let client = surface
            .client()
            .filter(|_| matches!(role, Role::Toplevel(_)));
        let pid = client.and_then(|c| c.get_credentials(&self.display).ok());
        let mut root = Root::new(id, role, surface);
        root.pid = pid.map(|c| c.pid);
        self.roots.push(root);
        self.roots.last_mut().expect("just added")
    }

    pub fn remove_root(&mut self, surface: &WlSurface) {
        let Some(index) = self.roots.iter().position(|r| r.surface == *surface) else {
            return;
        };
        let mut root = self.roots.remove(index);
        self.unmap(&mut root);
        self.forget_root(&root.id);
        if let Some(icon) = root.icon {
            self.out.delete(icon);
        }
    }

    /// It isn't on the screen any more.
    fn unmap(&mut self, root: &mut Root) {
        root.is_mapped = false;
        let view = Content::of(&root.surface, |c| c.view_id());
        self.finish(|id| id == view);
        root.surfaces
            .iter()
            .for_each(|p| self.output.leave(&p.surface));
        if !root.was_sent() {
            return;
        }
        self.out.batch(|em| {
            if root.has_bus() {
                em.destroy("window-bus", &root.bus_id())?;
            }
            em.destroy(root.kind(), &root.id)
        });
        root.forget();
    }

    /// The position of a window or popup on the screen.
    pub fn origin(&self, id: &str) -> Point<f64, Logical> {
        let mut at = Point::default();
        let mut next = Some(id);
        while let Some(root) = next.and_then(|id| self.roots.iter().find(|r| r.id == id)) {
            at += root.at;
            next = root.parent.as_deref().filter(|_| root.is_popup());
        }
        at
    }

    /// Where a popup should be, so that all of it can be seen.
    pub fn place_popup(
        &self,
        popup: &PopupSurface,
        positioner: PositionerState,
    ) -> Rectangle<i32, Logical> {
        let parent = popup.get_parent_surface();
        let parent = parent.and_then(|s| self.roots.iter().find(|r| r.surface == s));
        let Some(parent) = parent else {
            return positioner.get_geometry();
        };
        let origin = self.origin(&parent.id).to_i32_round();
        let screen = Rectangle::new(origin.upscale(-1), self.screen.to_i32_round());
        positioner.get_unconstrained_geometry(screen)
    }

    /// `!configure`: what the window daemon says about a window.
    pub fn configure(&mut self, id: &str, props: &[Prop]) {
        let screen = self.screen.to_i32_round();
        let Some(index) = self.roots.iter().position(|r| r.id == id) else {
            return;
        };
        let is_active = flag(props, "active");
        let root = &mut self.roots[index];
        let was_active = root.is_active;
        let place = number(props, "x").zip(number(props, "y"));
        root.at = place.map_or(root.at, Point::from);
        let size = number(props, "width").zip(number(props, "height"));
        let size = size.map(|(w, h)| Size::<i32, Logical>::from((w as i32, h as i32)));
        let most = number(props, "max-width").zip(number(props, "max-height"));
        let most = most.map(|(w, h)| Size::<i32, Logical>::from((w as i32, h as i32)));
        let is_sheet = flag(props, "sheet");
        let radius = number(props, "radius").unwrap_or(0.0);
        // Some themes have ordinary windows instead of sheets, so the app draws all of it itself.
        let is_framed_dialog = root.is_sheet() && !is_sheet;
        let has_new_look = radius != root.radius || is_framed_dialog != root.is_framed_dialog;
        (root.radius, root.is_framed_dialog) = (radius, is_framed_dialog);
        let mode = prop(props, "mode").unwrap_or_default();
        root.mode = mode.to_owned();
        root.is_active = is_active;
        root.is_minimized = flag(props, "minimized");
        match &root.role {
            Role::Toplevel(toplevel) => {
                // The app may have got another size since it was asked for one.
                let is = root.geometry.size;
                let was = toplevel.current_state().size;
                toplevel.with_pending_state(|state| {
                    let is_done = mode == "floating" && state.size == was && !is.is_empty();
                    let old = if is_done {
                        was.and(Some(is))
                    } else {
                        state.size
                    };
                    state.size = size.or(old);
                    state.bounds = Some(most.unwrap_or(screen));
                    // Those of a part of the screen say in their names which edges they are at.
                    let is_tile = !matches!(
                        mode,
                        "floating" | "maximized" | "fullscreen" | "center" | ""
                    );
                    let at = |other: &str| is_sheet || is_tile && !mode.contains(other);
                    for (name, is_set) in [
                        (WindowState::Activated, is_active),
                        (WindowState::Resizing, flag(props, "resizing")),
                        (WindowState::Suspended, flag(props, "minimized")),
                        (WindowState::Maximized, mode == "maximized"),
                        (WindowState::Fullscreen, mode == "fullscreen"),
                        (WindowState::TiledLeft, at("right")),
                        (WindowState::TiledRight, at("left")),
                        (WindowState::TiledTop, at("bottom")),
                        (WindowState::TiledBottom, at("top")),
                    ] {
                        match is_set {
                            true => state.states.set(name),
                            false => state.states.unset(name),
                        };
                    }
                });
                toplevel.send_pending_configure();
            }
            Role::X11(window) => {
                let window = window.clone();
                let at = root.at.to_i32_round();
                if place.is_some() && root.asked.is_some_and(|asked| asked != at) {
                    // It has been moved since, and the app may ask for the same again.
                    root.asked = None;
                }
                let _ = window.set_activated(is_active);
                self.x11.set_active(&window, is_active);
                let _ = window.set_maximized(mode == "maximized");
                let _ = window.set_fullscreen(mode == "fullscreen");
                self.configure_x11(&window, at, size);
            }
            Role::Popup(_) | Role::Layer(_) | Role::Candidates => {}
        }
        if is_active {
            // Those on top are last.
            let root = self.roots.remove(index);
            self.roots.push(root);
            if !was_active {
                self.raise_x11(id);
            }
        }
        if has_new_look {
            self.refresh(id);
        }
    }

    /// Send what has changed about a window.
    pub fn refresh(&mut self, id: &str) {
        let Some(index) = self.roots.iter().position(|r| r.id == id) else {
            return;
        };
        let mut callbacks = Callbacks::default();
        let mut root = self.roots.remove(index);
        let was_mapped = root.is_mapped;
        let mut gone = root.update(&mut callbacks);
        // It may be part of another window now.
        let is_elsewhere =
            |s: &WlSurface| (self.roots.iter()).any(|r| r.surfaces.iter().any(|p| p.surface == *s));
        gone.retain(|s| !is_elsewhere(s));
        if !root.is_mapped {
            if was_mapped {
                self.unmap(&mut root);
                gone.iter().for_each(|s| self.output.leave(s));
                self.out.batch(|em| {
                    let mut gone = gone.iter().filter(|s| s.is_alive());
                    gone.try_for_each(|s| Content::of(s, |c| c.hide(em)))
                });
            }
            self.roots.insert(index, root);
            self.finish_soon(callbacks);
            return;
        }
        let is_new = !was_mapped;
        if is_new && let Role::X11(window) = &root.role {
            root.is_grabbing = self.has_to_get_keys(window);
        }
        // It ignores those that it knows.
        let surfaces = root.surfaces.iter().map(|p| &p.surface);
        surfaces.for_each(|s| self.output.enter(s));
        gone.iter().for_each(|s| self.output.leave(s));
        let view = Content::of(&root.surface, |c| c.view_id());
        for waiting in &callbacks.barriers {
            self.signal_later(waiting);
        }
        let request = (!callbacks.is_empty()).then(|| self.out.next("frame"));
        self.out.batch(|em| {
            root.write(em)?;
            for surface in gone.iter().filter(|s| s.is_alive()) {
                Content::of(surface, |c| {
                    em.destroy("view", &c.view_id())?;
                    c.hide(em)
                })?;
            }
            match request {
                Some(seq) => em.request("frame", seq, &view, &[] as &[Prop]),
                None => Ok(()),
            }
        });
        if let Some(seq) = request {
            self.frames.insert(seq, (view, callbacks));
        }
        if is_new && root.is_focus_over() {
            self.out.message("focus", &format!("{id}-input"), &[]);
        }
        let wishes = std::mem::take(&mut root.wishes);
        for wish in wishes.iter().filter(|_| is_new) {
            self.out.message(wish, id, &[]);
        }
        self.roots.insert(index, root);
    }

    // -- Surfaces ----------------------------------------------------------------

    pub fn commit(&mut self, surface: &WlSurface) {
        // Together with their parent.
        if is_sync_subsurface(surface) {
            return;
        }
        let client = surface.client();
        let client_scale = client.map_or(1.0, |c| client_state(&c).client_scale());
        with_surface_tree_upward(
            surface,
            (),
            |_, _, _| compositor::TraversalAction::DoChildren(()),
            |surface, states, _| Content::with(states, |c| c.commit(surface, states, client_scale)),
            |_, _, _| true,
        );
        if compositor::get_role(surface) == Some("cursor_image") {
            self.cursor_changed(surface);
            return;
        }
        if compositor::get_role(surface) == Some("dnd_icon") {
            self.drag_icon_changed(surface);
            return;
        }
        let screen = self.screen.to_i32_round();
        let Some(root) = self.root_of(surface) else {
            return;
        };
        let id = root.id.clone();
        let is_main = root.surface == *surface;
        let is_hidden = is_main && root.is_mapped && !Content::of(surface, |c| c.has_buffer());
        let is_layer = matches!(root.role, Role::Layer(_));
        if is_main {
            match &root.role {
                // To be shown again, it has to be configured again.
                Role::Toplevel(toplevel) if is_hidden => toplevel.reset_initial_configure_sent(),
                Role::Popup(popup) if is_hidden => popup.reset_initial_configure_sent(),
                Role::Layer(_) if is_hidden => crate::layer::reset(surface),
                Role::Toplevel(toplevel) => {
                    if !toplevel.is_initial_configure_sent() {
                        toplevel.with_pending_state(|s| s.bounds = Some(screen));
                        toplevel.send_configure();
                    }
                }
                Role::Popup(popup) if !popup.is_initial_configure_sent() => {
                    if let Err(e) = popup.send_configure() {
                        tracing::warn!("can't configure a popup: {e}");
                    }
                }
                Role::Layer(_) => self.arrange_layers(Some(surface)),
                Role::Candidates => return self.candidates_changed(surface),
                _ => {}
            }
        }
        self.refresh(&id);
        if is_hidden && is_layer {
            // It doesn't need its space any more.
            self.arrange_layers(None);
        }
    }

    pub fn surface_destroyed(&mut self, surface: &WlSurface) {
        self.remove_root(surface);
        let (number, view) = Content::of(surface, |c| (c.number, c.view_id()));
        self.surfaces.remove(&number);
        let mut is_shown = false;
        for root in &mut self.roots {
            let count = root.surfaces.len();
            root.surfaces.retain(|p| p.surface != *surface);
            if root.surfaces.len() != count {
                is_shown = true;
                root.forget_body();
            }
        }
        self.out.batch(|em| {
            if is_shown {
                em.destroy("view", &view)?;
            }
            Content::of(surface, |c| c.hide(em))
        });
        self.stop_waiting(surface);
        // The compositor may be looking at the last picture right now.
        let surface = surface.clone();
        self.later(move |_| Content::of(&surface, Content::let_go));
    }

    /// `.release`: the compositor has read a picture.
    pub fn release(&mut self, buffer: &str, props: &[Prop]) {
        let number = local(buffer).strip_prefix('s').and_then(|n| n.parse().ok());
        let surface = number.and_then(|n: u32| self.surfaces.get(&n).cloned());
        let frame = prop(props, "frame").and_then(|f| f.parse().ok());
        if let Some(error) = prop(props, "error") {
            tracing::warn!("the compositor can't show {buffer}: {error}");
            // It may be another one that has to be allowed to.
            self.later(State::ask_for_formats);
        }
        if let (Some(surface), Some(frame)) = (surface, frame) {
            Content::of(&surface, |c| c.release(frame));
        }
    }

    /// Try something again that nobody could answer.
    pub fn later(&mut self, f: impl FnOnce(&mut State) + 'static) {
        let mut f = Some(f);
        let timer = Timer::from_duration(RETRY);
        let result = self.handle.insert_source(timer, move |_, _, state| {
            if let Some(f) = f.take() {
                f(state);
            }
            TimeoutAction::Drop
        });
        if let Err(e) = result {
            tracing::warn!("can't wait: {e}");
        }
    }

    // -- Frames ------------------------------------------------------------------

    /// `.frame`: what clients have drawn is on the screen.
    pub fn frame_done(&mut self, seq: u64, props: &[Prop]) {
        let Some((view, callbacks)) = self.frames.remove(&seq) else {
            return;
        };
        let Some(time) = number(props, "time") else {
            // There is no compositor right now, or it doesn't have the object yet.
            self.later(move |state| {
                let is_it = |r: &Root| Content::of(&r.surface, |c| c.view_id()) == view;
                if !state.roots.iter().any(|r| r.is_mapped && is_it(r)) {
                    state.finish_soon(callbacks);
                    return;
                }
                let seq = state.out.next("frame");
                state
                    .out
                    .batch(|em| em.request("frame", seq, &view, &[] as &[Prop]));
                state.frames.insert(seq, (view, callbacks));
            });
            return;
        };
        let refresh = match number(props, "refresh") {
            Some(us) => {
                let old = self.refresh.as_secs_f64();
                self.refresh = Duration::from_micros(us as u64);
                if (self.refresh.as_secs_f64() / old - 1.0).abs() > 0.01 {
                    self.set_output();
                }
                Refresh::fixed(self.refresh)
            }
            None => Refresh::Unknown,
        };
        self.answer(callbacks, Duration::from_micros(time as u64), refresh);
    }

    fn answer(&mut self, callbacks: Callbacks, time: Duration, refresh: Refresh) {
        for callback in callbacks.frame {
            callback.done(time.as_millis() as u32);
        }
        for waiting in &callbacks.barriers {
            self.signal(waiting);
        }
        for feedback in callbacks.feedback {
            feedback.presented(&self.output, time, refresh, 0, Kind::Vsync);
        }
    }

    /// Don't let clients wait for something that isn't going to be shown.
    pub fn finish_soon(&mut self, callbacks: Callbacks) {
        if callbacks.is_empty() {
            return;
        }
        let mut callbacks = Some(callbacks);
        let timer = Timer::from_duration(Duration::from_millis(16));
        let result = self.handle.insert_source(timer, move |_, _, state| {
            if let Some(callbacks) = callbacks.take() {
                state.answer(callbacks, now(), Refresh::Unknown);
            }
            TimeoutAction::Drop
        });
        if let Err(e) = result {
            tracing::warn!("can't wait: {e}");
        }
    }

    /// The compositor won't answer for these objects.
    fn finish(&mut self, is_gone: impl Fn(&str) -> bool) {
        let gone = self.frames.extract_if(|_, (view, _)| is_gone(view));
        let mut all = Callbacks::default();
        gone.for_each(|(_, (_, mut callbacks))| all.append(&mut callbacks));
        self.finish_soon(all);
    }

    pub fn add_client(&mut self, stream: std::os::unix::net::UnixStream, is_sandboxed: bool) {
        let data = Arc::new(ClientState {
            is_sandboxed,
            ..Default::default()
        });
        if let Err(e) = self.display.insert_client(stream, data) {
            tracing::warn!("can't add a client: {e}");
        }
    }

    pub fn seat_of(&self, seat: &Seat<Self>) -> Option<&Person> {
        self.people.iter().find(|p| p.seat == *seat)
    }
}

/// `wayland:w3-input` → `w3-input`.
pub fn local(id: &str) -> &str {
    id.split_once(':').map_or(id, |(_, id)| id)
}

/// The monotonic clock.
pub fn now() -> Duration {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: It only writes to `time`.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut time) };
    Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
}

pub fn client_state(client: &Client) -> &CompositorClientState {
    if let Some(state) = client.get_data::<ClientState>() {
        return &state.compositor;
    }
    let xwayland = client.get_data::<smithay::xwayland::XWaylandClientData>();
    &xwayland.expect("there are no others").compositor_state
}

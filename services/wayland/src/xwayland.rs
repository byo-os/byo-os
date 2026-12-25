//! X11 apps, through XWayland.
//!
//! XWayland is an X server that is a Wayland client. We are its window manager, too: it says
//! which surface belongs to which window, and what the windows want.

use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::Stdio;
use std::time::Duration;

use byo::Prop;
use smithay::delegate_xwayland_shell;
use smithay::input::pointer::CursorImageStatus;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::Client;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::selection::SelectionTarget;
use smithay::wayland::xwayland_shell::{XWaylandShellHandler, XWaylandShellState};
use smithay::xwayland::xwm::{Reorder, ResizeEdge, WmWindowProperty, WmWindowType, XwmId};
use smithay::xwayland::{X11Surface, X11Wm, XWayland, XWaylandEvent, XwmHandler};

use crate::root::Role;
use crate::state::{State, client_state};
use crate::x11::Connection;

/// How long to wait before XWayland is started again.
const RESTART: Duration = Duration::from_secs(1);

/// Dots per inch at a scale of 1.
const DPI: f64 = 96.0;

/// The mouse cursor where apps don't say which one they want.
const ARROW: [&str; 16] = [
    "#          ",
    "##         ",
    "#.#        ",
    "#..#       ",
    "#...#      ",
    "#....#     ",
    "#.....#    ",
    "#......#   ",
    "#.......#  ",
    "#........# ",
    "#.....#####",
    "#..#..#    ",
    "#.# #..#   ",
    "##  #..#   ",
    "#    #..#  ",
    "     ####  ",
];

#[derive(Default)]
pub struct X11 {
    pub shell: Option<XWaylandShellState>,
    pub wm: Option<X11Wm>,
    client: Option<Client>,
    pub display: Option<u32>,
    extra: Option<Connection>,
}

impl State {
    pub fn start_xwayland(&mut self) {
        if self.x11.shell.is_none() {
            self.x11.shell = Some(XWaylandShellState::new::<Self>(&self.display));
        }
        let none: [(&str, &str); 0] = [];
        let display = self.x11.display;
        let started = XWayland::spawn(
            &self.display,
            display,
            none,
            true,
            Stdio::null(),
            Stdio::null(),
            |_| {},
        );
        let (xwayland, client) = match started {
            Ok(started) => started,
            Err(e) => {
                tracing::warn!("X11 apps won't work: can't start Xwayland: {e}");
                self.start_program();
                return;
            }
        };
        self.x11.client = Some(client);
        let result = self
            .handle
            .insert_source(xwayland, |event, _, state| match event {
                XWaylandEvent::Ready {
                    x11_socket,
                    display_number,
                } => state.start_window_manager(x11_socket, display_number),
                XWaylandEvent::Error => {
                    tracing::warn!("Xwayland has ended while it was starting");
                    state.start_program();
                }
            });
        if let Err(e) = result {
            tracing::warn!("can't wait for Xwayland: {e}");
        }
    }

    fn start_window_manager(&mut self, socket: UnixStream, number: u32) {
        let Some(client) = self.x11.client.clone() else {
            return;
        };
        let mut wm = match X11Wm::start_wm::<Self>(self.handle.clone(), socket, client) {
            Ok(wm) => wm,
            Err(e) => {
                tracing::error!("can't be the window manager of Xwayland: {e}");
                return;
            }
        };
        let width = ARROW[0].len();
        let pixels = ARROW
            .iter()
            .flat_map(|row| row.bytes())
            .flat_map(|b| match b {
                b'#' => [0, 0, 0, 255],
                b'.' => [255; 4],
                _ => [0; 4],
            });
        let pixels: Vec<u8> = pixels.collect();
        let size = (width as u16, ARROW.len() as u16).into();
        if let Err(e) = wm.set_cursor(&pixels, size, (0, 0).into()) {
            tracing::warn!("can't set the cursor of Xwayland: {e}");
        }
        self.x11.wm = Some(wm);
        self.x11.display = Some(number);
        self.x11.extra = Connection::new(number)
            .inspect_err(|e| tracing::warn!("can't connect to Xwayland: {e}"))
            .ok();
        tracing::info!("X11 apps can use DISPLAY=:{number}");
        self.scale_x11();
        self.share_clipboard_with_x11();
        self.start_program();
    }

    /// X11 has no scales. Windows are as large as they are in pixels, and apps draw larger
    /// if the resolution says so.
    pub fn scale_x11(&mut self) {
        let Some(client) = &self.x11.client else {
            return;
        };
        client_state(client).set_client_scale(self.scale);
        let Some(wm) = &mut self.x11.wm else {
            return;
        };
        let dpi = (self.scale * DPI * 1024.0) as i32;
        let whole = self.scale.floor().max(1.0);
        let settings = [
            ("Xft/DPI", dpi),
            ("Gdk/WindowScalingFactor", whole as i32),
            ("Gdk/UnscaledDPI", (dpi as f64 / whole) as i32),
        ];
        let settings = settings.map(|(name, value)| (name.to_owned(), value.into()));
        if let Err(e) = wm.set_xsettings(settings.into_iter()) {
            tracing::warn!("can't tell X11 apps about the scale: {e}");
        }
    }

    /// Send Xwayland what Smithay has only queued. It forgets to do that for the clipboard,
    /// but does it after changing the order of windows, even if there are none.
    pub fn flush_x11(&mut self) {
        if let Some(wm) = &mut self.x11.wm {
            let none = std::iter::empty::<&X11Surface>();
            let _ = wm.update_stacking_order_downwards(none);
        }
    }

    fn x11_root(&mut self, window: &X11Surface) -> Option<String> {
        let is_it = |r: &&crate::root::Root| matches!(&r.role, Role::X11(w) if w == window);
        self.roots.iter().find(is_it).map(|r| r.id.clone())
    }

    /// The window is about to be shown, or has changed.
    fn update_x11(&mut self, window: &X11Surface) {
        let Some(id) = self.x11_root(window) else {
            return;
        };
        let parent = window.is_transient_for();
        let parent = parent.and_then(|parent| {
            let is_it =
                |r: &&crate::root::Root| matches!(&r.role, Role::X11(w) if w.window_id() == parent);
            self.roots.iter().find(is_it).map(|r| r.id.clone())
        });
        let has_frame = !window.is_decorated()
            && !matches!(
                window.window_type(),
                Some(WmWindowType::Splash | WmWindowType::Notification | WmWindowType::Tooltip)
            );
        let mut title = window.title();
        if title.is_empty() {
            let extra = self.x11.extra.as_ref();
            title = extra.and_then(|x| x.title(window)).unwrap_or_default();
        }
        let root = self.root(&id).expect("it was found");
        root.title = title;
        root.app = window.class();
        root.parent = parent.filter(|p| *p != id);
        root.is_framed = has_frame;
        root.is_modal = window.is_popup(); // This is what Smithay calls it.
        self.refresh(&id);
    }

    fn remove_x11(&mut self, window: &X11Surface) {
        if let Some(id) = self.x11_root(window)
            && let Some(surface) = self.root(&id).map(|r| r.surface.clone())
        {
            self.remove_root(&surface);
        }
    }

    /// Ask the window daemon for something.
    fn ask_x11(&mut self, window: &X11Surface, what: &'static str, props: &[Prop]) {
        if let Some(surface) = window.wl_surface() {
            self.ask(&surface, what, props);
        }
    }

    /// The seat of who drags a window.
    fn dragging_seat(&self) -> Vec<Prop> {
        let person = self.people.iter().find(|p| p.is_pressing());
        let person = person.or(self.people.first());
        person
            .map(|p| Prop::val("seat", p.name.as_str()))
            .into_iter()
            .collect()
    }
}

impl XWaylandShellHandler for State {
    fn xwayland_shell_state(&mut self) -> &mut XWaylandShellState {
        self.x11
            .shell
            .as_mut()
            .expect("there is no Xwayland without it")
    }

    fn surface_associated(&mut self, _: XwmId, surface: WlSurface, window: X11Surface) {
        if self.x11_root(&window).is_some() {
            return;
        }
        let at = window.geometry().loc.to_f64();
        let wishes = [
            (window.is_fullscreen(), "fullscreen"),
            (window.is_maximized(), "maximize"),
        ];
        let root = self.add_root(Role::X11(window.clone()), surface);
        root.at = at;
        root.wishes = wishes.iter().filter(|w| w.0).map(|w| w.1).collect();
        root.is_menu = window.is_override_redirect()
            && matches!(
                window.window_type(),
                Some(WmWindowType::DropdownMenu | WmWindowType::PopupMenu | WmWindowType::Menu)
            );
        self.update_x11(&window);
    }
}

impl XwmHandler for State {
    fn xwm_state(&mut self, _: XwmId) -> &mut X11Wm {
        self.x11.wm.as_mut().expect("it is the one that asks")
    }

    fn new_window(&mut self, _: XwmId, _: X11Surface) {}

    fn new_override_redirect_window(&mut self, _: XwmId, _: X11Surface) {}

    fn map_window_request(&mut self, _: XwmId, window: X11Surface) {
        if let Some(Err(e)) = self.x11.extra.as_ref().map(|x| x.prepare(&window)) {
            tracing::warn!("can't prepare an X11 window: {e}");
        }
        if let Err(e) = window.set_mapped(true) {
            tracing::warn!("can't show an X11 window: {e}");
        }
    }

    fn map_window_notify(&mut self, _: XwmId, window: X11Surface) {
        self.update_x11(&window);
    }

    fn mapped_override_redirect_window(&mut self, _: XwmId, window: X11Surface) {
        self.update_x11(&window);
    }

    fn unmapped_window(&mut self, _: XwmId, window: X11Surface) {
        if !window.is_override_redirect() {
            let _ = window.set_mapped(false);
        }
        self.remove_x11(&window);
    }

    fn destroyed_window(&mut self, _: XwmId, window: X11Surface) {
        self.remove_x11(&window);
    }

    fn configure_request(
        &mut self,
        _: XwmId,
        window: X11Surface,
        x: Option<i32>,
        y: Option<i32>,
        w: Option<u32>,
        h: Option<u32>,
        _: Option<Reorder>,
    ) {
        let mut geometry = window.geometry();
        let id = self.x11_root(&window);
        if !window.is_maximized() && !window.is_fullscreen() {
            geometry.size.w = w.map_or(geometry.size.w, |w| w as i32);
            geometry.size.h = h.map_or(geometry.size.h, |h| h as i32);
            geometry.loc.x = x.unwrap_or(geometry.loc.x);
            geometry.loc.y = y.unwrap_or(geometry.loc.y);
        }
        // It needs an answer, even if nothing changes.
        if let Err(e) = window.configure(geometry) {
            tracing::warn!("can't configure an X11 window: {e}");
        }
        if let Some(root) = id.and_then(|id| self.root(&id))
            && root.is_mapped
            && (x.is_some() || y.is_some())
            && geometry.loc.to_f64() != root.at
        {
            root.asked = Some(geometry.loc);
            let id = root.id.clone();
            self.refresh(&id);
        }
    }

    fn configure_notify(
        &mut self,
        _: XwmId,
        window: X11Surface,
        geometry: Rectangle<i32, Logical>,
        _: Option<u32>,
    ) {
        if window.is_override_redirect()
            && let Some(id) = self.x11_root(&window)
            && let Some(root) = self.root(&id)
        {
            root.at = geometry.loc.to_f64();
            self.refresh(&id);
        }
    }

    fn property_notify(&mut self, _: XwmId, window: X11Surface, property: WmWindowProperty) {
        use WmWindowProperty::*;
        if matches!(
            property,
            Title | Class | NormalHints | TransientFor | WindowType | MotifHints
        ) {
            self.update_x11(&window);
        }
    }

    fn maximize_request(&mut self, _: XwmId, window: X11Surface) {
        self.ask_x11(&window, "maximize", &[]);
    }

    fn unmaximize_request(&mut self, _: XwmId, window: X11Surface) {
        self.ask_x11(&window, "unmaximize", &[]);
    }

    fn fullscreen_request(&mut self, _: XwmId, window: X11Surface) {
        self.ask_x11(&window, "fullscreen", &[]);
    }

    fn unfullscreen_request(&mut self, _: XwmId, window: X11Surface) {
        self.ask_x11(&window, "unfullscreen", &[]);
    }

    fn minimize_request(&mut self, _: XwmId, window: X11Surface) {
        self.ask_x11(&window, "minimize", &[]);
    }

    fn unminimize_request(&mut self, _: XwmId, window: X11Surface) {
        self.ask_x11(&window, "activate", &[]);
    }

    fn resize_request(&mut self, _: XwmId, window: X11Surface, _: u32, edge: ResizeEdge) {
        let edges = match edge {
            ResizeEdge::Top => "top",
            ResizeEdge::Bottom => "bottom",
            ResizeEdge::Left => "left",
            ResizeEdge::Right => "right",
            ResizeEdge::TopLeft => "top-left",
            ResizeEdge::TopRight => "top-right",
            ResizeEdge::BottomLeft => "bottom-left",
            ResizeEdge::BottomRight => "bottom-right",
        };
        let mut props = self.dragging_seat();
        props.push(Prop::val("edges", edges));
        self.ask_x11(&window, "resize", &props);
    }

    fn move_request(&mut self, _: XwmId, window: X11Surface, _: u32) {
        let seat = self.dragging_seat();
        self.ask_x11(&window, "move", &seat);
    }

    fn allow_selection_access(&mut self, _: XwmId, _: SelectionTarget) -> bool {
        true
    }

    fn send_selection(&mut self, _: XwmId, target: SelectionTarget, mime: String, fd: OwnedFd) {
        self.read_clipboard(0, target, mime, fd);
    }

    fn new_selection(&mut self, _: XwmId, target: SelectionTarget, mimes: Vec<String>) {
        self.offered_by_x11(target, mimes);
    }

    fn cleared_selection(&mut self, _: XwmId, target: SelectionTarget) {
        self.cleared_by_x11(target);
    }

    fn disconnected(&mut self, _: XwmId) {
        tracing::warn!("Xwayland has ended");
        self.x11.wm = None;
        self.x11.client = None;
        for person in &mut self.people {
            person.set_cursor(CursorImageStatus::default_named());
        }
        let result = self
            .handle
            .insert_source(Timer::from_duration(RESTART), |_, _, state| {
                state.start_xwayland();
                TimeoutAction::Drop
            });
        if let Err(e) = result {
            tracing::warn!("can't start Xwayland again: {e}");
        }
    }
}

delegate_xwayland_shell!(State);

//! X11 apps, through XWayland.
//!
//! XWayland is an X server that is a Wayland client. We are its window manager, too: it says
//! which surface belongs to which window, and what the windows want.

use std::collections::HashSet;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::Stdio;
use std::time::Duration;

use byo::Prop;
use smithay::delegate_xwayland_shell;
use smithay::input::pointer::CursorImageStatus;
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{Interest, Mode, PostAction, RegistrationToken};
use smithay::reexports::wayland_server::Client;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle, Size};
use smithay::wayland::selection::SelectionTarget;
use smithay::wayland::xwayland_shell::{XWaylandShellHandler, XWaylandShellState};
use smithay::xwayland::xwm::{Reorder, ResizeEdge, WmWindowProperty, WmWindowType, XwmId};
use smithay::xwayland::{X11Surface, X11Wm, XWayland, XWaylandEvent, XwmHandler};

use crate::content::Content;
use crate::input::{Focus, Person};
use crate::out::clean;
use crate::root::Role;
use crate::state::{State, client_state};
use crate::x11::{Connection, Wish};
use crate::xdnd::Xdnd;

/// How long to wait before XWayland is started again.
const RESTART: Duration = Duration::from_secs(1);

/// How long a window can take to draw itself in a new size.
const DRAWING: Duration = Duration::from_millis(500);

/// Dots per inch at a scale of 1.
const DPI: f64 = 96.0;

/// Nobody can read more than this of a title.
const MOST_TITLE: usize = 1000;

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
    /// Windows whose parents had to wait for them from the start
    modal: HashSet<u32>,
    pub shell: Option<XWaylandShellState>,
    /// It stays there after Xwayland has ended, until there is a new one. Smithay may still
    /// ask for it.
    wm: Option<X11Wm>,
    is_running: bool,
    source: Option<RegistrationToken>,
    pub client: Option<Client>,
    pub display: Option<u32>,
    extra: Option<Connection>,
    pub xdnd: Option<Xdnd>,
}

impl X11 {
    pub fn wm(&mut self) -> Option<&mut X11Wm> {
        self.wm.as_mut().filter(|_| self.is_running)
    }

    /// Say which window is in front.
    pub fn set_active(&mut self, window: &X11Surface, is_active: bool) {
        if let Some(extra) = &mut self.extra {
            extra.set_active(window, is_active);
        }
    }

    /// The display that apps can use.
    pub fn display(&self) -> Option<u32> {
        self.display.filter(|_| self.is_running)
    }
}

impl State {
    /// Launchers such as `dmenu` grab the keyboard and expect to get it. Xwayland has it
    /// already if another X11 app has the focus.
    pub fn has_to_get_keys(&self, window: &X11Surface) -> bool {
        let is_x11 = |p: &Person| matches!(p.keyboard.current_focus(), Some(Focus::X11(_)));
        let is_menu = !matches!(
            window.window_type(),
            None | Some(WmWindowType::Normal | WmWindowType::Dialog)
        );
        let takes_input = window.hints().and_then(|h| h.input) != Some(false);
        window.is_override_redirect() && !is_menu && takes_input && !self.people.iter().any(is_x11)
    }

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
                self.restart_xwayland();
                return;
            }
        };
        self.x11.client = Some(client);
        self.tell_outputs();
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
                    state.restart_xwayland();
                }
            });
        match result {
            Ok(source) => self.x11.source = Some(source),
            Err(e) => tracing::warn!("can't wait for Xwayland: {e}"),
        }
    }

    /// Try again after a while, unless it has never worked.
    fn restart_xwayland(&mut self) {
        if self.x11.wm.is_none() {
            return;
        }
        let result = self
            .handle
            .insert_source(Timer::from_duration(RESTART), |_, _, state| {
                // This gives the display free.
                if let Some(old) = state.x11.source.take() {
                    state.handle.remove(old);
                }
                state.start_xwayland();
                TimeoutAction::Drop
            });
        if let Err(e) = result {
            tracing::warn!("can't start Xwayland again: {e}");
        }
    }

    fn start_window_manager(&mut self, socket: UnixStream, number: u32) {
        let Some(client) = self.x11.client.clone() else {
            return;
        };
        let started = crate::relay::start(socket, number)
            .map_err(Into::into)
            .and_then(|socket| X11Wm::start_wm::<Self>(self.handle.clone(), socket, client));
        let mut wm = match started {
            Ok(wm) => wm,
            Err(e) => {
                tracing::error!("can't be the window manager of Xwayland: {e}");
                self.start_program();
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
        self.x11.is_running = true;
        self.x11.display = Some(number);
        self.x11.extra = Connection::new(number)
            .inspect_err(|e| tracing::warn!("can't connect to Xwayland: {e}"))
            .ok();
        self.x11.xdnd = Xdnd::new(number)
            .inspect_err(|e| tracing::warn!("can't drag to X11 apps: {e}"))
            .ok();
        let extra = self.x11.extra.as_ref().and_then(|x| x.fd().ok());
        self.listen_x11(extra, |x11| x11.extra.is_some());
        let xdnd = self.x11.xdnd.as_ref().and_then(|x| x.fd().ok());
        self.listen_x11(xdnd, |x11| x11.xdnd.is_some());
        tracing::info!("X11 apps can use DISPLAY=:{number}");
        self.scale_x11();
        if self.outputs.has_several() {
            self.tell_x11_main();
        }
        self.share_clipboard_with_x11();
        self.start_program();
    }

    /// X11 has no scales. Windows are as large as they are in pixels, and apps draw larger
    /// if the resolution says so.
    /// This tells X11 apps about the theme as well.
    pub fn scale_x11(&mut self) {
        let Some(client) = &self.x11.client else {
            return;
        };
        client_state(client).set_client_scale(self.scale);
        // Wine doesn't look at XSETTINGS, so `byo-toolkits` tells it.
        let dpi = self.scale * self.xsettings.text_scale * DPI;
        if let Some(display) = self.x11.display {
            let props = [
                Prop::val("name", format!(":{display}")),
                Prop::val("dpi", dpi.round().to_string()),
            ];
            self.out.batch(|em| em.upsert("x11-display", "x11", &props));
        }
        let Some(wm) = self.x11.wm() else {
            return;
        };
        let theme = &self.xsettings;
        let dpi = (dpi * 1024.0) as i32;
        let whole = self.scale.floor().max(1.0);
        let settings = [
            ("Xft/DPI", dpi),
            ("Gdk/WindowScalingFactor", whole as i32),
            ("Gdk/UnscaledDPI", (dpi as f64 / whole) as i32),
            ("Gtk/CursorThemeSize", (theme.cursor_size * whole) as i32),
            ("Gtk/EnableAnimations", theme.is_moving.into()),
        ];
        let settings = settings.map(|(name, value)| (name.to_owned(), value.into()));
        let texts = theme.texts.iter();
        let texts = texts.map(|(name, text)| ((*name).to_owned(), text.clone().into()));
        if let Err(e) = wm.set_xsettings(settings.into_iter().chain(texts)) {
            tracing::warn!("can't tell X11 apps about the scale: {e}");
        }
    }

    /// Say which screen is the main one. X11 apps open there if they don't know better.
    pub fn tell_x11_main(&mut self) {
        let main = self.outputs.main().output.clone();
        if let Some(wm) = self.x11.wm()
            && let Err(e) = wm.set_randr_primary_output(Some(&main))
        {
            // It is also an error if that is so already.
            tracing::debug!("can't say which screen is the main one for X11: {e}");
        }
    }

    /// 0 is somewhere else for X11 apps, as there is another screen at the left or top. Their windows
    /// stay where one sees them.
    pub fn shift_x11(&mut self) {
        let corner = self.outputs.corner();
        let mut managed = Vec::new();
        let mut others = Vec::new();
        for root in &mut self.roots {
            match &root.role {
                // Menus and so on are only where their apps want them to be.
                Role::X11(window) if window.is_override_redirect() => {
                    root.at = (window.geometry().loc + corner).to_f64();
                    others.push(root.id.clone());
                }
                Role::X11(window) => managed.push((window.clone(), root.at.to_i32_round())),
                _ => {}
            }
        }
        for (window, at) in managed {
            self.configure_x11(&window, at, None);
        }
        others.iter().for_each(|id| self.refresh(id));
    }

    /// Send Xwayland what Smithay has only queued. It forgets to do that for the clipboard,
    /// but does it after changing the order of windows, even if there are none.
    pub fn flush_x11(&mut self) {
        if let Some(wm) = self.x11.wm() {
            let none = std::iter::empty::<&X11Surface>();
            let _ = wm.update_stacking_order_downwards(none);
        }
    }

    /// Tell Xwayland that a window is in front now, together with its dialogs.
    pub fn raise_x11(&mut self, id: &str) {
        let is_above = |r: &&crate::root::Root| r.id == id || r.parent.as_deref() == Some(id);
        let mut above: Vec<_> = self.roots.iter().filter(is_above).collect();
        above.sort_by_key(|r| r.id != id);
        let windows = above.into_iter().filter_map(|r| match &r.role {
            Role::X11(window) if r.is_mapped => Some(window.clone()),
            _ => None,
        });
        let windows: Vec<_> = windows.collect();
        let Some(wm) = self.x11.wm() else {
            return;
        };
        for window in windows {
            if let Err(e) = wm.raise_window(&window) {
                tracing::warn!("can't raise an X11 window: {e}");
            }
        }
    }

    fn x11_root(&mut self, window: &X11Surface) -> Option<String> {
        let is_it = |r: &&crate::root::Root| matches!(&r.role, Role::X11(w) if w == window);
        self.roots.iter().find(is_it).map(|r| r.id.clone())
    }

    /// Docks and so on show it if they don't know the app.
    fn update_icon(&mut self, window: &X11Surface) {
        let Some(id) = self.x11_root(window) else {
            return;
        };
        let Some(extra) = &self.x11.extra else {
            return;
        };
        let icon = extra.icon(window.window_id());
        let icon = icon.map(|picture| self.out.upload(&picture));
        let root = self.root(&id).expect("it was found");
        let old = std::mem::replace(&mut root.icon, icon);
        self.refresh(&id);
        if let Some(old) = old {
            self.out.delete(old);
        }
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
        let extra = self.x11.extra.as_ref();
        let bus = extra.map(|x| x.bus(window)).unwrap_or_default();
        if let Some(surface) = window.wl_surface() {
            Content::of(&surface, |c| c.bus = bus);
        }
        let is_modal = self.x11.modal.contains(&window.window_id());
        let root = self.root(&id).expect("it was found");
        root.title = clean(&title, MOST_TITLE);
        root.app = clean(&window.class(), MOST_TITLE);
        root.parent = parent.filter(|p| *p != id);
        root.is_framed = has_frame;
        root.is_tool = matches!(
            window.window_type(),
            Some(WmWindowType::Utility | WmWindowType::Toolbar)
        );
        root.is_modal = is_modal || window.is_popup(); // This is what Smithay calls it.
        self.refresh(&id);
    }

    /// Wake up when a connection has something to read, for as long as it is there.
    fn listen_x11(&mut self, fd: Option<OwnedFd>, is_there: fn(&X11) -> bool) {
        let Some(fd) = fd else {
            return;
        };
        // What there is to read is read after each turn of the loop.
        let source = Generic::new(fd, Interest::READ, Mode::Level);
        let result = self.handle.insert_source(source, move |_, _, state| {
            Ok(match is_there(&state.x11) {
                true => PostAction::Continue,
                false => PostAction::Remove,
            })
        });
        if let Err(e) = result {
            tracing::warn!("can't listen to Xwayland: {e}");
        }
    }

    fn x11_window(&self, id: u32) -> Option<(X11Surface, Point<i32, Logical>)> {
        self.roots.iter().find_map(|r| match &r.role {
            Role::X11(w) if w.window_id() == id => Some((w.clone(), r.at.to_i32_round())),
            _ => None,
        })
    }

    /// Find out which windows have drawn themselves in a new size.
    pub fn update_x11_sizes(&mut self) {
        // Waiting for an answer can bring more events, and the loop doesn't wake up for them.
        while self.handle_x11_events() {}
    }

    /// Returns whether there were any.
    fn handle_x11_events(&mut self) -> bool {
        let Some(extra) = &mut self.x11.extra else {
            return false;
        };
        let drawn = extra.drawn().unwrap_or_else(|_| {
            // Xwayland has ended.
            self.x11.extra = None;
            self.x11.xdnd = None;
            Vec::new()
        });
        let extra = self.x11.extra.as_mut();
        let wishes = extra.map(|x| std::mem::take(&mut x.wishes));
        let wishes = wishes.unwrap_or_default();
        let has_any = !drawn.is_empty() || !wishes.is_empty();
        for (window, wish) in wishes {
            let Some((window, _)) = self.x11_window(window) else {
                continue;
            };
            let is_x11 = |p: &Person| matches!(p.keyboard.current_focus(), Some(Focus::X11(_)));
            // Others would lose the keyboard while someone types.
            match wish {
                Wish::Activate { is_wanted } if is_wanted || self.people.iter().any(is_x11) => {
                    self.ask_x11(&window, "activate", &[]);
                }
                Wish::Activate { .. } => {}
                Wish::Close => self.ask_x11(&window, "close", &[]),
                Wish::Icon => self.update_icon(&window),
            }
        }
        for id in drawn {
            let Some((window, at)) = self.x11_window(id) else {
                continue;
            };
            let next = self.x11.extra.as_mut().and_then(|x| x.finish(&window));
            if next.is_some() {
                self.configure_x11(&window, at, next);
            }
        }
        has_any
    }

    /// `at` is on the plane of all screens.
    pub fn configure_x11(
        &mut self,
        window: &X11Surface,
        at: Point<i32, Logical>,
        size: Option<Size<i32, Logical>>,
    ) {
        let old = window.geometry();
        let at = at - self.outputs.corner();
        let mut new = Rectangle::new(at, size.unwrap_or(old.size));
        if let Some(extra) = &mut self.x11.extra {
            if extra.resize_later(window, size) {
                new.size = old.size;
            } else if new.size != old.size {
                match extra.resizing(window) {
                    Ok(Some(value)) => self.wait_for_x11(window.clone(), value),
                    Ok(None) => {}
                    Err(e) => {
                        tracing::debug!("can't resize an X11 window smoothly: {e}");
                        extra.finish(window);
                        extra.forget(window);
                    }
                }
            }
        }
        if new != old
            && let Err(e) = window.configure(new)
        {
            tracing::warn!("can't configure an X11 window: {e}");
        }
    }

    /// Show a window anyway if it doesn't tell that it has drawn itself.
    fn wait_for_x11(&mut self, window: X11Surface, value: u32) {
        let timer = Timer::from_duration(DRAWING);
        let result = self.handle.insert_source(timer, move |_, _, state| {
            let extra = state.x11.extra.as_mut();
            if let Some(size) = extra.and_then(|x| x.give_up(&window, value)) {
                let at = window.geometry().loc + state.outputs.corner();
                state.configure_x11(&window, at, Some(size));
            }
            TimeoutAction::Drop
        });
        if let Err(e) = result {
            tracing::warn!("can't wait for an X11 window: {e}");
        }
    }

    fn remove_x11(&mut self, window: &X11Surface) {
        if let Some(extra) = &mut self.x11.extra {
            extra.forget(window);
            extra.set_active(window, false);
        }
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
        let geometry = window.geometry();
        let at = geometry.loc + self.outputs.corner();
        let mut wishes = Vec::new();
        if window.is_fullscreen() {
            // Games put their window on the screen that they want to fill. Without a place, it is at 0.
            let place = Rectangle::new(at, geometry.size).to_f64();
            let screen = &self.outputs.around(place).id;
            if self.outputs.has_several() && geometry.loc != Point::default() && !screen.is_empty()
            {
                let to = Prop::val("to", screen.as_str());
                wishes.push(("to-screen", vec![to]));
            }
            wishes.push(("fullscreen", Vec::new()));
        }
        if window.is_maximized() {
            wishes.push(("maximize", Vec::new()));
        }
        let root = self.add_root(Role::X11(window.clone()), surface);
        root.at = at.to_f64();
        root.wishes = wishes;
        root.is_menu = window.is_override_redirect()
            && matches!(
                window.window_type(),
                Some(WmWindowType::DropdownMenu | WmWindowType::PopupMenu | WmWindowType::Menu)
            );
        self.update_x11(&window);
        self.update_icon(&window);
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
        let id = window.window_id();
        let is_modal = (self.x11.extra.as_ref()).is_some_and(|x| x.is_modal(id));
        if is_modal {
            self.x11.modal.insert(id);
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
        self.x11.modal.remove(&window.window_id());
        self.remove_x11(&window);
    }

    fn destroyed_window(&mut self, _: XwmId, window: X11Surface) {
        self.x11.modal.remove(&window.window_id());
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
        let at = geometry.loc + self.outputs.corner();
        if let Some(root) = id.and_then(|id| self.root(&id))
            && root.is_mapped
            && (x.is_some() || y.is_some())
            && at.to_f64() != root.at
        {
            root.asked = Some(at);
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
        let at = geometry.loc + self.outputs.corner();
        if window.is_override_redirect()
            && let Some(id) = self.x11_root(&window)
            && let Some(root) = self.root(&id)
        {
            root.at = at.to_f64();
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
        self.x11.is_running = false;
        self.x11.extra = None;
        self.x11.xdnd = None;
        self.x11.client = None;
        self.x11.modal.clear();
        for person in &mut self.people {
            person.set_cursor(CursorImageStatus::default_named());
        }
        self.restart_xwayland();
    }
}

delegate_xwayland_shell!(State);

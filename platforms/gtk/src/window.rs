//! Windows of Adwaita, one for each of the engine

use std::cell::Cell;

use adw::prelude::*;
use byo_compositor::engine::{Input, NodeId, WindowAsk, WindowState};
use gtk::{gdk, glib};

use crate::content::Content;
use crate::input::{self, Hands};
use crate::{inbox, widgets};

pub struct Window {
    pub window: adw::Window,
    pub content: Content,
    decorations: Option<String>,
    /// The title bar, if it isn't on top of the content
    header: Option<adw::HeaderBar>,
    hands: Hands,
    /// Shown already. Before, it waits for what is in it, so that nobody sees an empty one.
    is_shown: bool,
}

impl Window {
    pub fn new(state: &WindowState) -> Self {
        let id = state.id;
        let window = adw::Window::new();
        let content = Content::new(id);
        let hands = input::listen(&window, &content);
        window.connect_close_request(move |_| {
            // The app decides about it.
            inbox::push(Input::Close { window: id });
            glib::Propagation::Stop
        });
        window.connect_is_active_notify(move |w| {
            let is_focused = w.is_active();
            inbox::push(Input::Focus {
                window: id,
                is_focused,
            });
        });
        gtk::prelude::GtkWindowExt::connect_focus_visible_notify(&window, |_| {
            glib::idle_add_local_once(widgets::show_rings);
        });
        window.connect_realize({
            let content = content.clone();
            move |window| {
                let Some(surface) = window.surface() else {
                    return;
                };
                if let Some(toplevel) = surface.downcast_ref::<gdk::Toplevel>() {
                    let told = Cell::new([false; 3]);
                    toplevel.connect_state_notify(move |t| tell_state(id, t.state(), &told));
                }
                let content = content.downgrade();
                surface.connect_scale_notify(move |_| {
                    if let Some(content) = content.upgrade() {
                        content.scale_changed();
                    }
                });
            }
        });
        let mut new = Self {
            window,
            content,
            decorations: None,
            header: None,
            hands,
            is_shown: false,
        };
        new.decorate(state.decorations.clone());
        // Nothing is laid out before the engine knows a size.
        new.content.tell(state.size[0], state.size[1]);
        new
    }

    /// `parent` is the window that this one is about.
    pub fn set(&mut self, state: &WindowState, parent: Option<&adw::Window>, is_new: bool) {
        if !is_new && self.decorations != state.decorations {
            self.decorate(state.decorations.clone());
        }
        let window = &self.window;
        window.set_title(Some(&state.title));
        window.set_resizable(state.is_resizable);
        window.set_transient_for(parent);
        window.set_modal(state.is_modal && parent.is_some());
        self.content.set_sizes(state.min, state.size);
        if is_new || state.is_new_size {
            let bar = self
                .header
                .as_ref()
                .map_or(0, |h| h.measure(gtk::Orientation::Vertical, -1).1);
            let [width, height] = state.size.map(|v| v.ceil() as i32);
            window.set_default_size(width.max(1), height.max(1) + bar);
        }
    }

    fn decorate(&mut self, decorations: Option<String>) {
        // It can only be in one of them.
        if self.content.parent().is_some() {
            if let Some(view) = self.content.parent().and_downcast::<gtk::Overlay>() {
                view.set_child(None::<&gtk::Widget>);
            }
            let view = self.content.ancestor(adw::ToolbarView::static_type());
            if let Some(view) = view.and_downcast::<adw::ToolbarView>() {
                view.set_content(None::<&gtk::Widget>);
            }
            self.window.set_content(None::<&gtk::Widget>);
        }
        self.header = None;
        if self.decorations.as_deref() == Some("overlay") {
            inbox::push(Input::Covered {
                window: self.content.id(),
                area: [0.0; 4],
                corners: [0.0; 4],
            });
        }
        match decorations.as_deref() {
            Some("none") => self.window.set_content(Some(&self.content)),
            Some("overlay") => {
                let view = gtk::Overlay::new();
                view.set_child(Some(&self.content));
                // Only the buttons, so that all else at the top still belongs to the content.
                let sides = [
                    (
                        gtk::WindowControls::new(gtk::PackType::Start),
                        gtk::Align::Start,
                    ),
                    (
                        gtk::WindowControls::new(gtk::PackType::End),
                        gtk::Align::End,
                    ),
                ];
                let id = self.content.id();
                for (buttons, align) in &sides {
                    buttons.set_halign(*align);
                    buttons.set_valign(gtk::Align::Start);
                    buttons.add_css_class("byo-window-buttons");
                    view.add_overlay(buttons);
                }
                self.window.set_content(Some(&view));
                let [left, right] = sides.map(|(buttons, _)| buttons);
                tell_covered(id, &left, &right);
                // People can choose which buttons there are, and where.
                let other = right.downgrade();
                left.connect_empty_notify(move |left| {
                    if let Some(right) = other.upgrade() {
                        tell_covered(id, left, &right);
                    }
                });
                let other = left.downgrade();
                right.connect_empty_notify(move |right| {
                    if let Some(left) = other.upgrade() {
                        tell_covered(id, &left, right);
                    }
                });
            }
            _ => {
                let view = adw::ToolbarView::new();
                let header = adw::HeaderBar::new();
                view.add_top_bar(&header);
                view.set_content(Some(&self.content));
                self.window.set_content(Some(&view));
                self.header = Some(header);
            }
        }
        self.window
            .set_decorated(decorations.as_deref() != Some("none"));
        self.decorations = decorations;
    }

    /// Shows it once something is in it.
    pub fn show(&mut self) {
        if self.is_shown || self.content.root().is_none_or(|r| !r.has_children()) {
            return;
        }
        self.is_shown = true;
        self.window.present();
    }

    pub fn is_shown(&self) -> bool {
        self.is_shown
    }

    pub fn ask(&self, ask: WindowAsk) {
        let window = &self.window;
        match ask {
            WindowAsk::Minimize => window.minimize(),
            WindowAsk::Maximize => window.maximize(),
            WindowAsk::Fullscreen => window.fullscreen(),
            WindowAsk::Restore => {
                window.unfullscreen();
                window.unmaximize();
                if self.is_shown {
                    window.present();
                }
            }
            WindowAsk::Raise if self.is_shown => window.present(),
            WindowAsk::Raise => {}
            WindowAsk::Move => self.drag(None),
            WindowAsk::Resize(edge) => self.drag(edge_of(edge)),
        }
    }

    /// The window goes with the pointer that is down, or only an edge of it.
    fn drag(&self, edge: Option<gdk::SurfaceEdge>) {
        let Some(press) = self.hands.last_press() else {
            return;
        };
        let Some(surface) = self.window.surface().and_downcast::<gdk::Toplevel>() else {
            return;
        };
        let (x, y) = press.place;
        match edge {
            None => surface.begin_move(&press.device, press.button, x, y, press.time),
            Some(edge) => {
                surface.begin_resize(edge, Some(&press.device), press.button, x, y, press.time);
            }
        }
        // Whoever moves windows has the pointer now, so nobody tells us that it goes up.
        self.hands.let_go();
    }
}

/// `told` is whether it was fullscreen, maximized and minimized. Wayland doesn't tell about the last one.
fn tell_state(window: NodeId, state: gdk::ToplevelState, told: &Cell<[bool; 3]>) {
    let new = [
        gdk::ToplevelState::FULLSCREEN,
        gdk::ToplevelState::MAXIMIZED,
        gdk::ToplevelState::MINIMIZED,
    ]
    .map(|s| state.contains(s));
    if told.replace(new) != new {
        let [fullscreen, maximized, minimized] = new;
        inbox::push(Input::State {
            window,
            fullscreen,
            maximized,
            minimized,
        });
    }
}

/// How much of the top the buttons of an `overlay` need, with the space around them
fn tell_covered(window: NodeId, left: &gtk::WindowControls, right: &gtk::WindowControls) {
    let size = |buttons: &gtk::WindowControls| {
        if buttons.is_empty() {
            return [0.0; 2];
        }
        let natural = |way| buttons.measure(way, -1).1 as f32;
        [
            natural(gtk::Orientation::Horizontal),
            natural(gtk::Orientation::Vertical),
        ]
    };
    let (left, right) = (size(left), size(right));
    inbox::push(Input::Covered {
        window,
        area: [left[1].max(right[1]), 0.0, 0.0, 0.0],
        corners: [left[0], right[0], 0.0, 0.0],
    });
}

fn edge_of(name: &str) -> Option<gdk::SurfaceEdge> {
    Some(match name {
        "top" => gdk::SurfaceEdge::North,
        "bottom" => gdk::SurfaceEdge::South,
        "left" => gdk::SurfaceEdge::West,
        "right" => gdk::SurfaceEdge::East,
        "top-left" => gdk::SurfaceEdge::NorthWest,
        "top-right" => gdk::SurfaceEdge::NorthEast,
        "bottom-left" => gdk::SurfaceEdge::SouthWest,
        "bottom-right" => gdk::SurfaceEdge::SouthEast,
        _ => return None,
    })
}

/// What the app of the first window is called, by which desktops find its icon. GTK takes it only once.
pub fn name_program(state: &WindowState) {
    thread_local! {
        static IS_NAMED: Cell<bool> = const { Cell::new(false) };
    }
    if let Some(id) = &state.app_id
        && !IS_NAMED.replace(true)
    {
        glib::set_prgname(Some(id.as_str()));
    }
}

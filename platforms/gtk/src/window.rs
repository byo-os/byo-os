//! Windows of Adwaita, one for each of the engine

use std::cell::Cell;
use std::rc::Rc;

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
    has_menu_button: bool,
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
        // A question in it is like another window in front of it. A menu that opens takes the focus and gives it back at once, which nobody
        // has to know, as a field would forget what is selected.
        let was_focused = Rc::new(Cell::new(false));
        let tell_focus = move |w: &adw::Window| {
            let (w, was_focused) = (w.downgrade(), was_focused.clone());
            // Before the next drawing
            glib::idle_add_local_full(glib::Priority::HIGH_IDLE, move || {
                let Some(w) = w.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                let is_focused = w.is_active() && w.visible_dialog().is_none();
                if was_focused.replace(is_focused) != is_focused {
                    inbox::push(Input::Focus {
                        window: id,
                        is_focused,
                    });
                }
                glib::ControlFlow::Break
            });
        };
        window.connect_is_active_notify(tell_focus.clone());
        window.connect_visible_dialog_notify({
            let content = content.downgrade();
            move |w| {
                tell_focus(w);
                if let Some(content) = content.upgrade() {
                    content.set_behind(w.visible_dialog().is_some());
                }
                glib::idle_add_local_once(widgets::show_rings);
            }
        });
        gtk::prelude::GtkWindowExt::connect_focus_visible_notify(&window, |_| {
            glib::idle_add_local_once(widgets::show_rings);
        });
        window.connect_focus_widget_notify(|_| {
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
            has_menu_button: false,
            header: None,
            hands,
            is_shown: false,
        };
        new.decorate(state);
        // Nothing is laid out before the engine knows a size.
        new.content.tell(state.size[0], state.size[1]);
        new
    }

    /// `parent` is the window that this one is about.
    pub fn set(&mut self, state: &WindowState, parent: Option<&adw::Window>, is_new: bool) {
        let is_same =
            self.decorations == state.decorations && self.has_menu_button == state.has_menu_button;
        if !is_new && !is_same {
            self.decorate(state);
        }
        let window = &self.window;
        window.set_title(Some(&state.title));
        window.set_resizable(state.is_resizable);
        window.set_transient_for(parent);
        window.set_modal(state.is_modal && parent.is_some());
        self.content.set_sizes(state.min, state.size);
        if is_new || state.is_new_size {
            let [width, height] = state.size.map(|v| (v.ceil() as i32).max(1));
            if window.is_mapped() && self.content.width() > 0 {
                fit(window, &self.content, [width, height]);
            } else {
                let bar = self.header.as_ref();
                let bar = bar.map_or(0, |h| h.measure(gtk::Orientation::Vertical, -1).1);
                window.set_default_size(width, height + bar);
                self.fit_once_shown([width, height]);
            }
        }
    }

    /// Only then it is known what is around the content.
    fn fit_once_shown(&self, size: [i32; 2]) {
        let known = Rc::new(Cell::new(None));
        let own = known.clone();
        let content = self.content.downgrade();
        let handler = self.window.connect_map(move |window| {
            if let Some(handler) = own.take() {
                window.disconnect(handler);
            }
            let (window, content) = (window.downgrade(), content.clone());
            glib::idle_add_local_once(move || {
                if let (Some(window), Some(content)) = (window.upgrade(), content.upgrade())
                    && content.width() > 0
                    && !(window.is_maximized() || window.is_fullscreen())
                {
                    fit(&window, &content, size);
                }
            });
        });
        known.set(Some(handler));
    }

    fn decorate(&mut self, state: &WindowState) {
        let decorations = state.decorations.clone();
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
                let side = |pack: gtk::PackType, align: gtk::Align| {
                    let all = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                    all.set_halign(align);
                    all.set_valign(gtk::Align::Start);
                    all.add_css_class("byo-window-buttons");
                    let buttons = gtk::WindowControls::new(pack);
                    all.append(&buttons);
                    view.add_overlay(&all);
                    (all, buttons)
                };
                let id = self.content.id();
                let (left, left_buttons) = side(gtk::PackType::Start, gtk::Align::Start);
                let (right, right_buttons) = side(gtk::PackType::End, gtk::Align::End);
                if state.has_menu_button {
                    right.prepend(&menu_button(&self.content));
                }
                self.window.set_content(Some(&view));
                tell_covered(id, &left, &right);
                // People can choose which buttons there are, and where.
                // In languages from right to left, they change sides.
                for buttons in [left_buttons, right_buttons] {
                    let (left, right) = (left.downgrade(), right.downgrade());
                    let tell = move || {
                        if let (Some(left), Some(right)) = (left.upgrade(), right.upgrade()) {
                            tell_covered(id, &left, &right);
                        }
                    };
                    let also = tell.clone();
                    buttons.connect_empty_notify(move |_| also());
                    buttons.connect_direction_changed(move |_, _| tell());
                }
            }
            _ => {
                let view = adw::ToolbarView::new();
                let header = adw::HeaderBar::new();
                if state.has_menu_button {
                    header.pack_end(&menu_button(&self.content));
                }
                view.add_top_bar(&header);
                view.set_content(Some(&self.content));
                self.window.set_content(Some(&view));
                self.header = Some(header);
            }
        }
        self.window
            .set_decorated(decorations.as_deref() != Some("none"));
        self.decorations = decorations;
        self.has_menu_button = state.has_menu_button;
    }

    /// Shows it once something is in it.
    pub fn show(&mut self) {
        if self.is_shown || self.content.root().is_none_or(|r| !r.has_children()) {
            return;
        }
        self.is_shown = true;
        self.window.present();
    }

    /// Whether a toolbar is next to its buttons. Both are faint then while another window is in use, as title bars are.
    pub fn set_has_header(&self, has_header: bool) {
        match has_header {
            true => self.window.add_css_class("byo-has-header"),
            false => self.window.remove_css_class("byo-has-header"),
        }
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

    /// Something else gets what the pointer does now.
    pub fn let_go(&self) {
        self.hands.let_go();
    }

    /// A question is about to come in front of it, and takes the pointer and the keyboard. libadwaita only puts it into the window if
    /// that can have another size. Otherwise, it is a window of its own.
    pub fn go_behind(&self) {
        self.let_go();
        if self.window.is_resizable() {
            self.content.set_behind(true);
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

/// The button with the menus of the app, as in other programs of GNOME. What opens there comes from the engine, see `menus.rs`.
fn menu_button(content: &Content) -> gtk::Button {
    let button = gtk::Button::from_icon_name("open-menu-symbolic");
    button.add_css_class("flat");
    button.set_valign(gtk::Align::Center);
    button.update_property(&[gtk::accessible::Property::Label("Main Menu")]);
    button.set_has_tooltip(true);
    button.connect_query_tooltip(|_, _, _, _, tooltip| {
        tooltip.set_text(Some("Main Menu"));
        // It would cover the menu.
        !crate::menus::is_open()
    });
    let content = content.downgrade();
    button.connect_clicked(move |button| {
        let Some(content) = content.upgrade() else {
            return;
        };
        if let Some(at) = button.compute_bounds(&content) {
            inbox::push(Input::Menu {
                window: content.id(),
                at: [at.x(), at.y(), at.width(), at.height()],
            });
        }
    });
    button
}

/// How much of the top the buttons of an `overlay` need, with the space around them
fn tell_covered(window: NodeId, start: &gtk::Box, end: &gtk::Box) {
    let is_rtl = start.direction() == gtk::TextDirection::Rtl;
    let (left, right) = if is_rtl { (end, start) } else { (start, end) };
    let size = |buttons: &gtk::Box| {
        let children = buttons.observe_children();
        let mut all = children.into_iter().flatten();
        let is_empty = |child: glib::Object| {
            let controls = child.downcast::<gtk::WindowControls>();
            controls.is_ok_and(|controls| controls.is_empty())
        };
        if all.all(is_empty) {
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

/// Title bars aren't all there is around the content: without a window manager, there is a border, too. So this asks for what is
/// missing now.
fn fit(window: &adw::Window, content: &Content, [width, height]: [i32; 2]) {
    let (old_width, old_height) = window.default_size();
    window.set_default_size(
        old_width + width - content.width(),
        old_height + height - content.height(),
    );
}

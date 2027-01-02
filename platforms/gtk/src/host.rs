//! Between the engine and GTK: it brings what people do to the one, and what has changed to the other.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use adw::prelude::*;
use byo_compositor::engine::{Dialog, Element, Engine, Frame, Look, NodeId, Options};
use gtk::glib;

use crate::dialogs::Dialogs;
use crate::element::ByoElement;
use crate::menus::Menus;
use crate::shot::Shot;
use crate::window::{self, Window};
use crate::{inbox, resources, surroundings, widgets};

/// As long as a picture is shown. It counts for windows that GTK doesn't draw at the moment.
const FRAME: Duration = Duration::from_millis(16);

pub struct Host {
    engine: Engine,
    windows: HashMap<NodeId, Window>,
    /// The first window, and those after it
    order: Vec<NodeId>,
    elements: HashMap<NodeId, ByoElement>,
    menus: Menus,
    dialogs: Dialogs,
    cursor: Option<String>,
    pub shot: Option<Shot>,
    end: glib::MainLoop,
}

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
    /// When the engine wants to be updated again
    static NEXT: Cell<Option<glib::SourceId>> = const { Cell::new(None) };
    static TICK: Cell<Option<gtk::TickCallbackId>> = const { Cell::new(None) };
}

pub fn with(f: impl FnOnce(&mut Host)) {
    HOST.with_borrow_mut(|host| {
        if let Some(host) = host {
            f(host);
        }
    });
}

pub fn update() {
    with(Host::update);
}

/// The engine calls it from any thread, and often. Once is enough until it was updated.
fn wake() {
    static IS_WOKEN: AtomicBool = AtomicBool::new(false);
    if !IS_WOKEN.swap(true, Ordering::AcqRel) {
        glib::idle_add_full(glib::Priority::DEFAULT, || {
            IS_WOKEN.store(false, Ordering::Release);
            update();
            glib::ControlFlow::Break
        });
    }
}

pub fn run() {
    let engine = Engine::new(Options {
        input: Box::new(io::stdin()),
        // Rust's own one writes each line by itself.
        output: Box::new(io::BufWriter::new(io::stdout())),
        wake: Box::new(wake),
        types: widgets::TYPES.map(str::to_owned).to_vec(),
        widgets: Box::new(widgets::Sizes),
        font: widgets::system_font(),
        assets: None,
    });
    let end = glib::MainLoop::new(None, false);
    let host = Host {
        engine,
        windows: HashMap::new(),
        order: Vec::new(),
        elements: HashMap::new(),
        menus: Menus::default(),
        dialogs: Dialogs::default(),
        cursor: None,
        shot: Shot::wanted(),
        end: end.clone(),
    };
    HOST.set(Some(host));
    surroundings::watch();
    inbox::schedule();
    end.run();
    // The windows go before GTK does.
    drop(HOST.take());
}

impl Host {
    fn update(&mut self) {
        for input in inbox::take() {
            self.engine.input(input);
        }
        let frame = self.engine.update();
        if self.engine.is_over() {
            self.end.quit();
            return;
        }
        let is_moving = frame.is_moving;
        if !frame.is_empty() {
            self.apply(frame);
            let has_content = self.order.iter().any(|id| self.windows[id].is_shown());
            if let Some(shot) = self.shot.as_mut().filter(|_| has_content) {
                shot.changed();
            }
        }
        self.wait(is_moving);
    }

    /// Until it has to be updated again, if nothing else happens
    fn wait(&self, is_moving: bool) {
        if let Some(old) = NEXT.take() {
            old.remove();
        }
        if let Some(old) = TICK.take() {
            old.remove();
        }
        let mut next = self
            .engine
            .next()
            .map(|at| at.saturating_duration_since(Instant::now()));
        if is_moving {
            let shown = self.windows.values().find(|w| w.content.is_mapped());
            if let Some(shown) = shown {
                let id = shown.content.add_tick_callback(|_, _| {
                    TICK.take();
                    update();
                    glib::ControlFlow::Break
                });
                TICK.set(Some(id));
            }
            // One that is covered gets no ticks, but it has to go on, although not as often.
            let soon = if shown.is_some() { FRAME * 10 } else { FRAME };
            next = Some(next.map_or(soon, |n| n.min(soon)));
        }
        let timeout = next.map(|time| {
            glib::timeout_add_local_once(time, || {
                NEXT.take();
                update();
            })
        });
        NEXT.set(timeout);
    }

    fn apply(&mut self, frame: Frame) {
        for (id, font) in frame.fonts {
            resources::FONTS.with_borrow_mut(|fonts| fonts.add(id, font));
        }
        for (id, picture) in &frame.images {
            resources::add_image(*id, picture);
        }
        if let Some(is_dark) = frame.is_dark {
            surroundings::set_dark(is_dark);
        }
        if let Some(is_rtl) = frame.is_rtl {
            gtk::Widget::set_default_direction(match is_rtl {
                true => gtk::TextDirection::Rtl,
                false => gtk::TextDirection::Ltr,
            });
        }
        let mut new = Vec::new();
        for state in &frame.windows {
            if !self.windows.contains_key(&state.id) {
                window::name_program(state);
                let window = Window::new(state);
                window.content.set_cursor_from_name(self.cursor.as_deref());
                self.windows.insert(state.id, window);
                self.order.push(state.id);
                new.push(state.id);
            }
        }
        for state in &frame.windows {
            let parent = state.parent.and_then(|id| self.windows.get(&id));
            let parent = parent.map(|w| w.window.clone());
            if let Some(window) = self.windows.get_mut(&state.id) {
                window.set(state, parent.as_ref(), new.contains(&state.id));
            }
        }
        self.change(frame.changed);
        for id in &frame.removed {
            if let Some(element) = self.elements.remove(id)
                && element.parent().is_some()
            {
                element.unparent();
            }
        }
        for (id, window) in &mut self.windows {
            if let Some(root) = self.elements.get(id) {
                window.content.set_root(root);
                window.show();
            }
        }
        if let Some(typing) = &frame.typing {
            let field = typing.node.and_then(|id| self.elements.get(&id));
            for window in self.windows.values() {
                window.content.set_typing(typing, field);
            }
        }
        for key in &frame.keys {
            if !(key.ctrl || key.alt || key.meta) {
                widgets::key(&key.key);
            }
        }
        let headers = widgets::settle();
        for window in self.windows.values() {
            window.set_has_header(headers.contains(&window.content));
        }
        widgets::tidy();
        self.menus.remove(&frame.menus_gone);
        for menu in frame.menus.iter().filter(|m| !m.is_bar) {
            if let Some(window) = self.windows.get(&menu.window) {
                self.menus.show(menu, window);
            }
        }
        self.dialogs.remove(&frame.dialogs_gone);
        for dialog in &frame.dialogs {
            let window = self.window_of(dialog);
            let window = window.and_then(|id| self.windows.get(&id));
            self.dialogs.show(dialog, window);
        }
        widgets::show_rings();
        for id in frame.unused {
            resources::remove_image(id);
        }
        for id in &frame.closed {
            self.order.retain(|o| o != id);
            self.dialogs.leave(*id);
            if let Some(window) = self.windows.remove(id) {
                window.window.destroy();
            }
        }
        for (id, ask) in frame.asked {
            if let Some(window) = self.windows.get(&id) {
                window.ask(ask);
            }
        }
        if let Some(cursor) = frame.cursor {
            for window in self.windows.values() {
                window.content.set_cursor_from_name(Some(&cursor));
            }
            self.cursor = Some(cursor);
        }
    }

    /// The window that a dialog is in front of: its own one, or that which people work in if it only says that there is one
    fn window_of(&self, dialog: &Dialog) -> Option<NodeId> {
        let is_shown = |id: &NodeId| self.windows.get(id).is_some_and(Window::is_shown);
        if let Some(own) = dialog.window.filter(is_shown) {
            return Some(own);
        }
        dialog.props.get("parent")?;
        let all = || self.order.iter().copied().filter(is_shown);
        let active = all().find(|id| self.windows[id].window.is_active());
        active.or_else(|| all().next())
    }

    fn change(&mut self, changed: Vec<Element>) {
        // All have to be there before they can be put into each other.
        let mut inside = Vec::new();
        for element in changed {
            let id = element.id;
            let widget = self
                .elements
                .entry(id)
                .or_insert_with(|| ByoElement::new(&element))
                .clone();
            let native = match &element.look {
                Look::Widget(native) => widgets::show(id, native),
                _ => None,
            };
            if let Some(native) = &native {
                native
                    .widget
                    .set_can_target(native.takes_pointers() && !element.is_inert);
            }
            inside.push((widget.clone(), element.children.clone()));
            widgets::note(id, &widget, &element.look);
            widget.set(element);
            widget.set_native(native);
        }
        for (widget, children) in inside {
            let children: Vec<ByoElement> = children
                .iter()
                .filter_map(|id| self.elements.get(id).cloned())
                .collect();
            widget.arrange(&children);
        }
    }

    pub fn take_shot(&mut self) {
        let mut all = self.order.iter().filter_map(|id| self.windows.get(id));
        let first = all.find(|w| w.is_shown());
        if let Some(shot) = self.shot.take()
            && let Some(window) = first
            && shot.take(&window.content)
        {
            self.end.quit();
        }
    }
}

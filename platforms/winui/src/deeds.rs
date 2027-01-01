//! What the host does with windows: opens, changes and closes them, and gives them their look and the focus

use std::collections::HashMap;
use std::time::Duration;

use byo_compositor::engine::{NodeId, WindowAsk, WindowState};
use byo_host_win32::scene::{Scene, is_dark};
use byo_host_win32::theme::wide;
use byo_host_win32::window as win32;
use byo_winui_bindings::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows_core::{PCWSTR, Result};

use crate::cursor;
use crate::host::{Happened, Host};
use crate::look::WINDOW;
use crate::window::Window;
use crate::xaml::{OrSay, Xaml};

/// A window without content comes after this time anyway.
pub const PATIENCE: Duration = Duration::from_millis(500);

/// Something to do with a window, while only that is borrowed
pub enum Deed {
    Put(WindowState),
    Close(NodeId),
    Ask(NodeId, WindowAsk),
    Cursor(String),
}

impl Host {
    fn show_cursor(&self, name: &str) {
        name.clone_into(&mut self.cursor.borrow_mut());
        for window in self.windows.borrow().values() {
            cursor::show(&window.view.root, name).or_say("change the pointer");
        }
    }

    pub fn handle(&self, id: NodeId) -> Option<HWND> {
        let windows = self.windows.try_borrow().ok()?;
        windows.get(&id).map(|window| window.handle)
    }

    pub fn perform(&self, deed: Deed) {
        match deed {
            Deed::Put(state) => {
                let id = state.id;
                let owner = state.parent.and_then(|id| self.handle(id));
                let is_known = self.windows.borrow().contains_key(&id);
                if is_known {
                    if let Some(window) = self.windows.borrow_mut().get_mut(&id) {
                        window.change(state, owner);
                    }
                } else {
                    self.make(state, owner);
                }
                self.fresh.borrow_mut().windows.insert(id);
                self.sized(id);
                self.enable();
            }
            Deed::Close(id) => self.close(id),
            Deed::Ask(id, ask) => self.ask(id, ask),
            Deed::Cursor(name) => self.show_cursor(&name),
        }
    }

    fn make(&self, state: WindowState, owner: Option<HWND>) {
        let id = state.id;
        if let Some(app) = state.app_id.as_deref()
            && !self.has_app_id.replace(true)
        {
            let app = wide(app);
            // SAFETY: the text lives as long as the call.
            let done = unsafe { SetCurrentProcessExplicitAppUserModelID(PCWSTR(app.as_ptr())) };
            done.or_say("tell Windows which app this is");
        }
        let Some(window) = Window::new(state, owner).or_say("open a window") else {
            return;
        };
        cursor::show(&window.view.root, &self.cursor.borrow()).or_say("change the pointer");
        let known = self.peers.opened(id, &window.holder.grid);
        known.or_say("tell screen readers about a window");
        self.windows.borrow_mut().insert(id, window);
        self.place_bench();
    }

    /// Put the controls that are only measured into a window, if they are in none.
    fn place_bench(&self) {
        if self.bench_in.get().is_some() {
            return;
        }
        let windows = self.windows.borrow();
        // Dialogs don't stay for long.
        let best = windows.iter().min_by_key(|(_, w)| w.state.parent.is_some());
        if let Some((id, window)) = best {
            let done = self.bench.put_into(&window.view.root);
            if done.or_say("measure controls in a window").is_some() {
                self.bench_in.set(Some(*id));
            }
        }
    }

    fn close(&self, id: NodeId) {
        let Some(window) = self.windows.borrow_mut().remove(&id) else {
            return;
        };
        if self.bench_in.get() == Some(id) {
            let left = self.bench.leave(&window.view.root);
            left.or_say("take controls out of a window");
            self.bench_in.set(None);
            self.place_bench();
        }
        if self.active.get() == Some(id) {
            self.active.set(None);
        }
        self.close_menus_of(id);
        let window = self.dialogs.window_closes(id, window);
        // First, so that Windows goes back to the owner, not to another program.
        self.enable();
        if let Some(window) = window {
            window.close();
        }
        self.peers.closed(id);
    }

    /// Windows that wait for a dialog take no input. For a dialog of Windows, that does this by itself.
    pub fn enable(&self) {
        let owners = self.dialogs.owners();
        let all: Vec<(HWND, bool)> = {
            let windows = self.windows.borrow();
            let blocked = win32::blocked(windows.values().map(|w| &w.state));
            windows
                .iter()
                .filter(|(id, _)| !owners.contains(id))
                .map(|(id, w)| (w.handle, !blocked.contains(id)))
                .collect()
        };
        for (handle, is_enabled) in all {
            // SAFETY: only a call
            let _ = unsafe { EnableWindow(handle, is_enabled) };
        }
    }

    fn ask(&self, id: NodeId, ask: WindowAsk) {
        let Some(handle) = self.handle(id) else {
            return;
        };
        match ask {
            WindowAsk::Move | WindowAsk::Resize(_) => {
                // Windows has the pointer from now on, and doesn't say when it is released.
                self.leave_pointers(id);
                win32::ask(handle, ask);
            }
            WindowAsk::Fullscreen | WindowAsk::Restore => {
                let is_on = ask == WindowAsk::Fullscreen;
                let was_on = {
                    let windows = self.windows.borrow();
                    let window = windows.get(&id);
                    let was_on = window.is_some_and(|w| w.now().is_fullscreen);
                    if let Some(window) = window.filter(|_| was_on != is_on && (is_on || was_on)) {
                        window.fill_screen(is_on);
                    }
                    was_on
                };
                if !is_on && !was_on {
                    win32::ask(handle, ask);
                }
            }
            ask => win32::ask(handle, ask),
        }
        self.sized(id);
    }

    /// What needs the content to be there first: title bars, showing new windows, and the focus
    pub fn finish(&self) {
        let scene = self.scene.borrow();
        let mut windows = self.windows.borrow_mut();
        for (id, window) in windows.iter_mut() {
            let color = scene.color_of(*id);
            let is_dark = self
                .is_dark
                .get()
                .unwrap_or_else(|| color.is_some_and(is_dark));
            let color = match color {
                Some([r, g, b, _]) => [r, g, b].map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8),
                None => WINDOW[usize::from(is_dark)],
            };
            let look = (is_dark, color);
            if window.look != Some(look) {
                window.look = Some(look);
                window.set_look(is_dark, color);
            }
            // Laid out for the size that it has
            let is_ready = scene.get(*id).is_some_and(|root| {
                !root.children.is_empty() && (root.rect[2] - window.logical()[0]).abs() < 1.5
            });
            if !window.is_shown && (is_ready || window.made.elapsed() >= PATIENCE) {
                window.show();
                if let Some(shot) = self.shot.borrow_mut().as_mut() {
                    shot.changed();
                }
                self.happened(Happened::Sized(*id));
            }
            if window.is_shown {
                self.inputs.borrow_mut().extend(window.cover());
            }
        }
        self.focus(&scene, &windows);
    }

    /// XAML sends keys to what has the focus there, and draws the line around it.
    fn focus(&self, scene: &Scene, windows: &HashMap<NodeId, Window>) {
        // That of a menu or dialog that is open must stay there.
        let is_ours = |id: &NodeId| !self.has_menu() && !self.dialogs.covers(*id);
        let Some(active) = self.active.get().filter(is_ours) else {
            return;
        };
        let Some(window) = windows.get(&active) else {
            return;
        };
        // It can’t ask XAML before that is ready with the window.
        if window.holder.has_open_menu().unwrap_or(false) {
            return;
        }
        let gives_text = self.writing.is_wanted_in(scene, active);
        let wanted = scene
            .focused()
            .filter(|id| scene.window_of(*id) == Some(active));
        // While something takes text, that is what Windows gives it to.
        let native = wanted.filter(|_| !gives_text);
        let native = native.and_then(|id| window.view.native(id));
        let give = |element: Result<UIElement>, state: FocusState| {
            let ui = element?.ui()?;
            // XAML also takes it away by itself, such as from what isn't there any more.
            Ok::<bool, windows_core::Error>(
                ui.FocusState()? != FocusState::Unfocused || ui.Focus(state)?,
            )
        };
        let state = match self.uses_keys.get() {
            true => FocusState::Keyboard,
            false => FocusState::Programmatic,
        };
        let done = native
            .and_then(|native| give(native.focused(), state).or_say("give a control the focus"));
        if done != Some(true) {
            // One that isn't in the window yet can't have it. The next step tries again, and until then, the window has it.
            let root = match gives_text {
                true => window.holder.writer.element(),
                false => window.view.root.element(),
            };
            give(root, FocusState::Programmatic).or_say("give a window the focus");
        }
    }
}

//! Brings the engine and Windows together: takes what the engine says, does it, and draws what has changed.
//!
//! Windows calls us back in the middle of many calls. So whatever makes or changes windows is put on a list first (`Deed`),
//! and done while nothing is borrowed.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use byo_compositor::engine::{
    Engine, Frame as News, Input, KeyLeft, Look, NodeId, Options, Typing, WindowAsk, WindowState,
};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, InvalidateRect};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result};

use crate::dialogs::{self, Dialogs};
use crate::draw::{Native, Painter, WHITE};
use crate::gpu::{Gpu, Shown};
use crate::hint::Hint;
use crate::input::Pointers;
use crate::menus::Menus;
use crate::scene::{Scene, is_dark};
use crate::shot::Shot;
use crate::text::Fonts;
use crate::theme::{Theme, font_family, system, wide};
use crate::widgets::{Around, Said, Sizes, Widgets};
use crate::window::{self, Shape, Told, Window};
use crate::{access, ime, messages, surroundings, widgets};

/// The engine has something to say.
pub const WAKE: u32 = WM_APP;

/// The timer of the window that nobody sees
const TIMER: usize = 1;

/// A window without content comes after this time anyway.
const PATIENCE: Duration = Duration::from_millis(500);

// It is there until the program ends. Giving back what Direct3D has can wait forever by then, as its threads are gone, and Windows takes it
// back anyway.
thread_local! {
    static HOST: OnceCell<&'static Host> = const { OnceCell::new() };
}

/// The host, once there is one
pub fn host() -> Option<&'static Host> {
    // While the program ends, windows still get messages.
    HOST.try_with(|host| host.get().copied()).ok().flatten()
}

pub struct Host {
    engine: RefCell<Engine>,
    pub state: RefCell<State>,
    inputs: RefCell<Vec<Input>>,
    /// The window that only gets messages
    pub hub: HWND,
    is_stepping: Cell<bool>,
    /// Whether the engine has to go on after the step that there is now
    is_missed: Cell<bool>,
    is_over: Cell<bool>,
    is_moving: Cell<bool>,
    /// Someone moves a window or has a menu open, so Windows has its own loop.
    pub is_modal: Cell<bool>,
    /// When the timer comes
    planned: Cell<Option<Instant>>,
    /// The `select` whose menu is open
    pub menu: Cell<Option<NodeId>>,
    /// Those that the engine has, and the bars of windows
    pub menus: Menus,
    pub dialogs: Dialogs,
    /// An input method has unfinished text.
    pub is_composing: Cell<bool>,
    /// Keys that the engine had no use for
    keys: RefCell<Vec<KeyLeft>>,
    /// Each `select` that has to open. They wait until the engine is done, as an open menu keeps everything else waiting.
    selects: RefCell<Vec<NodeId>>,
    /// A `WAKE` is on its way.
    is_woken: Arc<AtomicBool>,
}

/// All that the host knows, apart from the engine
pub struct State {
    pub scene: Scene,
    pub windows: HashMap<NodeId, Window>,
    pub widgets: Widgets,
    pub theme: Rc<Theme>,
    pub pointers: Pointers,
    pub hint: Hint,
    pub gpu: Gpu,
    pub fonts: Fonts,
    pub cursor: String,
    /// What takes text now
    pub typing: Typing,
    dirty: HashSet<NodeId>,
    is_dark: Option<bool>,
    pub told: access::Told,
    has_app_id: bool,
    shot: Option<Shot>,
}

/// Something to do with a window, while nothing is borrowed
enum Deed {
    Make(WindowState),
    Change {
        before: WindowState,
        now: WindowState,
    },
    Close(NodeId),
    Ask(NodeId, WindowAsk),
    Cursor,
    /// Something else takes text. `was_wanted`: input methods were on before.
    Typing {
        was_wanted: bool,
    },
    /// Screen readers have to hear that these are different.
    Tell(Vec<NodeId>),
    Say(Said),
}

pub fn run() -> Result<()> {
    // SAFETY: this is the thread that has all windows.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    messages::register()?;
    let hub = messages::hub()?;
    let is_woken = Arc::new(AtomicBool::new(false));
    let wake = {
        let is_woken = is_woken.clone();
        // A handle isn't `Send`, but posting to it from other threads is fine.
        let hub = hub.0 as isize;
        move || {
            if !is_woken.swap(true, Ordering::AcqRel) {
                let hub = Some(HWND(hub as _));
                // SAFETY: only a call
                let _ = unsafe { PostMessageW(hub, WAKE, WPARAM(0), LPARAM(0)) };
            }
        }
    };
    let theme = Rc::new(Theme::default());
    let mut types = vec!["window".to_owned()];
    types.extend(widgets::types(&theme));
    types.extend(["menu", "menu-bar"].map(str::to_owned));
    types.extend(dialogs::types());
    let mut engine = Engine::new(Options {
        input: Box::new(std::io::stdin()),
        output: Box::new(std::io::stdout()),
        wake: Box::new(wake),
        types,
        widgets: Box::new(Sizes {
            theme: theme.clone(),
        }),
        font: font_family(),
        assets: None,
    });
    engine.input(surroundings::read());
    let state = State {
        scene: Scene::default(),
        windows: HashMap::new(),
        widgets: Widgets::default(),
        theme,
        pointers: Pointers::default(),
        hint: Hint::default(),
        gpu: Gpu::new()?,
        fonts: Fonts::new()?,
        cursor: "default".to_owned(),
        typing: Typing::default(),
        dirty: HashSet::new(),
        is_dark: None,
        told: access::Told::default(),
        has_app_id: false,
        shot: Shot::wanted(),
    };
    let host: &Host = Box::leak(Box::new(Host {
        engine: RefCell::new(engine),
        state: RefCell::new(state),
        inputs: RefCell::default(),
        hub,
        is_stepping: Cell::new(false),
        is_missed: Cell::new(false),
        is_over: Cell::new(false),
        is_moving: Cell::new(false),
        is_modal: Cell::new(false),
        planned: Cell::new(None),
        menu: Cell::new(None),
        is_composing: Cell::new(false),
        keys: RefCell::default(),
        menus: Menus::default(),
        dialogs: Dialogs::default(),
        selects: RefCell::default(),
        is_woken,
    }));
    HOST.with(|cell| {
        let _ = cell.set(host);
    });
    host.step();
    host.turn();
    Ok(())
}

impl Host {
    /// Go on until the orchestrator is gone.
    fn turn(&self) {
        let mut message = MSG::default();
        loop {
            // SAFETY: the structure is ours.
            unsafe {
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    if message.message == WM_QUIT {
                        return;
                    }
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
            if self.is_over.get() {
                return;
            }
            if self.is_moving.get() {
                let is_paced = self.step();
                pace(is_paced);
            } else if self.has_moving_widgets() {
                let is_paced = self.paint(true);
                pace(is_paced);
                self.plan();
            } else {
                // SAFETY: only a call
                let _ = unsafe { WaitMessage() };
            }
        }
    }

    fn has_moving_widgets(&self) -> bool {
        self.state.borrow().widgets.is_moving()
    }

    /// Input for the engine, which it gets soon
    pub fn input(&self, input: Input) {
        self.inputs.borrow_mut().push(input);
        self.soon();
    }

    /// Have the engine go on after what Windows is doing now.
    pub fn soon(&self) {
        if !self.is_woken.swap(true, Ordering::AcqRel) {
            // SAFETY: only a call
            let _ = unsafe { PostMessageW(Some(self.hub), WAKE, WPARAM(0), LPARAM(0)) };
        }
    }

    pub fn woken(&self) {
        self.is_woken.store(false, Ordering::Release);
        self.step();
    }

    /// Let the engine go on, and show what is different. Says whether that has waited for the display.
    pub fn step(&self) -> bool {
        if self.is_stepping.replace(true) {
            // We are in the middle of one, such as while a menu is open. What the orchestrator has said waits for its end.
            self.is_missed.set(true);
            return false;
        }
        let mut is_paced = false;
        // A window that gets its size makes for another round, but not for endless ones.
        for _ in 0..4 {
            let inputs = std::mem::take(&mut *self.inputs.borrow_mut());
            let (mut news, is_over) = {
                let mut engine = self.engine.borrow_mut();
                for input in inputs {
                    engine.input(input);
                }
                (engine.update(), engine.is_over())
            };
            if is_over {
                // A menu that is open has a loop of its own, which may keep the message for itself.
                self.is_over.set(true);
                crate::menus::end_menu();
                // SAFETY: only a call
                unsafe { PostQuitMessage(0) };
                break;
            }
            self.is_moving.set(news.is_moving);
            self.keys.borrow_mut().append(&mut news.keys);
            let is_dark = news.is_dark;
            if let Some(is_rtl) = news.is_rtl {
                self.menus.is_rtl.set(is_rtl);
            }
            let (menus, gone) = (
                std::mem::take(&mut news.menus),
                std::mem::take(&mut news.menus_gone),
            );
            let (dialogs, closed) = (
                std::mem::take(&mut news.dialogs),
                std::mem::take(&mut news.dialogs_gone),
            );
            // Before the windows, as their frames depend on whether they have a menu bar.
            let bars = self.take_menus(menus, gone);
            let deeds = self.state.borrow_mut().take(news);
            for deed in deeds {
                self.perform(deed);
            }
            self.show_menus(bars, is_dark);
            self.take_dialogs(dialogs, closed);
            is_paced = self.paint(self.is_moving.get());
            self.finish();
            if self.inputs.borrow().is_empty() {
                break;
            }
        }
        self.is_stepping.set(false);
        if self.is_missed.take() || !self.inputs.borrow().is_empty() {
            self.soon();
        }
        self.plan();
        self.use_rest();
        is_paced
    }

    /// Do what may take long, now that the engine can go on during that.
    fn use_rest(&self) {
        let keys = std::mem::take(&mut *self.keys.borrow_mut());
        for key in &keys {
            self.key_left(key);
        }
        let selects = std::mem::take(&mut *self.selects.borrow_mut());
        if !self.has_open_menu()
            && let Some(node) = selects.last()
        {
            messages::menu(self, *node);
        }
    }

    fn perform(&self, deed: Deed) {
        match deed {
            Deed::Make(state) => self.make(state),
            Deed::Change { before, now } => self.change(&before, &now),
            Deed::Close(id) => {
                let window = self.state.borrow_mut().windows.remove(&id);
                if let Some(window) = window {
                    // First, so that Windows goes back to the owner, not to another program.
                    self.enable();
                    if self.menus.window_closes(id, window.bar) {
                        self.is_modal.set(false);
                    }
                    // SAFETY: only calls
                    unsafe {
                        if self.dialogs.window_closes(id, window.handle) {
                            let _ = ShowWindow(window.handle, SW_HIDE);
                        } else {
                            let _ = DestroyWindow(window.handle);
                        }
                    }
                }
            }
            Deed::Ask(id, WindowAsk::Fullscreen) => self.fill_screen(id, true),
            Deed::Ask(id, ask) => {
                if ask == WindowAsk::Restore && self.is_fullscreen(id) {
                    self.fill_screen(id, false);
                } else if let Some(handle) = self.handle(id) {
                    window::ask(handle, ask);
                }
            }
            Deed::Cursor => messages::show_cursor(),
            Deed::Typing { was_wanted } => self.typing_changed(was_wanted),
            Deed::Tell(changed) => access::changed(self, &changed),
            Deed::Say(said) => self.say(vec![said]),
        }
    }

    pub fn handle(&self, id: NodeId) -> Option<HWND> {
        self.state.borrow().windows.get(&id).map(|w| w.handle)
    }

    fn is_fullscreen(&self, id: NodeId) -> bool {
        let state = self.state.borrow();
        state.windows.get(&id).is_some_and(|w| w.before.is_some())
    }

    fn fill_screen(&self, id: NodeId, is_on: bool) {
        let Some(handle) = self.handle(id) else {
            return;
        };
        if is_on == self.is_fullscreen(id) {
            return;
        }
        let new = if is_on {
            window::fill_screen(handle)
        } else {
            None
        };
        // It has to be known first, as Windows asks for the frame at once.
        let before = {
            let mut state = self.state.borrow_mut();
            let window = state.windows.get_mut(&id);
            window.and_then(|w| std::mem::replace(&mut w.before, new))
        };
        match (is_on, new, before) {
            (true, Some((_, style)), _) => {
                window::cover_screen(handle, style);
                self.put_bar(id);
            }
            (false, _, Some(before)) => {
                // First, so that there is space for it in the size that comes back.
                self.put_bar(id);
                window::leave_screen(handle, &before);
            }
            _ => {}
        }
        self.sized(id);
    }

    /// Give a window its menu bar, or take it away. Says whether it has one now.
    fn put_bar(&self, id: NodeId) -> bool {
        let bar = self.menus.bar(id);
        let (handle, bar, before) = {
            let mut state = self.state.borrow_mut();
            let Some(window) = state.windows.get_mut(&id) else {
                return false;
            };
            let has_place = window.frame == window::Frame::System && window.before.is_none();
            let bar = bar.filter(|_| has_place);
            // It has to be known first, as Windows asks for the sizes at once.
            (window.handle, bar, std::mem::replace(&mut window.bar, bar))
        };
        if bar != before {
            window::set_bar(handle, bar);
        }
        bar.is_some()
    }

    /// A window has other menus now, and maybe none, or the first ones.
    pub fn fit_bar(&self, id: NodeId) {
        let known = {
            let state = self.state.borrow();
            state.windows.get(&id).map(|w| w.state.clone())
        };
        if let Some(mut state) = known {
            // The size that the app wanted once doesn't count any more.
            state.is_new_size = false;
            self.change(&state, &state);
        }
    }

    fn make(&self, said: WindowState) {
        let id = said.id;
        if let Some(app) = said.app_id.as_deref()
            && !std::mem::replace(&mut self.state.borrow_mut().has_app_id, true)
        {
            let app = wide(app);
            // SAFETY: the text lives as long as the call.
            let _ = unsafe { SetCurrentProcessExplicitAppUserModelID(PCWSTR(app.as_ptr())) };
        }
        let owner = said.parent.and_then(|id| self.handle(id));
        let handle = match window::make(&said, owner) {
            Ok(handle) => handle,
            Err(e) => {
                eprintln!("Windows can’t open a window: {e}");
                return;
            }
        };
        let size = said.size;
        let new = Window {
            handle,
            frame: window::Frame::of(&said, self.menus.bar(id).is_some()),
            bar: None,
            state: said,
            size: [0; 2],
            scale: window::scale_of(handle),
            surface: None,
            drawn: [0; 2],
            is_shown: false,
            made: Instant::now(),
            before: None,
            told: Told::default(),
            covered: [0.0; 2],
            title: None,
        };
        let shape = new.shape();
        let has_ime = {
            let mut state = self.state.borrow_mut();
            state.windows.insert(id, new);
            ime::is_wanted(&state.typing)
        };
        ime::allow(handle, has_ime);
        let shape = Shape {
            has_bar: self.put_bar(id),
            ..shape
        };
        window::set_frame(shape);
        window::set_size(shape, size, owner);
        self.sized(id);
        self.enable();
    }

    fn change(&self, before: &WindowState, now: &WindowState) {
        let has_bar = self.menus.bar(now.id).is_some();
        let (old, shape, size, is_shown) = {
            let mut state = self.state.borrow_mut();
            let Some(window) = state.windows.get_mut(&now.id) else {
                return;
            };
            let old = window.shape();
            window.frame = window::Frame::of(now, has_bar);
            let size = window.size.map(|v| v as f32 / window.scale);
            (old, window.shape(), size, window.is_shown)
        };
        if before.title != now.title {
            window::set_title(shape.handle, &now.title);
        }
        let has_other_frame = before.decorations != now.decorations || old.frame != shape.frame;
        if before.is_resizable != now.is_resizable
            || before.can_minimize != now.can_minimize
            || before.parent != now.parent
            || before.is_modal != now.is_modal
            || has_other_frame
        {
            let owner = now.parent.and_then(|id| self.handle(id));
            if !shape.is_fullscreen {
                window::set_style(shape.handle, now, owner);
            }
        }
        if has_other_frame {
            // Another frame needs another kind of surface.
            if let Some(window) = self.state.borrow_mut().windows.get_mut(&now.id) {
                window.surface = None;
                window.title = None;
            }
            window::set_frame(shape);
        }
        let shape = Shape {
            has_bar: self.put_bar(now.id),
            ..shape
        };
        if now.is_new_size && !shape.is_fullscreen {
            // Nobody has seen it yet, so it is still put in the middle.
            let owner = now.parent.filter(|_| !is_shown);
            let owner = owner.and_then(|id| self.handle(id));
            window::set_size(shape, now.size, owner);
        } else if shape.has_bar != old.has_bar
            && !shape.is_fullscreen
            && size[0] > 0.0
            && window::is_restored(shape.handle)
        {
            // The window makes space for the bar, not the content.
            window::set_size(shape, size, None);
        }
        self.sized(now.id);
        self.enable();
    }

    /// Windows that wait for a dialog take no input. For a dialog of Windows, that does this by itself.
    pub fn enable(&self) {
        let owners = self.dialogs.owners();
        let all: Vec<(HWND, bool)> = {
            let state = self.state.borrow();
            let blocked = window::blocked(state.windows.values().map(|w| &w.state));
            let windows = state.windows.iter();
            windows
                .filter(|(_, w)| !owners.contains(&w.handle))
                .map(|(id, w)| (w.handle, !blocked.contains(id)))
                .collect()
        };
        for (handle, is_enabled) in all {
            // SAFETY: only a call
            let _ = unsafe { EnableWindow(handle, is_enabled) };
        }
    }

    /// Someone uses a window now, or not any more.
    pub fn focused(&self, id: NodeId, is_focused: bool) {
        if let Ok(mut state) = self.state.try_borrow_mut() {
            state.widgets.focused(id, is_focused);
            // What is selected in it looks different then.
            state.dirty.insert(id);
        }
        self.input(Input::Focus {
            window: id,
            is_focused,
        });
    }

    /// Look how large a window is now, and tell the engine if that is new.
    pub fn sized(&self, id: NodeId) {
        let Ok(mut state) = self.state.try_borrow_mut() else {
            return;
        };
        let Some(window) = state.windows.get_mut(&id) else {
            return;
        };
        let handle = window.handle;
        let mut rect = RECT::default();
        // SAFETY: the structure is ours.
        let (told, is_known) = unsafe {
            let told = Told {
                is_fullscreen: window.before.is_some(),
                is_maximized: IsZoomed(handle).as_bool(),
                is_minimized: IsIconic(handle).as_bool(),
            };
            (told, GetClientRect(handle, &mut rect).is_ok())
        };
        let mut inputs = Vec::new();
        if told != window.told {
            window.told = told;
            inputs.push(Input::State {
                window: id,
                fullscreen: told.is_fullscreen,
                maximized: told.is_maximized,
                minimized: told.is_minimized,
            });
        }
        let size = [rect.right, rect.bottom].map(|v| v.max(1) as u32);
        let scale = window::scale_of(handle);
        // A minimized window has no size.
        if is_known && !told.is_minimized && (size != window.size || scale != window.scale) {
            window.size = size;
            window.scale = scale;
            let [width, height] = size.map(|v| v as f32 / scale);
            inputs.push(Input::Resize {
                window: id,
                width,
                height,
                scale,
            });
            state.dirty.insert(id);
        }
        drop(state);
        self.inputs.borrow_mut().extend(inputs);
        self.soon();
    }

    /// Draw the windows that have something new. `waits`: until the display is ready, as more will follow.
    pub fn paint(&self, waits: bool) -> bool {
        let Ok(mut state) = self.state.try_borrow_mut() else {
            return false;
        };
        for id in state.widgets.dirty() {
            if let Some(window) = state.scene.window_of(id) {
                state.dirty.insert(window);
            }
        }
        let mut is_paced = false;
        let dirty = std::mem::take(&mut state.dirty);
        let all: Vec<NodeId> = dirty.into_iter().collect();
        for (i, id) in all.iter().enumerate() {
            // Waiting for each of them would take as many frames.
            let is_last = i + 1 == all.len();
            is_paced = state.paint(*id, waits && is_last) == Some(Shown::Yes) && waits;
        }
        if !all.is_empty()
            && let Some(shot) = &mut state.shot
        {
            shot.changed();
        }
        is_paced
    }

    /// What needs a frame to be there first: title bars, and showing new windows
    fn finish(&self) {
        let mut looks = Vec::new();
        let mut shown = Vec::new();
        let mut inputs = Vec::new();
        {
            let mut state = self.state.borrow_mut();
            let State {
                windows,
                scene,
                is_dark: said,
                ..
            } = &mut *state;
            for (id, window) in windows {
                let color = scene.color_of(*id);
                let [r, g, b] = match color {
                    Some([r, g, b, _]) => [r, g, b].map(|c| (c.clamp(0.0, 1.0) * 255.0) as u8),
                    None => system(COLOR_BTNFACE),
                };
                let is_dark = said.unwrap_or_else(|| color.is_some_and(is_dark));
                let look = (is_dark, u32::from_le_bytes([r, g, b, 0]));
                if window.title != Some(look) {
                    window.title = Some(look);
                    looks.push((window.shape(), look));
                }
                let width = window.size[0] as f32 / window.scale;
                // Laid out for the size that it has
                let is_ready = scene.get(*id).is_some_and(|root| {
                    !root.children.is_empty() && (root.rect[2] - width).abs() < 1.5
                });
                if !window.is_shown && (is_ready || window.made.elapsed() >= PATIENCE) {
                    window.is_shown = true;
                    shown.push(window.handle);
                }
                if let Some([_, _, width, height]) = window::buttons(window.shape()) {
                    let covered = [height, width].map(|v| v / window.scale);
                    if window.is_shown && covered != window.covered {
                        window.covered = covered;
                        inputs.push(cover(*id, covered));
                    }
                } else if window.covered != [0.0; 2] {
                    window.covered = [0.0; 2];
                    inputs.push(cover(*id, [0.0; 2]));
                }
            }
        }
        for (shape, (is_dark, color)) in looks {
            window::set_look(shape, is_dark, color);
        }
        for handle in shown {
            // SAFETY: only calls
            unsafe {
                let _ = ShowWindow(handle, SW_SHOW);
                let _ = InvalidateRect(Some(handle), None, false);
            }
        }
        self.inputs.borrow_mut().extend(inputs);
    }

    /// Set the timer for whatever comes next.
    fn plan(&self) {
        let now = Instant::now();
        let mut next = self.engine.try_borrow().ok().and_then(|e| e.next());
        let mut is_moving = self.is_moving.get();
        if let Ok(state) = self.state.try_borrow() {
            is_moving |= state.widgets.is_moving();
            let hidden = state.windows.values().filter(|w| !w.is_shown);
            let all = hidden
                .map(|w| w.made + PATIENCE)
                .chain(state.widgets.next())
                .chain(state.hint.next())
                .chain(state.shot.as_ref().and_then(Shot::next))
                .chain(next);
            next = all.min();
        }
        // In a loop of Windows, nothing else would go on with what moves.
        if is_moving && self.is_modal.get() {
            next = Some(now);
        }
        // SAFETY: only calls
        unsafe {
            match next {
                // Beginning again with each frame would put it off for as long as anything moves.
                Some(next) if self.planned.get().is_some_and(|p| p <= next) => {}
                Some(next) => {
                    self.planned.set(Some(next));
                    let wait = next.saturating_duration_since(now).as_millis();
                    let wait = u32::try_from(wait + 1).unwrap_or(60_000).clamp(10, 60_000);
                    SetTimer(Some(self.hub), TIMER, wait, None);
                }
                None => {
                    self.planned.set(None);
                    let _ = KillTimer(Some(self.hub), TIMER);
                }
            }
        }
    }

    /// The time for something has come.
    pub fn tick(&self) {
        self.planned.set(None);
        let said = self.with(|state, around| state.widgets.repeat(around), None);
        self.say(said.unwrap_or_default());
        self.hint();
        self.step();
        if let Ok(mut state) = self.state.try_borrow_mut() {
            state.shoot();
        }
        self.plan();
    }

    /// Show or hide the hint of what the pointer is on.
    pub fn hint(&self) {
        let news = match self.state.try_borrow_mut() {
            Ok(mut state) => state.hint.take(),
            Err(_) => None,
        };
        if let Some(news) = news
            && let Some(window) = news.show()
            && let Ok(mut state) = self.state.try_borrow_mut()
        {
            state.hint.window = Some(window);
        }
    }

    /// Do something with widgets and what is around them, in the window of `node` or of the one that is held.
    pub fn with<T>(
        &self,
        then: impl FnOnce(&mut Parts, &Around) -> T,
        node: Option<NodeId>,
    ) -> Option<T> {
        let mut state = self.state.try_borrow_mut().ok()?;
        let State {
            scene,
            widgets,
            windows,
            theme,
            hint,
            ..
        } = &mut *state;
        let window = scene.window_of(node.or_else(|| widgets.held())?)?;
        let around = Around {
            scene,
            theme,
            scale: windows.get(&window)?.scale,
        };
        let mut parts = Parts { widgets, hint };
        Some(then(&mut parts, &around))
    }

    /// Tell the engine what someone has done with widgets.
    pub fn say(&self, said: Vec<Said>) {
        for said in said {
            match said {
                Said::Event { node, event, props } => self.input(Input::Widget {
                    node,
                    event: event.to_owned(),
                    props,
                }),
                Said::Menu(node) => self.selects.borrow_mut().push(node),
            }
        }
        self.soon();
    }

    /// The theme, colors or fonts of the system are others now.
    pub fn themed(&self) {
        if let Ok(mut state) = self.state.try_borrow_mut() {
            let State {
                windows,
                dirty,
                theme,
                ..
            } = &mut *state;
            theme.forget();
            for (id, window) in windows {
                if let Some(surface) = &window.surface {
                    surface.cache.borrow_mut().forget_widgets();
                }
                dirty.insert(*id);
            }
        }
        // Each window hears about it, but once is enough.
        let is_known = {
            let inputs = self.inputs.borrow();
            inputs.iter().any(|input| matches!(input, Input::Restyle))
        };
        if !is_known {
            self.input(Input::Restyle);
            self.input(surroundings::read());
        }
    }

    /// Windows has lost what a window shows.
    pub fn exposed(&self, id: NodeId) {
        if let Ok(mut state) = self.state.try_borrow_mut() {
            state.dirty.insert(id);
        }
        // Not in the middle of a step, which draws at its end.
        if !self.is_stepping.get() {
            self.paint(false);
        }
    }

    pub fn window_at(&self, handle: HWND) -> Option<NodeId> {
        let state = self.state.try_borrow().ok()?;
        let mut all = state.windows.iter();
        all.find(|(_, w)| w.handle == handle).map(|(id, _)| *id)
    }
}

/// What `Host::with` can change
pub struct Parts<'a> {
    pub widgets: &'a mut Widgets,
    pub hint: &'a mut Hint,
}

/// `[height, width]` of the buttons at the top right
pub fn cover(window: NodeId, [height, width]: [f32; 2]) -> Input {
    Input::Covered {
        window,
        area: [height, 0.0, 0.0, 0.0],
        corners: [0.0, width, 0.0, 0.0],
    }
}

/// Wait for the next frame of the display, if drawing hasn't done that.
fn pace(is_paced: bool) {
    if is_paced {
        return;
    }
    let before = Instant::now();
    // SAFETY: only a call
    let is_done = unsafe { DwmFlush() }.is_ok();
    if !is_done || before.elapsed() < Duration::from_millis(1) {
        std::thread::sleep(Duration::from_millis(8));
    }
}

impl State {
    /// Take in what is new. What has to be done with windows comes back.
    fn take(&mut self, news: News) -> Vec<Deed> {
        let mut deeds = Vec::new();
        for (id, font) in &news.fonts {
            self.fonts.add(*id, font);
        }
        self.scene.images.extend(news.images);
        for now in news.windows {
            self.dirty.insert(now.id);
            match self.windows.get_mut(&now.id) {
                Some(window) => {
                    let before = std::mem::replace(&mut window.state, now.clone());
                    deeds.push(Deed::Change { before, now });
                }
                None => deeds.push(Deed::Make(now)),
            }
        }
        let mut changed = Vec::new();
        for element in news.changed {
            // Where it was is empty now.
            self.dirty.extend(self.scene.window_of(element.id));
            changed.push(element.id);
            if let Look::Widget(widget) = &element.look {
                self.widgets.changed(element.id);
                let said = widgets::missing_icon(element.id, widget, &self.theme);
                deeds.extend(said.map(Deed::Say));
            }
            self.scene.put(element);
        }
        for id in &news.removed {
            self.dirty.extend(self.scene.window_of(*id));
        }
        for id in news.removed {
            self.scene.remove(id);
            self.widgets.removed(id);
            self.told.removed(id);
            self.hint.removed(id);
        }
        for id in &changed {
            self.dirty.extend(self.scene.window_of(*id));
        }
        for id in news.unused {
            self.scene.images.remove(&id);
            for surface in self.windows.values().filter_map(|w| w.surface.as_ref()) {
                surface.cache.borrow_mut().forget(id);
            }
        }
        if let Some(is_dark) = news.is_dark {
            self.is_dark = Some(is_dark);
            self.widgets.is_dark = Some(is_dark);
            self.dirty.extend(self.windows.keys());
        }
        deeds.extend(news.closed.into_iter().map(Deed::Close));
        deeds.extend(news.asked.into_iter().map(|(id, ask)| Deed::Ask(id, ask)));
        if let Some(cursor) = news.cursor {
            self.cursor = cursor;
            deeds.push(Deed::Cursor);
        }
        if let Some(typing) = news.typing {
            let was_wanted = ime::is_wanted(&self.typing);
            self.typing = typing;
            deeds.push(Deed::Typing { was_wanted });
        }
        if access::is_heard() {
            deeds.push(Deed::Tell(changed));
        }
        deeds
    }

    /// Draw a window now.
    fn paint(&mut self, id: NodeId, waits: bool) -> Option<Shown> {
        // Once more, if the graphics card has gone
        for _ in 0..2 {
            let shown = match self.try_paint(id, waits) {
                Ok(shown) => shown?,
                Err(e) => {
                    eprintln!("can’t draw a window: {e}");
                    Shown::Lost
                }
            };
            if shown != Shown::Lost {
                return Some(shown);
            }
            for window in self.windows.values_mut() {
                window.surface = None;
            }
            self.gpu.lose();
            self.dirty
                .extend(self.windows.keys().filter(|other| **other != id));
        }
        Some(Shown::Lost)
    }

    fn try_paint(&mut self, id: NodeId, waits: bool) -> Result<Option<Shown>> {
        let Some(window) = self.windows.get_mut(&id) else {
            return Ok(None);
        };
        if window.size == [0; 2] || window.told.is_minimized {
            return Ok(None);
        }
        let size = window.size;
        let shape = window.shape();
        let is_glass = window.frame == window::Frame::Overlay;
        if window.surface.is_none() {
            window.surface = Some(self.gpu.surface(window.handle, size, is_glass)?);
        } else if window.drawn != size
            && let Some(surface) = &window.surface
        {
            surface.resize(size)?;
        }
        window.drawn = size;
        let Some(surface) = &window.surface else {
            return Ok(None);
        };
        let mut cache = surface.cache.borrow_mut();
        let mut painter = Painter {
            gpu: &self.gpu,
            scene: &self.scene,
            fonts: &self.fonts,
            native: Some(Native {
                theme: &self.theme,
                widgets: &mut self.widgets,
            }),
            clear: None,
            cache: &mut cache,
            target: surface.target()?,
            size,
            scale: window.scale,
            behind: WHITE,
        };
        let drawn = painter.window(id, window::buttons(shape));
        Ok(Some(surface.show(drawn, waits)))
    }

    /// Make the picture that `BYO_HOST_SHOT` asks for, if it is time.
    fn shoot(&mut self) {
        let Some(shot) = &self.shot else {
            return;
        };
        let mut shown: Vec<&Window> = self.windows.values().filter(|w| w.is_shown).collect();
        shown.sort_by_key(|w| w.made);
        let Some(window) = shown.first().filter(|_| shot.is_due()) else {
            return;
        };
        let (id, size, scale) = (window.state.id, window.size, window.scale);
        let done = shot.save(&self.gpu, size, |target, cache| {
            let mut painter = Painter {
                gpu: &self.gpu,
                scene: &self.scene,
                fonts: &self.fonts,
                native: Some(Native {
                    theme: &self.theme,
                    widgets: &mut self.widgets,
                }),
                clear: None,
                cache,
                target,
                size,
                scale,
                behind: WHITE,
            };
            painter.window(id, None)
        });
        match &done {
            Ok(()) => eprintln!("saved a picture of the window"),
            Err(e) => eprintln!("can’t save a picture of the window: {e}"),
        }
        let ends = shot.ends;
        self.shot = None;
        if ends {
            // SAFETY: only a call
            unsafe { PostQuitMessage(i32::from(done.is_err())) };
        }
    }
}

//! Pointers, fingers and keys: those over widgets are for widgets, all others are for the engine.

use std::collections::HashMap;

use byo_compositor::engine::{Input, KeyLeft, NodeId, Phase};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::Pointer::{
    GetPointerInfo, GetPointerType, POINTER_FLAG_CANCELED, POINTER_INFO,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::host::Host;
use crate::keys;
use crate::menus;
use crate::widgets::{Props, is_container};

#[derive(Default)]
pub struct Pointers {
    /// Buttons that the engine knows to be down
    down: Vec<&'static str>,
    fingers: HashMap<u32, Finger>,
    keys: Vec<HeldKey>,
    /// The first half of a letter that takes two messages
    half: Option<u16>,
    /// Windows says when the pointer leaves.
    is_followed: bool,
    /// Alt, if it was pressed without anything else
    alt: Option<Alt>,
}

/// It goes to the menu bar once both are so.
#[derive(Default)]
struct Alt {
    /// The engine had no use for it.
    is_left: bool,
    is_released: bool,
}

/// One that the engine knows to be down
struct HeldKey {
    vk: VIRTUAL_KEY,
    key: String,
    code: &'static str,
}

struct Finger {
    from: (f32, f32),
    /// The widget that it is on, until it goes too far
    widget: Option<NodeId>,
    /// Only the widget hears about it.
    is_own: bool,
}

/// A finger that goes further than this scrolls, and presses nothing.
const SLOP: f32 = 10.0;

pub fn low(value: isize) -> i32 {
    i32::from(value as i16)
}

pub fn high(value: isize) -> i32 {
    i32::from((value >> 16) as i16)
}

impl Host {
    /// In logical pixels
    pub fn logical(&self, window: NodeId, x: i32, y: i32) -> (f32, f32) {
        let state = self.state.borrow();
        let scale = state.windows.get(&window).map_or(1.0, |w| w.scale);
        (x as f32 / scale, y as f32 / scale)
    }

    /// The widget at the front there, if pointers are for it and not for the engine
    fn widget_at(&self, window: NodeId, (x, y): (f32, f32)) -> Option<NodeId> {
        let state = self.state.borrow();
        let found = state.scene.at(window, x, y)?;
        let widget = state.scene.widget(found)?;
        (!is_container(&widget.name)).then_some(found)
    }

    /// Messages of the mouse. Says whether this was one.
    pub fn mouse(&self, id: NodeId, handle: HWND, message: u32, w: WPARAM, l: LPARAM) -> bool {
        let extra = || if w.0 >> 16 == 1 { "back" } else { "forward" };
        match message {
            WM_MOUSEMOVE => self.moved(id, handle, self.logical(id, low(l.0), high(l.0))),
            WM_MOUSELEAVE => {
                self.state.borrow_mut().pointers.is_followed = false;
                self.left(id);
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => self.pressed(id, handle, l, "left"),
            WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => self.pressed(id, handle, l, "right"),
            WM_MBUTTONDOWN | WM_MBUTTONDBLCLK => self.pressed(id, handle, l, "middle"),
            WM_XBUTTONDOWN | WM_XBUTTONDBLCLK => self.pressed(id, handle, l, extra()),
            WM_LBUTTONUP => self.released(id, l, "left"),
            WM_RBUTTONUP => self.released(id, l, "right"),
            WM_MBUTTONUP => self.released(id, l, "middle"),
            WM_XBUTTONUP => self.released(id, l, extra()),
            WM_CAPTURECHANGED if l.0 != handle.0 as isize => self.lost(id),
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                let mut at = POINT {
                    x: low(l.0),
                    y: high(l.0),
                };
                // SAFETY: the structure is ours.
                let _ = unsafe { ScreenToClient(handle, &mut at) };
                let (x, y) = self.logical(id, at.x, at.y);
                self.input(Input::Pointer { window: id, x, y });
                let by = high(w.0 as isize) as f32 / WHEEL_DELTA as f32;
                let (x, y) = if message == WM_MOUSEWHEEL {
                    (0.0, by)
                } else {
                    (-by, 0.0)
                };
                self.input(Input::Scroll {
                    window: id,
                    x,
                    y,
                    is_exact: false,
                    phase: Phase::Move,
                });
            }
            _ => return false,
        }
        true
    }

    fn moved(&self, window: NodeId, handle: HWND, at: (f32, f32)) {
        let is_followed = {
            let mut state = self.state.borrow_mut();
            std::mem::replace(&mut state.pointers.is_followed, true)
        };
        if !is_followed {
            let mut wanted = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: handle,
                dwHoverTime: 0,
            };
            // SAFETY: the structure has the size that it says.
            let _ = unsafe { TrackMouseEvent(&mut wanted) };
        }
        self.hover(window, at);
        // The engine hears about it, too, for what is around a widget.
        let (x, y) = at;
        self.input(Input::Pointer { window, x, y });
    }

    fn hover(&self, window: NodeId, at: (f32, f32)) {
        let over = self.widget_at(window, at);
        let row = self.state.borrow().scene.row_at(window, at);
        let said = self.with(
            |parts, around| {
                parts.widgets.over_row(row);
                let widget = over
                    .or(row)
                    .and_then(|id| Some((id, around.scene.widget(id)?)));
                let hint = widget.and_then(|(id, w)| Some((id, Props(&w.props).hint()?)));
                parts.hint.over(hint);
                parts.widgets.moved(around, over, at)
            },
            // One that is held, or that was hovered before, can be in another window.
            self.held().or(Some(window)),
        );
        self.say(said.unwrap_or_default());
        self.hint();
    }

    fn held(&self) -> Option<NodeId> {
        self.state.borrow().widgets.held()
    }

    fn left(&self, window: NodeId) {
        {
            let mut state = self.state.borrow_mut();
            state.widgets.left();
            state.hint.over(None);
        }
        self.hint();
        self.input(Input::Leave { window });
    }

    fn pressed(&self, window: NodeId, handle: HWND, l: LPARAM, button: &'static str) {
        let at = self.logical(window, low(l.0), high(l.0));
        self.finish_composing(handle);
        // SAFETY: only a call
        unsafe { SetCapture(handle) };
        {
            let mut state = self.state.borrow_mut();
            state.hint.over(None);
            state.pointers.alt = None;
        }
        self.hint();
        if let Some(id) = self.widget_at(window, at) {
            if button == "left" {
                self.give_focus(id, at);
                let said = self.with(
                    |parts, around| parts.widgets.pressed(around, id, at),
                    Some(id),
                );
                self.say(said.unwrap_or_default());
            }
            return;
        }
        self.state.borrow_mut().pointers.down.push(button);
        let (x, y) = at;
        self.input(Input::Pointer { window, x, y });
        self.input(Input::Button {
            window,
            button: button.to_owned(),
            down: true,
        });
    }

    /// Someone has pressed a widget there.
    fn give_focus(&self, node: NodeId, at: (f32, f32)) {
        let takes = self.with(
            |parts, around| parts.widgets.takes_focus(around, node, at),
            Some(node),
        );
        if takes == Some(true) {
            self.input(Input::TakeFocus { node });
        }
    }

    fn released(&self, window: NodeId, l: LPARAM, button: &'static str) {
        let at = self.logical(window, low(l.0), high(l.0));
        if button == "left" && self.held().is_some() {
            let said = self.with(|parts, around| parts.widgets.released(around, at), None);
            self.say(said.unwrap_or_default());
        } else if self.forget(button) {
            let (x, y) = at;
            self.input(Input::Pointer { window, x, y });
            self.input(Input::Button {
                window,
                button: button.to_owned(),
                down: false,
            });
        }
        let is_free = {
            let state = self.state.borrow();
            state.pointers.down.is_empty() && !state.widgets.is_held()
        };
        if is_free {
            // SAFETY: only a call
            let _ = unsafe { ReleaseCapture() };
        }
        // What is below the pointer can be another one now.
        self.hover(window, at);
    }

    fn forget(&self, button: &str) -> bool {
        let down = &mut self.state.borrow_mut().pointers.down;
        let before = down.len();
        down.retain(|known| *known != button);
        down.len() < before
    }

    /// A menu had the pointer, so Windows may not say any more when it leaves.
    pub fn pointer_back(&self, window: NodeId, handle: HWND) {
        self.state.borrow_mut().pointers.is_followed = false;
        let mut at = POINT::default();
        // SAFETY: the structure is ours.
        let is_here = unsafe { GetCursorPos(&mut at).is_ok() && WindowFromPoint(at) == handle };
        if !is_here {
            self.left(window);
        }
    }

    /// Something else has the pointer now, such as a menu, or the frame of the window.
    fn lost(&self, window: NodeId) {
        let Ok(mut state) = self.state.try_borrow_mut() else {
            return;
        };
        let down = std::mem::take(&mut state.pointers.down);
        let said = state.widgets.stopped();
        drop(state);
        self.say(said);
        for button in down {
            self.input(Input::Button {
                window,
                button: button.to_owned(),
                down: false,
            });
        }
    }

    /// Messages of fingers. Pens are left to Windows, which makes messages of a mouse from them.
    pub fn touch(&self, window: NodeId, handle: HWND, message: u32, w: WPARAM) -> bool {
        if !matches!(message, WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP) {
            return false;
        }
        let pointer = (w.0 & 0xffff) as u32;
        let mut kind = POINTER_INPUT_TYPE::default();
        let mut info = POINTER_INFO::default();
        // SAFETY: both structures are ours.
        let is_known = unsafe {
            GetPointerType(pointer, &mut kind).is_ok()
                && kind == PT_TOUCH
                && GetPointerInfo(pointer, &mut info).is_ok()
        };
        if !is_known {
            return false;
        }
        let mut at = info.ptPixelLocation;
        // SAFETY: the structure is ours.
        let _ = unsafe { ScreenToClient(handle, &mut at) };
        let at = self.logical(window, at.x, at.y);
        let is_cancelled = info.pointerFlags.contains(POINTER_FLAG_CANCELED);
        let phase = match message {
            WM_POINTERDOWN => Phase::Start,
            WM_POINTERUP if is_cancelled => Phase::Cancel,
            WM_POINTERUP => Phase::End,
            _ => Phase::Move,
        };
        self.finger(window, pointer, phase, at);
        true
    }

    fn finger(&self, window: NodeId, finger: u32, phase: Phase, at: (f32, f32)) {
        let mut phase = phase;
        match phase {
            Phase::Start => {
                let widget = self.widget_at(window, at).filter(|_| self.held().is_none());
                let press = |parts: &mut crate::host::Parts, around: &crate::widgets::Around| {
                    widget.map(|id| parts.widgets.pressed(around, id, at))
                };
                let said = self.with(press, Some(window)).flatten();
                let is_own = self.state.borrow().widgets.is_dragging();
                let new = Finger {
                    from: at,
                    widget: self.held().filter(|_| widget.is_some()),
                    is_own,
                };
                self.state.borrow_mut().pointers.fingers.insert(finger, new);
                self.say(said.unwrap_or_default());
                if is_own {
                    return;
                }
            }
            Phase::Move => {
                let (widget, is_own, is_far) = {
                    let state = self.state.borrow();
                    let Some(known) = state.pointers.fingers.get(&finger) else {
                        return;
                    };
                    let way = (at.0 - known.from.0).hypot(at.1 - known.from.1);
                    (known.widget, known.is_own, way > SLOP)
                };
                if is_own {
                    return self.hover(window, at);
                }
                if widget.is_some() && is_far {
                    let mut state = self.state.borrow_mut();
                    state.widgets.stopped();
                    if let Some(known) = state.pointers.fingers.get_mut(&finger) {
                        known.widget = None;
                    }
                }
            }
            Phase::End | Phase::Cancel => {
                let known = self.state.borrow_mut().pointers.fingers.remove(&finger);
                let Some(known) = known else {
                    return;
                };
                if let Some(id) = known.widget {
                    let is_done = matches!(phase, Phase::End);
                    if is_done {
                        self.give_focus(id, known.from);
                    }
                    let said = self.with(
                        |parts, around| match is_done {
                            true => parts.widgets.released(around, at),
                            false => parts.widgets.stopped(),
                        },
                        None,
                    );
                    self.state.borrow_mut().widgets.left();
                    self.say(said.unwrap_or_default());
                    // So that it isn't a press for the engine as well
                    phase = Phase::Cancel;
                }
                if known.is_own {
                    return;
                }
            }
        }
        let (x, y) = at;
        self.input(Input::Touch {
            window,
            finger: u64::from(finger),
            phase,
            x,
            y,
        });
    }

    /// Messages of keys. Says whether this was one that Windows shouldn't see.
    pub fn key(&self, window: NodeId, handle: HWND, message: u32, w: WPARAM, l: LPARAM) -> bool {
        match message {
            WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP => {
                self.pressed_key(window, handle, message, w, l)
            }
            // Text without a key, such as from an input method
            WM_CHAR | WM_SYSCHAR => {
                self.written(window, w.0 as u16);
                message == WM_CHAR
            }
            _ => false,
        }
    }

    fn pressed_key(
        &self,
        window: NodeId,
        handle: HWND,
        message: u32,
        w: WPARAM,
        l: LPARAM,
    ) -> bool {
        let vk = VIRTUAL_KEY(w.0 as u16);
        let is_system = matches!(message, WM_SYSKEYDOWN | WM_SYSKEYUP);
        // These are for input methods, and for text without a key.
        if vk == VK_PROCESSKEY || vk == VK_PACKET {
            return false;
        }
        let down = matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN);
        let place = (l.0 >> 16 & 0xff) as u16;
        let is_extended = l.0 & 1 << 24 != 0;
        let place = if is_extended { place | 0xe000 } else { place };
        let mut code = keys::code(place);
        if place == 0 {
            // Some programs that press keys don't say where they are.
            // SAFETY: only a call
            let known = unsafe { MapVirtualKeyW(u32::from(vk.0), MAPVK_VK_TO_VSC) };
            code = keys::code(known as u16);
        }
        let (mut text, is_dead) = match down {
            true => typed(handle),
            false => (String::new(), false),
        };
        // With Alt, a key writes nothing.
        if is_system {
            text.clear();
        }
        let text = keys::written(&text);
        let key = match (keys::named(vk.0), text) {
            _ if is_dead => "Dead".to_owned(),
            (Some(name), _) => name.to_owned(),
            (None, Some(text)) => text.to_owned(),
            (None, None) => letter(vk, u32::from(place)),
        };
        // Enter and Tab are no text here.
        let text = text.filter(|_| keys::named(vk.0).is_none());
        self.watch_alt(&key, down);
        if !self.hold(vk, &key, code, down) {
            return true;
        }
        self.input(Input::Key {
            window,
            key,
            code: code.to_owned(),
            text: text.map(str::to_owned),
            down,
            repeat: down && l.0 & 1 << 30 != 0,
        });
        true
    }

    /// Look whether it is Alt without anything else.
    fn watch_alt(&self, key: &str, down: bool) {
        {
            let pointers = &mut self.state.borrow_mut().pointers;
            match (key == "Alt", down) {
                (true, true) if pointers.keys.is_empty() => pointers.alt = Some(Alt::default()),
                (true, false) => {
                    if let Some(alt) = &mut pointers.alt {
                        alt.is_released = true;
                    }
                }
                (false, true) => pointers.alt = None,
                _ => {}
            }
        }
        self.use_alt();
    }

    /// The engine may say that it has no use for it before or after it is released.
    fn use_alt(&self) {
        let is_ready = {
            let pointers = &mut self.state.borrow_mut().pointers;
            let is_ready = |alt: &mut Alt| alt.is_left && alt.is_released;
            pointers.alt.take_if(is_ready).is_some()
        };
        if is_ready && has_bar() {
            command(SC_KEYMENU, 0);
        }
    }

    /// Remember which keys are down. Says whether the engine has to hear about it.
    fn hold(&self, vk: VIRTUAL_KEY, key: &str, code: &'static str, down: bool) -> bool {
        let mut state = self.state.borrow_mut();
        let is_navigating = matches!(key, "Tab" | "Alt") || key.starts_with("Arrow");
        if down && is_navigating {
            let focused = state.scene.focused();
            state.widgets.show_cues(focused);
        }
        let held = &mut state.pointers.keys;
        let is_it = |held: &HeldKey| held.vk == vk && held.code == code;
        let at = held.iter().position(is_it);
        match (down, at) {
            (true, None) => held.push(HeldKey {
                vk,
                key: key.to_owned(),
                code,
            }),
            (false, Some(at)) => {
                held.remove(at);
            }
            // Its press was in another window, or an input method had it.
            (false, None) => return false,
            (true, Some(_)) => {}
        }
        true
    }

    /// The window has lost the focus. The engine lets go of its keys by itself.
    pub fn forget_keys(&self) {
        let pointers = &mut self.state.borrow_mut().pointers;
        pointers.keys.clear();
        pointers.alt = None;
    }

    /// A menu has kept the release of keys that have opened it.
    pub fn release_keys(&self, window: NodeId) {
        // SAFETY: only a call. The first bit says that it is down.
        let is_down = |held: &HeldKey| unsafe { GetAsyncKeyState(i32::from(held.vk.0)) } < 0;
        let released: Vec<HeldKey> = {
            let mut state = self.state.borrow_mut();
            state
                .pointers
                .keys
                .extract_if(.., |held| !is_down(held))
                .collect()
        };
        for held in released {
            self.input(Input::Key {
                window,
                key: held.key,
                code: held.code.to_owned(),
                text: None,
                down: false,
                repeat: false,
            });
        }
    }

    /// Nobody in the app had a use for this key.
    pub fn key_left(&self, key: &KeyLeft) {
        if key.repeat || key.ctrl || key.meta {
            return;
        }
        match key.key.as_str() {
            "F4" if key.alt => return command(SC_CLOSE, 0),
            " " if key.alt => return command(SC_KEYMENU, b' '),
            "F10" if !key.alt && !key.shift && has_bar() => return command(SC_KEYMENU, 0),
            "Alt" => {
                if let Some(alt) = &mut self.state.borrow_mut().pointers.alt {
                    alt.is_left = true;
                }
                return self.use_alt();
            }
            _ => {}
        }
        let opens = match key.key.as_str() {
            "ArrowDown" | "ArrowUp" => true,
            "Enter" | " " | "F4" => !key.alt,
            _ => false,
        };
        let select = {
            let state = self.state.borrow();
            let focused = state.scene.focused().filter(|_| opens);
            focused.filter(|id| state.scene.widget(*id).is_some_and(|w| w.name == "select"))
        };
        if let Some(id) = select {
            let said = self.with(|parts, around| parts.widgets.used(around, id, 0), Some(id));
            self.say(said.unwrap_or_default());
        }
    }

    fn written(&self, window: NodeId, unit: u16) {
        let half = self.state.borrow_mut().pointers.half.take();
        if (0xd800..0xdc00).contains(&unit) {
            self.state.borrow_mut().pointers.half = Some(unit);
            return;
        }
        let units: Vec<u16> = half.into_iter().chain([unit]).collect();
        let text = String::from_utf16_lossy(&units);
        let Some(text) = keys::written(&text) else {
            return;
        };
        if self.state.borrow().typing.is_on {
            return self.input(Input::Text {
                text: text.to_owned(),
            });
        }
        for down in [true, false] {
            self.input(Input::Key {
                window,
                key: text.to_owned(),
                code: String::new(),
                text: down.then(|| text.to_owned()),
                down,
                repeat: false,
            });
        }
    }
}

/// Whether the window that someone uses has a menu bar
fn has_bar() -> bool {
    // SAFETY: only a call
    menus::has_bar(unsafe { GetFocus() })
}

/// `DefWindowProc` does the rest, as if it had got the key.
fn command(command: u32, letter: u8) {
    let (command, letter) = (WPARAM(command as usize), LPARAM(isize::from(letter)));
    // SAFETY: only calls
    unsafe {
        let window = GetFocus();
        if !window.is_invalid() {
            let _ = PostMessageW(Some(window), WM_SYSCOMMAND, command, letter);
        }
    }
}

/// What `TranslateMessage` has made of a key: its text, and whether it only changes the next one
fn typed(handle: HWND) -> (String, bool) {
    let mut units = Vec::new();
    let mut is_dead = false;
    let mut message = MSG::default();
    for (from, to) in [(WM_CHAR, WM_DEADCHAR), (WM_SYSCHAR, WM_SYSDEADCHAR)] {
        // SAFETY: the structure is ours.
        while unsafe { PeekMessageW(&mut message, Some(handle), from, to, PM_REMOVE) }.as_bool() {
            match message.message {
                WM_CHAR | WM_SYSCHAR => units.push(message.wParam.0 as u16),
                WM_DEADCHAR | WM_SYSDEADCHAR => is_dead = true,
                _ => {}
            }
        }
    }
    (String::from_utf16_lossy(&units), is_dead)
}

/// Don't change what the keyboard remembers, such as an accent.
pub const ONLY_ASK: u32 = 4;

/// What a key writes without Control and Alt
pub fn letter(vk: VIRTUAL_KEY, place: u32) -> String {
    let mut held = [0u8; 256];
    let mut units = [0u16; 8];
    // SAFETY: both lists are as long as they have to be.
    let count = unsafe {
        let _ = GetKeyboardState(&mut held);
        for key in [
            VK_CONTROL,
            VK_LCONTROL,
            VK_RCONTROL,
            VK_MENU,
            VK_LMENU,
            VK_RMENU,
        ] {
            held[usize::from(key.0)] = 0;
        }
        let layout = GetKeyboardLayout(0);
        ToUnicodeEx(
            u32::from(vk.0),
            place,
            &held,
            &mut units,
            ONLY_ASK,
            Some(layout),
        )
    };
    let count = usize::try_from(count).unwrap_or(0).min(units.len());
    let text = String::from_utf16_lossy(&units[..count]);
    match keys::written(&text) {
        Some(text) => text.to_owned(),
        None => "Unidentified".to_owned(),
    }
}

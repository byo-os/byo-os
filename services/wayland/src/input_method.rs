//! `input-method-unstable-v2`: input methods that were made for Wayland, such as Fcitx.
//!
//! Each becomes an `ime`, so it works in all apps, and not only in those that use Wayland.
//! It gets the keys, and has to give those back that it doesn't want, with a virtual
//! keyboard. The compositor hears about a key once it is clear which of both it is.

use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt as _;
use std::time::Duration;

use byo::protocol::EventKind;
use byo::{Prop, byo_write};
use smithay::input::keyboard::KeymapFile;
use smithay::input::keyboard::xkb::{self, Keycode, Keymap, Keysym};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_protocols::wp::text_input::zv3::server::zwp_text_input_v3::{
    ChangeCause, ContentHint, ContentPurpose,
};
use smithay::reexports::wayland_protocols_misc::zwp_input_method_v2::server::{
    zwp_input_method_keyboard_grab_v2::{self, ZwpInputMethodKeyboardGrabV2 as Grab},
    zwp_input_method_manager_v2::{self, ZwpInputMethodManagerV2 as Manager},
    zwp_input_method_v2::{self, ZwpInputMethodV2},
    zwp_input_popup_surface_v2::{self, ZwpInputPopupSurfaceV2 as Popup},
};
use smithay::reexports::wayland_protocols_misc::zwp_virtual_keyboard_v1::server::zwp_virtual_keyboard_v1::{
    self, ZwpVirtualKeyboardV1,
};
use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};
use smithay::reexports::wayland_server::protocol::wl_keyboard::{KeyState, KeymapFormat};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::utils::{Logical, Rectangle, SERIAL_COUNTER};
use smithay::wayland::compositor::give_role;
use smithay::wayland::virtual_keyboard::{VirtualKeyboardManagerState, VirtualKeyboardUserData};

use crate::input::millis;
use crate::keys::{code_name, key_name, keycode, symbol};
use crate::out::{clean, flag, number, prop};
use crate::root::Role;
use crate::sandbox::is_trusted;
use crate::state::{State, local};

/// How long an input method has for a key, before it counts as one that it wanted. The
/// compositor waits for half a second.
const PATIENCE: Duration = Duration::from_millis(250);

/// The same once it has done something. It may still give the key back.
const DONE: Duration = Duration::from_millis(5);

/// How long the text gets to change after a key, before it is asked for again.
const SETTLED: Duration = Duration::from_millis(30);

/// How much text around the caret to send, in bytes. A message can't have more than 4096.
const MOST_TEXT: usize = 1900;

/// Linux doesn't have more of them.
const MOST_KEYS: u32 = 0x2ff;

/// Keymaps are about 50 kB.
const MOST_KEYMAP: u32 = 1 << 20;

/// Bits that all keymaps have in common.
const SHIFT: u32 = 1;
const LOCK: u32 = 1 << 1;
const CONTROL: u32 = 1 << 2;
const ALT: u32 = 1 << 3;
const NUM_LOCK: u32 = 1 << 4;
const META: u32 = 1 << 6;

#[derive(Default)]
pub struct InputMethods {
    all: Vec<InputMethod>,
    next: u32,
    keyboards: HashMap<ObjectId, VirtualKeyboard>,
    /// What was asked, for which of them, and what it served then.
    questions: HashMap<(&'static str, u64), (String, String)>,
    /// How many keyboards there were.
    typed: u32,
}

struct InputMethod {
    /// Of its `ime`.
    id: String,
    /// The name of the seat.
    seat: String,
    resource: ZwpInputMethodV2,
    /// What it serves, the last one first of all.
    targets: Vec<Target>,
    /// What it was told: that it has something to do, and how the text is.
    active_for: Option<String>,
    context: Context,
    /// How often it was told `done`.
    serial: u32,
    /// What that was when it was told about this text field.
    active_since: u32,
    edit: Edit,
    is_composing: bool,
    grab: Option<Keys>,
    waiting: Option<Waiting>,
    /// How many keys there were.
    count: u64,
    is_asking: bool,
    popup: Option<(Popup, WlSurface)>,
    /// On the screen.
    caret: Option<Rectangle<f64, Logical>>,
}

struct Target {
    id: String,
    purpose: String,
}

#[derive(Default, Clone, PartialEq)]
struct Context {
    before: String,
    selected: String,
    after: String,
}

/// What it wants to do with the next `commit`.
#[derive(Default)]
struct Edit {
    text: String,
    preedit: String,
    cursor: (i32, i32),
    delete: (u32, u32),
}

/// Its keyboard.
struct Keys {
    resource: Grab,
    keymap: String,
    state: xkb::State,
    /// Depressed and locked modifiers that it knows of.
    mods: (u32, u32),
}

/// A key that it hasn't said anything about.
struct Waiting {
    seq: u64,
    code: Keycode,
    count: u64,
}

struct VirtualKeyboard {
    /// The name of its object. Those of input methods don't have one.
    id: Option<String>,
    state: xkb::State,
}

pub fn create_global(display: &DisplayHandle) {
    display.create_global::<State, Manager, ()>(1, ());
}

fn purpose_of(name: &str) -> ContentPurpose {
    match name {
        "password" => ContentPurpose::Password,
        "number" => ContentPurpose::Number,
        "tel" => ContentPurpose::Phone,
        "url" => ContentPurpose::Url,
        "email" => ContentPurpose::Email,
        "terminal" => ContentPurpose::Terminal,
        _ => ContentPurpose::Normal,
    }
}

/// How many characters the first `bytes` bytes are.
fn chars_in(text: impl Iterator<Item = char>, bytes: u32) -> usize {
    let mut rest = bytes as usize;
    text.take_while(|c| {
        let fits = rest >= c.len_utf8();
        rest = rest.saturating_sub(c.len_utf8());
        fits
    })
    .count()
}

impl Context {
    fn from_props(props: &[Prop]) -> Self {
        let get = |name| prop(props, name).unwrap_or_default();
        let (before, after) = (get("before"), get("after"));
        let mut start = before.len().saturating_sub(MOST_TEXT);
        while !before.is_char_boundary(start) {
            start += 1;
        }
        let mut end = after.len().min(MOST_TEXT);
        while !after.is_char_boundary(end) {
            end -= 1;
        }
        let selected = get("selected");
        let selected = if selected.len() > 200 { "" } else { selected };
        Self {
            before: clean(&before[start..], MOST_TEXT),
            selected: clean(selected, MOST_TEXT),
            after: clean(&after[..end], MOST_TEXT),
        }
    }
}

impl InputMethod {
    fn target(&self) -> Option<&Target> {
        self.targets.last()
    }

    fn done(&mut self) {
        self.serial = self.serial.wrapping_add(1);
        self.resource.done();
    }

    fn deactivate(&mut self) {
        if self.active_for.take().is_none() {
            return;
        }
        self.is_composing = false;
        self.edit = Edit::default();
        self.context = Context::default();
        self.caret = None;
        self.resource.deactivate();
        self.done();
    }

    /// Tell it about the text.
    fn set_context(&mut self, context: Context) {
        let Some(target) = self.targets.last() else {
            return;
        };
        let is_new = self.active_for.as_ref() != Some(&target.id);
        if !is_new && self.context == context {
            return;
        }
        if is_new {
            let (id, purpose) = (target.id.clone(), purpose_of(&target.purpose));
            self.deactivate();
            self.active_for = Some(id);
            self.resource.activate();
            self.resource.content_type(ContentHint::None, purpose);
        }
        let Context {
            before,
            selected,
            after,
        } = &context;
        let text = format!("{before}{selected}{after}");
        let anchor = before.len() as u32;
        let cursor = anchor + selected.len() as u32;
        self.resource.surrounding_text(text, cursor, anchor);
        self.resource.text_change_cause(ChangeCause::Other);
        self.context = context;
        self.done();
        if is_new {
            self.active_since = self.serial;
        }
    }
}

impl Keys {
    fn new(resource: Grab, keymap: String) -> Option<Self> {
        let state = compile(&keymap)?;
        let keys = Self {
            resource,
            keymap,
            state,
            mods: (0, 0),
        };
        keys.send_keymap();
        // Repeated keys come from the compositor.
        keys.resource.repeat_info(0, 0);
        Some(keys)
    }

    fn send_keymap(&self) {
        let file = KeymapFile::new(&self.state.get_keymap());
        let result = file.with_fd(true, |fd, size| {
            self.resource.keymap(KeymapFormat::XkbV1, fd, size as u32);
        });
        if let Err(e) = result {
            tracing::error!("can't send a keymap: {e}");
        }
    }

    fn set_keymap(&mut self, keymap: String) {
        if keymap == self.keymap {
            return;
        }
        let Some(state) = compile(&keymap) else {
            return;
        };
        (self.keymap, self.state) = (keymap, state);
        self.send_keymap();
        self.mods = (u32::MAX, 0);
    }

    fn set_mods(&mut self, mods: (u32, u32)) {
        if self.mods == mods {
            return;
        }
        self.mods = mods;
        self.state.update_mask(mods.0, 0, mods.1, 0, 0, 0);
        let serial = SERIAL_COUNTER.next_serial().into();
        self.resource.modifiers(serial, mods.0, 0, mods.1, 0);
    }

    /// Whether a key means something else than it should.
    fn differs(&self, code: Keycode, wanted: Keysym) -> bool {
        let meaning = self.state.key_get_one_sym(code);
        xkb::keysym_to_utf32(meaning) != xkb::keysym_to_utf32(wanted)
    }

    fn send(&self, code: Keycode, state: KeyState) {
        let serial = SERIAL_COUNTER.next_serial().into();
        self.resource
            .key(serial, millis(), code.raw().saturating_sub(8), state);
    }
}

fn compile(keymap: &str) -> Option<xkb::State> {
    let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let flags = xkb::KEYMAP_COMPILE_NO_FLAGS;
    let format = xkb::KEYMAP_FORMAT_TEXT_V1;
    let keymap = Keymap::new_from_string(&context, keymap.to_owned(), format, flags);
    keymap.as_ref().map(xkb::State::new)
}

impl State {
    fn method(&mut self, id: &str) -> Option<&mut InputMethod> {
        self.input_methods.all.iter_mut().find(|m| m.id == id)
    }

    pub fn is_input_method(&self, id: &str) -> bool {
        self.input_methods.all.iter().any(|m| m.id == id)
    }

    /// An event for an `ime`. The answer may come later.
    pub fn input_method_event(&mut self, kind: &EventKind, seq: u64, id: &str, props: &[Prop]) {
        let handled = match kind {
            EventKind::Focus => {
                if let Some(method) = self.method(id)
                    && let Some(target) = prop(props, "target")
                {
                    method.targets.retain(|t| t.id != target);
                    method.targets.push(Target {
                        id: target.to_owned(),
                        purpose: prop(props, "purpose").unwrap_or_default().to_owned(),
                    });
                    method.is_asking = false;
                    self.ask_context(id);
                }
                true
            }
            EventKind::Blur => {
                if let Some(method) = self.method(id) {
                    let target = prop(props, "target");
                    method.targets.retain(|t| Some(t.id.as_str()) != target);
                    if method.active_for.as_deref() == target {
                        method.deactivate();
                    }
                    method.is_asking = false;
                    self.ask_context(id);
                    self.show_candidates(id);
                }
                true
            }
            EventKind::KeyDown => {
                if self.send_key(id, seq, props) {
                    return;
                }
                false
            }
            EventKind::KeyUp => {
                self.send_release(id, props);
                false
            }
            _ => false,
        };
        let (kind, handled) = (kind.as_str(), if handled { "true" } else { "false" });
        self.out
            .batch(|em| byo_write!(em, !ack {kind} {seq} handled={handled}));
    }

    // -- Keys --------------------------------------------------------------------

    /// Returns whether it was sent.
    fn send_key(&mut self, id: &str, seq: u64, props: &[Prop]) -> bool {
        // The compositor doesn't wait for the last one any more.
        self.answer_key(id, false);
        let key = prop(props, "key").unwrap_or_default();
        let Some(code) = prop(props, "code").and_then(keycode) else {
            return false;
        };
        let Some(method) = self.method(id) else {
            return false;
        };
        let target = method.target().map(|t| t.id.as_str());
        if method.active_for.as_deref() != target || prop(props, "target") != target {
            return false;
        }
        let seat = method.seat.clone();
        let Some(grab) = &mut method.grab else {
            return false;
        };
        let bit = modifier(key);
        if bit == 0 && key.chars().count() > 1 && matches!(key, "AltGraph" | "Dead" | "CapsLock") {
            return false;
        }
        let mods = depressed(props) & !bit;
        grab.set_mods((mods, grab.mods.1 & (LOCK | NUM_LOCK)));
        let wanted = symbol(key).filter(|_| bit == 0);
        let mut learned = None;
        if let Some(wanted) = wanted.filter(|w| grab.differs(code, *w)) {
            let old = grab.mods;
            let lock = match prop(props, "code").is_some_and(|c| c.starts_with("Numpad")) {
                true => NUM_LOCK,
                false => LOCK,
            };
            grab.set_mods((old.0, old.1 ^ lock));
            if grab.differs(code, wanted) {
                grab.set_mods(old);
                learned = Some(wanted);
            }
        }
        if let Some(wanted) = learned {
            if mods & (ALT | CONTROL) != 0 {
                return false;
            }
            let who = self.person(&seat);
            let level = (mods & SHIFT != 0) as u32;
            let keymap = self.learn(who, code, level, wanted);
            let grab = self.method(id).and_then(|m| m.grab.as_mut());
            let grab = grab.expect("it was there");
            grab.set_keymap(keymap);
            grab.set_mods((mods, 0));
        }
        let method = self.method(id).expect("it is still there");
        let grab = method.grab.as_mut().expect("this, too");
        grab.send(code, KeyState::Pressed);
        if bit != 0 {
            // On their own, they don't do anything in a text field.
            grab.set_mods((mods | bit, grab.mods.1));
            return false;
        }
        method.count += 1;
        method.waiting = Some(Waiting {
            seq,
            code,
            count: method.count,
        });
        self.answer_later(id, PATIENCE);
        true
    }

    fn send_release(&mut self, id: &str, props: &[Prop]) {
        let key = prop(props, "key").unwrap_or_default();
        let code = prop(props, "code").and_then(keycode);
        if let Some(code) = code
            && let Some(method) = self.method(id)
            && method.active_for.is_some()
            && let Some(grab) = &mut method.grab
        {
            grab.send(code, KeyState::Released);
            grab.set_mods((depressed(props) & !modifier(key), grab.mods.1));
        }
    }

    /// If it has said nothing until then, the key was for it.
    fn answer_later(&mut self, id: &str, after: Duration) {
        let Some(method) = self.method(id) else {
            return;
        };
        let (id, count) = (id.to_owned(), method.count);
        let timer = Timer::from_duration(after);
        let result = self.handle.insert_source(timer, move |_, _, state| {
            let waiting = state.method(&id).and_then(|m| m.waiting.as_ref());
            if waiting.is_some_and(|w| w.count == count) {
                state.answer_key(&id, true);
            }
            TimeoutAction::Drop
        });
        if let Err(e) = result {
            tracing::warn!("can't wait: {e}");
        }
    }

    fn answer_key(&mut self, id: &str, handled: bool) {
        let Some(waiting) = self.method(id).and_then(|m| m.waiting.take()) else {
            return;
        };
        let (seq, handled) = (waiting.seq, if handled { "true" } else { "false" });
        self.out
            .batch(|em| byo_write!(em, !ack keydown {seq} handled={handled}));
        self.ask_context_soon(id);
    }

    /// A key from the virtual keyboard of an input method: one that it doesn't want, or
    /// that it types.
    fn key_came_back(&mut self, id: &str, key: u32, state: &xkb::State) {
        let code = code_of(key);
        // The app has got these already.
        if state.key_get_one_sym(code).is_modifier_key() {
            return;
        }
        let Some(method) = self.method(id) else {
            return;
        };
        if method.waiting.as_ref().is_some_and(|w| w.code == code) {
            return self.answer_key(id, false);
        }
        let Some(target) = method.active_for.clone() else {
            return;
        };
        let seat = method.seat.clone();
        let text = state.key_get_utf8(code);
        let is_own = self.is_own(&target);
        if !text.is_empty() && !text.chars().any(char::is_control) {
            let props = [Prop::val("text", text), Prop::val("seat", seat)];
            self.out.message("text", &target, &props);
        } else if is_own {
            let who = self.person(&seat);
            self.press_and_release(who, code);
        }
    }

    // -- Text --------------------------------------------------------------------

    fn ask_about(&mut self, kind: &'static str, id: &str, target: &str, props: &[Prop]) {
        let served = self.method(id).and_then(|m| m.target());
        let served = served.map(|t| t.id.clone()).unwrap_or_default();
        let seq = self.out.next(kind);
        self.out.batch(|em| em.request(kind, seq, target, props));
        self.input_methods
            .questions
            .insert((kind, seq), (id.to_owned(), served));
    }

    /// Find out what the text around the caret is, and whether there is any.
    fn ask_context(&mut self, id: &str) {
        let Some(method) = self.method(id) else {
            return;
        };
        let Some(target) = method.targets.last().map(|t| t.id.clone()) else {
            return;
        };
        let seat = [Prop::val("seat", method.seat.as_str())];
        if self.is_own(&target) {
            let answer = self.text_context(local(&target), &seat);
            return self.set_context(id, &answer);
        }
        let method = self.method(id).expect("it was there");
        if std::mem::replace(&mut method.is_asking, true) {
            return;
        }
        self.ask_about("text-context", id, &target, &seat);
    }

    fn ask_context_soon(&mut self, id: &str) {
        let id = id.to_owned();
        let timer = Timer::from_duration(SETTLED);
        let result = self.handle.insert_source(timer, move |_, _, state| {
            state.ask_context(&id);
            TimeoutAction::Drop
        });
        if let Err(e) = result {
            tracing::warn!("can't wait: {e}");
        }
    }

    /// The text field of one of our windows has changed.
    pub fn ask_contexts(&mut self, target: &str) {
        let methods = self.input_methods.all.iter();
        let methods = methods.filter(|m| m.target().is_some_and(|t| t.id == target));
        let ids: Vec<_> = methods.map(|m| m.id.clone()).collect();
        for id in ids {
            self.ask_context(&id);
        }
    }

    /// `.text-context` or `.measure`.
    pub fn input_method_answer(&mut self, kind: &'static str, seq: u64, props: &[Prop]) {
        let Some((id, served)) = self.input_methods.questions.remove(&(kind, seq)) else {
            return;
        };
        let target = self.method(&id).and_then(|m| m.target());
        if target.is_none_or(|t| t.id != served) {
            // It is about something that doesn't have the focus any more.
            return;
        }
        if kind == "measure" {
            let get = |name| number(props, name);
            let caret = get("x").zip(get("y"));
            let caret = caret.map(|at| {
                let size = (get("width").unwrap_or(0.0), get("height").unwrap_or(0.0));
                Rectangle::new(at.into(), size.into())
            });
            if let Some(method) = self.method(&id)
                && method.caret != caret
            {
                method.caret = caret;
                self.show_candidates(&id);
            }
            return;
        }
        if let Some(method) = self.method(&id) {
            method.is_asking = false;
        }
        self.set_context(&id, props);
    }

    /// What the text around the caret is.
    fn set_context(&mut self, id: &str, props: &[Prop]) {
        let Some(method) = self.method(id) else {
            return;
        };
        // Some take text, but can't tell.
        if prop(props, "error").is_some_and(|e| e != "unhandled") {
            method.deactivate();
            return self.show_candidates(id);
        }
        method.set_context(Context::from_props(props));
        let target = method.active_for.clone();
        let caret = prop(props, "caret").map(str::to_owned).or(target);
        if let Some(caret) = caret {
            let index = prop(props, "caret-index").map(|i| Prop::val("index", i));
            self.ask_about("measure", id, &caret, &Vec::from_iter(index));
        }
        self.show_candidates(id);
    }

    /// `commit`
    fn apply_edit(&mut self, id: &str, serial: u32) {
        let Some(method) = self.method(id) else {
            return;
        };
        let edit = std::mem::take(&mut method.edit);
        if (serial.wrapping_sub(method.active_since) as i32) < 0 {
            // It was meant for the last text field.
            return;
        }
        let Some(target) = method.active_for.clone() else {
            return;
        };
        let seat = Prop::val("seat", method.seat.as_str());
        let before = chars_in(method.context.before.chars().rev(), edit.delete.0);
        let after = chars_in(method.context.after.chars(), edit.delete.1);
        let was_composing = std::mem::replace(&mut method.is_composing, !edit.preedit.is_empty());
        let is_waiting = method.waiting.is_some();

        let inserts = !edit.text.is_empty() || before + after > 0;
        if inserts {
            let mut props = vec![Prop::val("text", edit.text), seat.clone()];
            for (name, count) in [("delete-before", before), ("delete-after", after)] {
                if count > 0 {
                    props.push(Prop::val(name, count.to_string()));
                }
            }
            self.out.message("text", &target, &props);
        }
        // Text that is inserted replaces what was being composed.
        if (was_composing && !inserts) || !edit.preedit.is_empty() {
            let place = |bytes: i32| {
                let chars = edit.preedit.char_indices();
                chars.take_while(|(i, _)| (*i as i32) < bytes).count()
            };
            let (start, end) = (place(edit.cursor.0), place(edit.cursor.1));
            let mut props = Vec::new();
            if edit.cursor.0 >= 0 {
                props.push(Prop::val("cursor", end.to_string()));
            }
            if start < end {
                props.push(Prop::val("spans", format!("{start}-{end} active")));
            }
            props.push(Prop::val("text", edit.preedit));
            props.push(seat);
            self.out.message("compose", &target, &props);
        }
        match is_waiting {
            true => self.answer_later(id, DONE),
            false => self.ask_context_soon(id),
        }
    }

    // -- Candidates --------------------------------------------------------------

    /// Show its popup at the caret, or not at all.
    fn show_candidates(&mut self, id: &str) {
        let Some(method) = self.method(id) else {
            return;
        };
        let Some((popup, surface)) = method.popup.clone() else {
            return;
        };
        let caret = method.caret.filter(|_| method.active_for.is_some());
        let around = self.outputs.around(caret.unwrap_or_default());
        let (start, screen) = (around.place.loc, around.place.size);
        let end = start + screen;
        let Some(root) = self.roots.iter_mut().find(|r| r.surface == surface) else {
            return;
        };
        root.is_active = caret.is_some();
        if let Some(caret) = caret {
            let size = crate::content::Content::of(&surface, |c| c.size);
            let below = caret.loc.y + caret.size.h + 4.0;
            let above = caret.loc.y - size.h - 4.0;
            let y = match below + size.h > end.y && above >= start.y {
                true => above,
                false => below,
            };
            let x = caret.loc.x.min(end.x - size.w).max(start.x);
            root.at = (x, y).into();
            let mut on_popup = caret.to_i32_round::<i32>();
            on_popup.loc -= root.at.to_i32_round();
            let (at, size) = (on_popup.loc, on_popup.size);
            popup.text_input_rectangle(at.x, at.y, size.w, size.h);
        }
        let root = root.id.clone();
        self.refresh(&root);
    }

    /// Its popup has something else in it.
    pub fn candidates_changed(&mut self, surface: &WlSurface) {
        let mut methods = self.input_methods.all.iter();
        let id = methods.find(|m| m.popup.as_ref().is_some_and(|(_, s)| s == surface));
        let Some(id) = id.map(|m| m.id.clone()) else {
            return;
        };
        self.show_candidates(&id);
        if self.method(&id).is_some_and(|m| m.waiting.is_some()) {
            self.answer_later(&id, DONE);
        }
    }
}

/// What a key does to others while it is held.
fn modifier(key: &str) -> u32 {
    match key {
        "Shift" => SHIFT,
        "Control" => CONTROL,
        "Alt" => ALT,
        "Meta" | "Super" => META,
        _ => 0,
    }
}

fn depressed(props: &[Prop]) -> u32 {
    let mods = [
        ("mod-shift", SHIFT),
        ("mod-ctrl", CONTROL),
        ("mod-alt", ALT),
        ("mod-meta", META),
    ];
    let mods = mods.into_iter().filter(|(name, _)| flag(props, name));
    mods.fold(0, |all, (_, bit)| all | bit)
}

// -- What Wayland clients ask for ------------------------------------------------

impl GlobalDispatch<Manager, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        manager: New<Manager>,
        _: &(),
        data_init: &mut DataInit<'_, Self>,
    ) {
        data_init.init(manager, ());
    }

    fn can_view(client: Client, _: &()) -> bool {
        is_trusted(&client)
    }
}

impl Dispatch<Manager, ()> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &Manager,
        request: zwp_input_method_manager_v2::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let zwp_input_method_manager_v2::Request::GetInputMethod { seat, input_method } = request
        else {
            return;
        };
        let methods = &mut state.input_methods;
        let id = format!("ime{}", methods.next);
        methods.next += 1;
        let resource = data_init.init(input_method, id.clone());
        let person = state.people.iter().find(|p| p.seat.owns(&seat));
        let person = person.map(|p| p.name.clone());
        let seat = person.filter(|name| !methods.all.iter().any(|m| m.seat == *name));
        let Some(seat) = seat else {
            return resource.unavailable();
        };
        let props = [Prop::val("seat", seat.as_str())];
        state.out.batch(|em| em.upsert("ime", &id, &props));
        methods.all.push(InputMethod {
            id,
            seat,
            resource,
            targets: Vec::new(),
            active_for: None,
            context: Context::default(),
            serial: 0,
            active_since: 0,
            edit: Edit::default(),
            is_composing: false,
            grab: None,
            waiting: None,
            count: 0,
            is_asking: false,
            popup: None,
            caret: None,
        });
    }
}

impl Dispatch<ZwpInputMethodV2, String> for State {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ZwpInputMethodV2,
        request: zwp_input_method_v2::Request,
        id: &String,
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        use zwp_input_method_v2::Request;
        // Every object has to be made, even if it is for nothing.
        match request {
            Request::GrabKeyboard { keyboard } => {
                let resource = data_init.init(keyboard, id.clone());
                let Some(seat) = state.method(id).map(|m| m.seat.clone()) else {
                    return;
                };
                let who = state.person(&seat);
                let keymap = state.keymap(who);
                if let Some(method) = state.method(id) {
                    method.grab = Keys::new(resource, keymap);
                }
            }
            Request::GetInputPopupSurface { id: popup, surface } => {
                let resource = data_init.init(popup, id.clone());
                if give_role(&surface, "input_popup").is_err() {
                    let text = "the surface has another role";
                    return resource.post_error(0u32, text);
                }
                let Some(method) = state.method(id) else {
                    return;
                };
                let old = method.popup.replace((resource, surface.clone()));
                if let Some((_, old)) = old {
                    state.remove_root(&old);
                }
                state.add_root(Role::Candidates, surface);
            }
            Request::Commit { serial } => state.apply_edit(id, serial),
            request => {
                let Some(edit) = state.method(id).map(|m| &mut m.edit) else {
                    return;
                };
                match request {
                    Request::CommitString { text } => edit.text = text,
                    Request::SetPreeditString {
                        text,
                        cursor_begin,
                        cursor_end,
                    } => {
                        edit.preedit = text;
                        edit.cursor = (cursor_begin, cursor_end);
                    }
                    Request::DeleteSurroundingText {
                        before_length,
                        after_length,
                    } => edit.delete = (before_length, after_length),
                    _ => {}
                }
            }
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, _: &ZwpInputMethodV2, id: &String) {
        if !state.is_input_method(id) {
            return;
        }
        state.answer_key(id, false);
        let surface = state.method(id).and_then(|m| m.popup.take());
        state.input_methods.all.retain(|m| m.id != *id);
        if let Some((_, surface)) = surface {
            state.remove_root(&surface);
        }
        // What was being composed stays.
        state.out.batch(|em| em.destroy("ime", id));
    }
}

impl Dispatch<Grab, String> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &Grab,
        _: zwp_input_method_keyboard_grab_v2::Request,
        _: &String,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }

    fn destroyed(state: &mut Self, _: ClientId, grab: &Grab, id: &String) {
        state.answer_key(id, false);
        if let Some(method) = state.method(id) {
            method.grab.take_if(|g| g.resource == *grab);
        }
    }
}

impl Dispatch<Popup, String> for State {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &Popup,
        _: zwp_input_popup_surface_v2::Request,
        _: &String,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
    }

    fn destroyed(state: &mut Self, _: ClientId, popup: &Popup, id: &String) {
        let popup = |p: &mut (Popup, WlSurface)| p.0 == *popup;
        let gone = state.method(id).and_then(|m| m.popup.take_if(popup));
        if let Some((_, surface)) = gone {
            state.remove_root(&surface);
        }
    }
}

type KeyboardData = VirtualKeyboardUserData<State>;

/// Virtual keyboards. Smithay types with them into Wayland apps.
impl Dispatch<ZwpVirtualKeyboardV1, KeyboardData> for State {
    fn request(
        state: &mut Self,
        client: &Client,
        keyboard: &ZwpVirtualKeyboardV1,
        mut request: zwp_virtual_keyboard_v1::Request,
        data: &KeyboardData,
        display: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        use zwp_virtual_keyboard_v1::Request;
        let mut methods = state.input_methods.all.iter();
        let method = methods.find(|m| m.resource.client().is_some_and(|c| c.id() == client.id()));
        let method = method.map(|m| m.id.clone());
        match &mut request {
            Request::Keymap { fd, size, .. } => {
                let text = fd.try_clone().and_then(|fd| read(fd, *size));
                let text = text.inspect_err(|e| tracing::warn!("can't read a keymap: {e}"));
                let Some(keymap) = text.ok().and_then(|t| compile(&t)) else {
                    return;
                };
                // Smithay would believe the client about the size, and that it stays the same.
                let copy = KeymapFile::new(&keymap.get_keymap());
                let copied = copy.with_fd(true, |copy, length| {
                    if let Ok(copy) = copy.try_clone_to_owned() {
                        (*fd, *size) = (copy, length as u32);
                    }
                });
                if copied.is_err() {
                    return;
                }
                let methods = &mut state.input_methods;
                let old = methods.keyboards.remove(&keyboard.id());
                let mut id = old.and_then(|k| k.id);
                if id.is_none() && method.is_none() {
                    methods.typed += 1;
                    let new = format!("typed{}", methods.typed);
                    let seat = [Prop::val("seat", "compositor:seat")];
                    state.out.batch(|em| em.upsert("keyboard", &new, &seat));
                    id = Some(new);
                }
                let typed = VirtualKeyboard { id, state: keymap };
                let keyboards = &mut state.input_methods.keyboards;
                keyboards.insert(keyboard.id(), typed);
            }
            // There are no such keys.
            Request::Key { key, .. } if *key > MOST_KEYS => return,
            Request::Modifiers {
                mods_depressed,
                mods_latched,
                mods_locked,
                group,
            } => {
                let keyboards = &mut state.input_methods.keyboards;
                if let Some(keyboard) = keyboards.get_mut(&keyboard.id()) {
                    let [down, latched, locked] = [mods_depressed, mods_latched, mods_locked];
                    keyboard
                        .state
                        .update_mask(*down, *latched, *locked, 0, 0, *group);
                }
            }
            Request::Key {
                key,
                state: pressed,
                ..
            } => {
                let keyboards = &mut state.input_methods.keyboards;
                let typed = keyboards.remove(&keyboard.id());
                if let Some(typed) = typed {
                    match &method {
                        Some(id) if *pressed == 1 => state.key_came_back(id, *key, &typed.state),
                        Some(_) => {}
                        None if !state.has_keyboard() => {
                            state.type_elsewhere(&typed, *key, *pressed == 1);
                        }
                        None => {}
                    }
                    let keyboards = &mut state.input_methods.keyboards;
                    keyboards.insert(keyboard.id(), typed);
                }
            }
            _ => {}
        }
        // The keys of an input method aren't new ones.
        let is_known = state.input_methods.keyboards.contains_key(&keyboard.id());
        if method.is_some() && is_known {
            return;
        }
        <VirtualKeyboardManagerState as Dispatch<_, _, State>>::request(
            state, client, keyboard, request, data, display, data_init,
        );
    }

    fn destroyed(state: &mut Self, _: ClientId, keyboard: &ZwpVirtualKeyboardV1, _: &KeyboardData) {
        let typed = state.input_methods.keyboards.remove(&keyboard.id());
        if let Some(id) = typed.and_then(|k| k.id) {
            state.out.batch(|em| em.destroy("keyboard", &id));
        }
    }
}

impl State {
    /// Whether one of our windows has the keyboard.
    fn has_keyboard(&self) -> bool {
        self.people.first().is_some_and(|p| !p.focus.is_empty())
    }

    /// Type into something that isn't a Wayland app.
    fn type_elsewhere(&mut self, keyboard: &VirtualKeyboard, key: u32, is_down: bool) {
        let VirtualKeyboard {
            id: Some(id),
            state,
        } = keyboard
        else {
            return;
        };
        let code = code_of(key);
        let Some(name) = key_name(state.key_get_one_sym(code)) else {
            return;
        };
        let mut props = vec![Prop::val("key", name)];
        let code = code_name(code).unwrap_or("Unidentified");
        props.push(Prop::val("code", code));
        let text = state.key_get_utf8(code_of(key));
        if is_down && !text.is_empty() && !text.chars().any(char::is_control) {
            props.push(Prop::val("text", text));
        }
        let mods = state.serialize_mods(xkb::STATE_MODS_EFFECTIVE);
        for (bit, name) in [
            (SHIFT, "mod-shift"),
            (CONTROL, "mod-ctrl"),
            (ALT, "mod-alt"),
            (META, "mod-meta"),
        ] {
            if mods & bit != 0 {
                props.push(Prop::flag(name));
            }
        }
        let kind = if is_down { "keydown" } else { "keyup" };
        self.out.message(kind, id, &props);
    }
}

fn code_of(key: u32) -> Keycode {
    Keycode::new(key + 8)
}

/// The file may be shorter than the client says, or change at any time.
fn read(fd: OwnedFd, size: u32) -> std::io::Result<String> {
    if size > MOST_KEYMAP {
        return Err(std::io::ErrorKind::FileTooLarge.into());
    }
    let mut text = vec![0; size as usize];
    std::fs::File::from(fd).read_exact_at(&mut text, 0)?;
    let end = text.iter().position(|b| *b == 0).unwrap_or(text.len());
    text.truncate(end);
    String::from_utf8(text).map_err(|_| std::io::ErrorKind::InvalidData.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_become_characters() {
        assert_eq!(chars_in("日本a".chars(), 6), 2);
        assert_eq!(chars_in("日本a".chars(), 7), 3);
        assert_eq!(chars_in("日本a".chars(), 100), 3);
        assert_eq!(chars_in("日本a".chars(), 4), 1, "not half of one");
    }

    #[test]
    fn keymaps_are_not_longer_than_their_file() {
        let map = "xkb_keymap {}\0";
        let file = |size| {
            let name = std::ffi::CString::new("test").unwrap();
            // SAFETY: The name ends with 0, and nobody else has the file.
            let file = unsafe {
                let fd = libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC);
                <std::fs::File as std::os::fd::FromRawFd>::from_raw_fd(fd)
            };
            file.write_all_at(map.as_bytes(), 0).unwrap();
            read(file.into(), size)
        };
        assert_eq!(file(map.len() as u32).unwrap(), "xkb_keymap {}");
        assert_eq!(file(0).unwrap(), "");
        assert!(file(4096).is_err());
        assert!(file(u32::MAX).is_err());
    }

    #[test]
    fn long_text_is_shortened() {
        let long = "é".repeat(5000);
        let props = [Prop::val("before", &*long), Prop::val("after", &*long)];
        let context = Context::from_props(&props);
        assert_eq!(context.before.len(), MOST_TEXT);
        assert_eq!(context.after.len(), MOST_TEXT);
    }
}

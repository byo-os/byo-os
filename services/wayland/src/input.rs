//! Pointers and keyboards. Each seat is one for the clients, too.
//!
//! Events come from the `input` view of a window. It covers all of its surfaces, so which of
//! them it is about is found out here.

use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use byo::Prop;
use byo::protocol::EventKind;
use smithay::backend::input::{Axis, AxisSource, ButtonState, KeyState};
use smithay::input::Seat;
use smithay::input::SeatHandler as _;
use smithay::input::keyboard::{
    FilterResult, KeyboardHandle, KeyboardTarget, Keycode, KeysymHandle, ModifiersState,
    xkb::{self, Keymap},
};
use smithay::input::pointer::{
    AxisFrame, ButtonEvent, CursorImageAttributes, CursorImageStatus, MotionEvent, PointerHandle,
    RelativeMotionEvent,
};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{IsAlive, Logical, Point, SERIAL_COUNTER, Serial};
use smithay::wayland::compositor::with_states;
use smithay::wayland::seat::WaylandFocus;
use smithay::xwayland::X11Surface;

use crate::content::Content;
use crate::drag::Drag;
use crate::keys::{Meanings, keycode, symbol};
use crate::out::{flag, number, prop};
use crate::root::{FAR, Role};
use crate::state::{State, local, now};
use byo_kit::mac_keys;

/// How often a key repeats in a second.
const REPEAT_RATE: i32 = 30;

/// Milliseconds until a key repeats, until we have seen one do that.
const REPEAT_DELAY: i32 = 660;

/// How many milliseconds later clients should begin, so that an input method that wants the
/// key can still take it from them.
const REPEAT_LATER: i32 = 40;

/// Pixels that the compositor scrolls for one step of a wheel.
const WHEEL_STEP: f64 = 20.0;

/// The same, as clients expect it.
const CLIENT_WHEEL_STEP: f64 = 15.0;

/// How long apps have to find out what a key means, before that changes.
const TYPING: Duration = Duration::from_millis(50);

/// What has the keyboard.
#[derive(Debug, Clone, PartialEq)]
pub enum Focus {
    Wayland(WlSurface),
    X11(X11Surface),
}

pub struct Person {
    pub name: String,
    pub seat: Seat<State>,
    pub pointer: PointerHandle<State>,
    pub keyboard: KeyboardHandle<State>,
    /// Whether they are told to repeat keys.
    clients_repeat: bool,
    /// Keys that are pressed, and what apps got instead, by code
    replaced: HashMap<String, String>,
    /// Whether AltGr is pressed.
    alt_gr: bool,
    /// Milliseconds until they do.
    repeat_delay: i32,
    /// The last key, and when it was pressed.
    last_key: Option<(Keycode, Instant)>,
    /// Text that there are no keys for right now.
    to_type: VecDeque<char>,
    /// The keymap without what was learned.
    keymap: Keymap,
    meanings: Meanings,
    /// The window that has the keyboard, which is the last one. Launchers take it from
    /// others only for a while.
    pub focus: Vec<String>,
    /// The surface that has it. The keyboard can't be asked while it changes.
    focused: Option<WlSurface>,
    /// Menus that are open, the last one on top.
    pub menus: Vec<String>,
    cursor: CursorImageStatus,
    /// The window that the pointer is over.
    pub hover: Option<String>,
    /// The window that their pointer is locked in.
    pub locked: Option<String>,
    pub buttons: Vec<u32>,
    /// Of the first button that is down.
    pressed: Serial,
    /// The window or menu whose view gets the pointer until that is released
    capture: String,
    /// That is gone, so it could be released where we don't get to know.
    lost_capture: bool,
    pub last: Point<f64, Logical>,
    pub last_on_body: Point<f64, Logical>,
    pub drag: Option<Drag>,
    /// A button that was released to drop something, which its app doesn't know yet.
    dropping: Option<u32>,
}

impl Person {
    /// Tell clients whether and when to repeat keys.
    fn send_repeats(&self) {
        let rate = if self.clients_repeat { REPEAT_RATE } else { 0 };
        self.keyboard.change_repeat_info(rate, self.repeat_delay);
    }

    /// The compositor has repeated a key for the first time after a while, which someone
    /// may have chosen.
    fn learn_delay(&mut self, after: Duration) {
        let delay = (after.as_millis() as i32 + REPEAT_LATER).clamp(100, 3000);
        if (delay - self.repeat_delay).abs() > REPEAT_LATER / 2 {
            self.repeat_delay = delay;
            self.send_repeats();
        }
    }

    pub fn is_dragging_over_ours(&self) -> bool {
        self.drag.as_ref().is_some_and(|d| d.is_over_ours)
    }

    /// Whether they hold a button of the pointer down.
    /// Whether something is pressed, and what it was pressed on is gone, so nobody says when it is released elsewhere
    fn is_loose(&self) -> bool {
        self.lost_capture || self.drag.as_ref().is_some_and(|d| d.is_loose)
    }

    pub fn is_pressing(&self) -> bool {
        !self.buttons.is_empty()
    }

    pub fn set_cursor(&mut self, cursor: CursorImageStatus) {
        self.cursor = cursor;
    }
}

/// What to say about an event.
#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub struct Answer {
    pub handled: bool,
    pub capture: bool,
    /// What would happen to what is dragged.
    pub action: Option<&'static str>,
}

impl From<bool> for Answer {
    fn from(handled: bool) -> Self {
        Self {
            handled,
            capture: false,
            action: None,
        }
    }
}

pub fn millis() -> u32 {
    now().as_millis() as u32
}

/// Linux' number for a button of the pointer.
fn button_code(button: &str) -> Option<u32> {
    match button {
        "0" => Some(0x110),
        "1" => Some(0x112),
        "2" => Some(0x111),
        "3" => Some(0x113),
        "4" => Some(0x114),
        _ => None,
    }
}

impl State {
    /// The index of a person, who may be new.
    pub fn person(&mut self, name: &str) -> usize {
        if let Some(index) = self.people.iter().position(|p| p.name == name) {
            return index;
        }
        let local = local(name).to_owned();
        let mut seat = self.seats.new_wl_seat(&self.display, local);
        let pointer = seat.add_pointer();
        // The layout is the one in the environment, as for the compositor.
        let keyboard = seat.add_keyboard(Default::default(), REPEAT_DELAY, REPEAT_RATE);
        let keyboard = keyboard.expect("there is a default keymap");
        let keymap = {
            let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
            let flags = xkb::KEYMAP_COMPILE_NO_FLAGS;
            Keymap::new_from_names(&context, "", "", "", "", None, flags)
        };
        let keymap = keymap.expect("there is a default keymap");
        self.people.push(Person {
            name: name.to_owned(),
            seat,
            pointer,
            keyboard,
            clients_repeat: true,
            alt_gr: false,
            replaced: HashMap::new(),
            repeat_delay: REPEAT_DELAY,
            last_key: None,
            to_type: VecDeque::new(),
            meanings: Meanings::new(&keymap),
            keymap,
            focus: Vec::new(),
            focused: None,
            menus: Vec::new(),
            cursor: CursorImageStatus::default_named(),
            hover: None,
            locked: None,
            buttons: Vec::new(),
            pressed: SERIAL_COUNTER.next_serial(),
            capture: String::new(),
            lost_capture: false,
            last: Point::default(),
            last_on_body: Point::default(),
            drag: None,
            dropping: None,
        });
        let index = self.people.len() - 1;
        // Most keyboards that have a number pad use it for numbers.
        let mods = ModifiersState {
            num_lock: true,
            ..Default::default()
        };
        self.people[index].keyboard.set_modifier_state(mods);
        index
    }

    /// Something happened to a part of a window: `w3-input`.
    pub fn event(&mut self, kind: &EventKind, target: &str, props: &[Prop]) -> Answer {
        if matches!(kind, EventKind::DragTarget | EventKind::DragEnd) {
            return self.lent_event(kind, local(target), props);
        }
        let Some((id, part)) = local(target).rsplit_once('-') else {
            return self.window_event(kind, local(target), props);
        };
        if self.root(id).is_none() {
            return false.into();
        }
        let who = self.person(prop(props, "seat").unwrap_or("compositor:seat"));
        match kind {
            EventKind::PointerDown | EventKind::PointerUp | EventKind::PointerMove => {
                self.pointer(who, kind, id, part, props)
            }
            EventKind::DragOver => self.dragged_over(who, id, props),
            EventKind::DragLeave | EventKind::Drop => self.drag_ended_over(kind, props),
            EventKind::Scroll => {
                self.scroll(who, props);
                true.into()
            }
            EventKind::PointerLeave => {
                if self.people[who].buttons.is_empty() {
                    self.leave(who);
                }
                false.into()
            }
            EventKind::LostPointerCapture => {
                // Losing the capture isn't about any seat.
                for who in 0..self.people.len() {
                    let person = &self.people[who];
                    // It also comes after a release.
                    if person.is_pressing() && person.hover.as_deref() == Some(id) {
                        self.let_go(who);
                    }
                }
                true.into()
            }
            EventKind::Focus => {
                let is_over = self.root(id).is_some_and(|r| r.is_focus_over());
                if self.people[who].focus.last().is_some_and(|f| f == id) {
                    // The compositor is another one, and won't say which keys were released.
                    self.release_keys(who);
                }
                let focus = &mut self.people[who].focus;
                if !is_over {
                    focus.clear();
                }
                focus.retain(|f| f != id);
                focus.push(id.to_owned());
                let has_others_menu =
                    (self.people[who].menus.iter()).any(|m| self.window_of(m) != id);
                match has_others_menu {
                    true => self.dismiss(who),
                    false => self.update_focus(who),
                }
                true.into()
            }
            EventKind::Blur => {
                self.people[who].focus.retain(|f| f != id);
                self.update_focus(who);
                true.into()
            }
            EventKind::KeyDown => self.key_pressed(who, props).into(),
            EventKind::KeyUp => self.key_released(who, props).into(),
            EventKind::TextInput => {
                self.insert_text(who, props);
                true.into()
            }
            EventKind::Composition => {
                self.compose(who, props);
                true.into()
            }
            _ => false.into(),
        }
    }

    fn window_event(&mut self, kind: &EventKind, id: &str, props: &[Prop]) -> Answer {
        match (kind, id) {
            (EventKind::Resize, "screen") => self.set_screen(props),
            (EventKind::Other(name), id) => match name.as_ref() {
                "configure" => self.configure(id, props),
                "activate" if self.root(id).is_some() => {
                    let seat = prop(props, "seat").map(|s| Prop::val("seat", s));
                    let seat: Vec<_> = seat.into_iter().collect();
                    self.out.message("focus", &format!("{id}-input"), &seat);
                }
                "close" => self.close(id),
                _ => return false.into(),
            },
            _ => return false.into(),
        }
        true.into()
    }

    // -- Pointers ----------------------------------------------------------------

    fn pointer(
        &mut self,
        who: usize,
        kind: &EventKind,
        id: &str,
        part: &str,
        props: &[Prop],
    ) -> Answer {
        if kind == &EventKind::PointerDown {
            self.release_dropped(who);
        }
        let point = |x, y| {
            let point = number(props, x).zip(number(props, y));
            Point::<f64, Logical>::from(point.unwrap_or_default())
        };
        let at = point("client-x", "client-y");
        let on_view = point("x", "y");
        // Where the window is on the screen, and what is below the pointer.
        let root = self.roots.iter().find(|r| r.id == id).expect("it is there");
        let is_outside = part == "outside";
        let on_body = match is_outside {
            true => on_view - Point::from((FAR, FAR)),
            false => on_view + root.input.loc,
        };
        let mut origin = at - on_body;
        let mut hit = None;
        let mut next = Some(root);
        while let Some(root) = next {
            hit = root
                .hit(at - origin)
                .map(|(surface, loc)| (surface, origin + loc, root));
            if hit.is_some() || !is_outside {
                break;
            }
            // The menu's parents get events, too.
            origin -= root.at;
            let parent = root.parent.as_ref().filter(|_| root.is_popup());
            next = parent.and_then(|p| self.roots.iter().find(|r| r.id == *p));
        }
        let mut hit = hit.map(|(surface, loc, root)| (surface, loc, root.id.clone()));
        let is_loose = self.people[who].is_loose();
        // `buttons` is only there if there are any.
        let is_up = number(props, "buttons").unwrap_or(0.0) == 0.0;
        if is_loose && kind == &EventKind::PointerMove && is_up {
            // It was dropped where we don't get to know.
            self.let_go(who);
        }
        let is_dragging = self.people[who].drag.is_some();
        // An X11 app with an open menu gets all clicks, to close it.
        let is_x11 = |id: &str| self.roots.iter().any(|r| r.id == id && r.is_x11());
        let is_outside_x11_menu = is_outside && is_x11(id);
        if is_dragging {
            hit = self.surface_below(at, |r| !self.is_dragged(who, r));
            hit = hit.filter(|_| !self.is_over_others(who));
        } else if is_outside_x11_menu {
            let menu = self.roots.iter().find(|r| r.id == id);
            let menu = menu.map(|r| (r.surface.clone(), at - on_body, r.id.clone()));
            hit = self.surface_at(at).filter(|h| is_x11(&h.2)).or(menu);
        }

        let is_locked = hit.as_ref().is_some_and(|(s, ..)| self.is_locked(who, s));
        let person = &mut self.people[who];
        let pointer = person.pointer.clone();
        let mut moved = at - std::mem::replace(&mut person.last, at);
        if number(props, "movement-x").is_some() {
            moved = point("movement-x", "movement-y");
        }
        person.last_on_body = on_body;
        let over = hit.as_ref().map(|(.., id)| id.clone());
        let is_new = person.buttons.is_empty() && over.is_some() && over != person.hover;
        if is_new {
            person.hover = over;
        }
        let over = hit.as_ref().map(|(.., id)| id.clone());
        let focus = hit.map(|(surface, loc, _)| (surface, loc));
        let has_focus = focus.is_some();
        if moved != Point::default() {
            let motion = RelativeMotionEvent {
                delta: moved,
                delta_unaccel: moved,
                utime: now().as_micros() as u64,
            };
            pointer.relative_motion(self, focus.clone(), &motion);
        }
        let motion = MotionEvent {
            location: at,
            serial: SERIAL_COUNTER.next_serial(),
            time: millis(),
        };
        // What was dropped can't go anywhere else.
        if !is_locked && self.people[who].dropping.is_none() {
            pointer.motion(self, focus, &motion);
        }
        if is_new {
            self.show_cursor(who);
        }
        if let Some(drag) = &mut self.people[who].drag {
            drag.is_over_ours = over.is_some();
        }
        if is_dragging {
            self.show_drag(who);
            self.move_dragged(who);
            self.drag_over_x11(who, over.as_deref());
        }

        self.drag_from_x11(who, at);

        let button = prop(props, "button").and_then(button_code);
        let mut answer = Answer::from(has_focus || !self.people[who].buttons.is_empty());
        if is_loose && self.people[who].is_pressing() {
            let person = &mut self.people[who];
            person.lost_capture = false;
            person.capture = id.to_owned();
            answer.capture = true;
            if let Some(drag) = &mut person.drag {
                drag.is_loose = false;
                person.hover = Some(id.to_owned());
            }
        }
        match (kind, button) {
            (EventKind::PointerDown, _) if !has_focus && is_outside => {
                // Close the menus.
                self.dismiss(who);
                answer.handled = true;
            }
            (EventKind::PointerDown, Some(button)) if has_focus => {
                let is_first = !self.people[who].is_pressing();
                if is_first && let Some(xdnd) = &mut self.x11.xdnd {
                    // The last one should have ended when the button was released.
                    let _ = xdnd.abort_incoming(who);
                }
                self.people[who].buttons.push(button);
                let serial = self.button(&pointer, button, ButtonState::Pressed);
                if is_first {
                    self.people[who].pressed = serial;
                    self.people[who].capture = id.to_owned();
                }
                answer.capture = true;
            }
            (EventKind::PointerUp, Some(button)) => {
                let buttons = &mut self.people[who].buttons;
                if buttons.contains(&button) {
                    buttons.retain(|b| *b != button);
                    let is_dropped = is_dragging && buttons.is_empty();
                    let is_over_ours = over.is_some();
                    if is_dropped
                        && (self.drop_elsewhere(who, is_over_ours) || self.drop_on_x11(who))
                    {
                        self.people[who].dropping = Some(button);
                    } else {
                        self.button(&pointer, button, ButtonState::Released);
                    }
                    answer.handled = true;
                }
                // If it stays open anyway, it shouldn't be in the way.
                if is_outside_x11_menu && let Some(root) = self.root(id) {
                    root.is_menu = false;
                    self.out
                        .batch(|em| em.destroy("view", &format!("{id}-outside")));
                    self.refresh(id);
                }
            }
            _ => {}
        }
        pointer.frame(self);
        answer
    }

    fn button(&mut self, pointer: &PointerHandle<Self>, button: u32, state: ButtonState) -> Serial {
        let serial = SERIAL_COUNTER.next_serial();
        let event = ButtonEvent {
            serial,
            time: millis(),
            button,
            state,
        };
        pointer.button(self, &event);
        serial
    }

    /// The app has written what was dropped.
    pub fn release_dropped(&mut self, who: usize) {
        if let Some(button) = self.people[who].dropping.take() {
            let pointer = self.people[who].pointer.clone();
            self.button(&pointer, button, ButtonState::Released);
            pointer.frame(self);
        }
    }

    /// The pointer isn't over any of our windows.
    fn leave(&mut self, who: usize) {
        let pointer = self.people[who].pointer.clone();
        self.people[who].hover = None;
        let motion = MotionEvent {
            location: self.people[who].last,
            serial: SERIAL_COUNTER.next_serial(),
            time: millis(),
        };
        pointer.motion(self, None, &motion);
        pointer.frame(self);
    }

    /// Someone else has taken over what is being dragged.
    fn let_go(&mut self, who: usize) {
        self.release_dropped(who);
        self.people[who].lost_capture = false;
        let buttons = std::mem::take(&mut self.people[who].buttons);
        if buttons.is_empty() {
            return;
        }
        self.end_drag(who);
        if let Some(xdnd) = &mut self.x11.xdnd {
            // It fails if there is no Xwayland any more.
            let _ = xdnd.leave(who);
            let _ = xdnd.abort_incoming(who);
        }
        // Without a place, nothing can be dropped there.
        self.leave(who);
        let pointer = self.people[who].pointer.clone();
        pointer.unset_grab(self, SERIAL_COUNTER.next_serial(), millis());
        self.leave(who);
        // Nobody gets these, but the pointer has to know.
        for button in buttons {
            self.button(&pointer, button, ButtonState::Released);
        }
    }

    fn scroll(&mut self, who: usize, props: &[Prop]) {
        // The compositor says how far the content moves, and Wayland how far the view does.
        let delta = |name| number(props, name).map_or(0.0, |delta| -delta);
        let (x, y) = (delta("delta-x"), delta("delta-y"));
        let mut frame = AxisFrame::new(millis());
        let is_step = |v: f64| (v / WHEEL_STEP).fract() == 0.0;
        let is_wheel = is_step(x) && is_step(y);
        frame = frame.source(if is_wheel {
            AxisSource::Wheel
        } else {
            AxisSource::Continuous
        });
        for (axis, value) in [(Axis::Horizontal, x), (Axis::Vertical, y)] {
            if value == 0.0 {
                continue;
            }
            if is_wheel {
                let steps = value / WHEEL_STEP;
                frame = frame.v120(axis, (steps * 120.0) as i32);
                frame = frame.value(axis, steps * CLIENT_WHEEL_STEP);
            } else {
                frame = frame.value(axis, value);
            }
        }
        let pointer = self.people[who].pointer.clone();
        pointer.axis(self, frame);
        pointer.frame(self);
    }

    pub fn set_cursor(&mut self, seat: &Seat<Self>, cursor: CursorImageStatus) {
        let Some(who) = self.people.iter().position(|p| p.seat == *seat) else {
            return;
        };
        self.people[who].cursor = cursor;
        self.show_cursor(who);
    }

    /// A surface that may be someone's cursor has a new picture.
    pub fn cursor_changed(&mut self, surface: &WlSurface) {
        self.out
            .batch(|em| Content::of(surface, |c| c.write_buffer(em)));
        let callbacks = Content::of(surface, |c| std::mem::take(&mut c.callbacks));
        self.finish_soon(callbacks);
        for who in 0..self.people.len() {
            if self.people[who].cursor == CursorImageStatus::Surface(surface.clone()) {
                self.show_cursor(who);
            }
        }
    }

    fn show_cursor(&mut self, who: usize) {
        let person = &self.people[who];
        let cursor = match &person.cursor {
            CursorImageStatus::Hidden => "none".to_owned(),
            CursorImageStatus::Named(icon) => icon.name().to_owned(),
            CursorImageStatus::Surface(surface) if surface.is_alive() => {
                let hotspot = with_states(surface, |states| {
                    let data = states
                        .data_map
                        .get::<std::sync::Mutex<CursorImageAttributes>>();
                    let hotspot = data.and_then(|d| d.lock().ok().map(|d| d.hotspot));
                    hotspot.unwrap_or_default()
                });
                let cursor = Content::of(surface, |c| c.cursor((hotspot.x, hotspot.y)));
                cursor.unwrap_or_else(|| "none".to_owned())
            }
            CursorImageStatus::Surface(_) => "default".to_owned(),
        };
        let Some(id) = person.hover.clone() else {
            return;
        };
        if let Some(root) = self.root(&id)
            && root.cursor != cursor
        {
            root.cursor = cursor;
            self.refresh(&id);
        }
    }

    // -- Menus -------------------------------------------------------------------

    /// The window that a menu belongs to, or the window itself.
    pub fn window_of<'a>(&'a self, id: &'a str) -> &'a str {
        let mut id = id;
        while let Some(root) = self.roots.iter().find(|r| r.id == id && r.is_popup())
            && let Some(parent) = &root.parent
        {
            id = parent;
        }
        id
    }

    /// Whether someone is using a client now. Others don't get to take the keyboard.
    pub fn is_in_use(&self, client: &ClientId) -> bool {
        self.people.iter().any(|person| {
            let hover = person.hover.as_ref();
            let hover = hover.and_then(|id| self.roots.iter().find(|r| r.id == *id));
            let surfaces = [person.focused.as_ref(), hover.map(|r| &r.surface)];
            let mut clients = surfaces.into_iter().flatten().filter_map(|s| s.client());
            clients.any(|c| c.id() == *client)
        })
    }

    /// Close all menus of someone.
    pub fn dismiss(&mut self, who: usize) {
        for id in std::mem::take(&mut self.people[who].menus)
            .into_iter()
            .rev()
        {
            if let Some(Role::Popup(popup)) = self.root(&id).map(|r| &r.role) {
                popup.send_popup_done();
            }
        }
        self.update_focus(who);
    }

    /// A window or popup is gone.
    pub fn forget_root(&mut self, id: &str) {
        for who in 0..self.people.len() {
            let person = &mut self.people[who];
            person.menus.retain(|m| m != id);
            person.focus.retain(|f| f != id);
            // Such as a menu that closes because someone presses next to it
            person.lost_capture |= person.is_pressing() && person.capture == id;
            if person.hover.as_deref() == Some(id) {
                let is_pressing = person.is_pressing();
                match &mut person.drag {
                    // Moving the only tab of a window somewhere else closes the window.
                    Some(drag) if is_pressing => drag.is_loose = true,
                    _ => self.let_go(who),
                }
                self.people[who].hover = None;
            }
            self.update_focus(who);
        }
    }

    // -- Keyboards ---------------------------------------------------------------

    /// Give the keyboard to whatever should have it now.
    pub fn update_focus(&mut self, who: usize) {
        self.mark_focused();
        let person = &self.people[who];
        let id = person
            .focus
            .last()
            .map(|id| person.menus.last().unwrap_or(id));
        let root = id.and_then(|id| self.roots.iter().find(|r| r.id == *id));
        let focus = root.map(|r| match &r.role {
            Role::X11(window) => Focus::X11(window.clone()),
            _ => Focus::Wayland(r.surface.clone()),
        });
        let keyboard = person.keyboard.clone();
        if keyboard.current_focus() == focus {
            return;
        }
        let is_gone = focus.is_none();
        // GTK starts a drag with the last serial that it has got, but only that of the button is
        // valid. So a click that also gives the window the focus can't have two.
        let serial = match person.is_pressing() {
            true => person.pressed,
            false => SERIAL_COUNTER.next_serial(),
        };
        keyboard.set_focus(self, focus, serial);
        if is_gone {
            // Smithay doesn't say so then.
            let seat = self.people[who].seat.clone();
            self.focus_changed(&seat, None);
            // Their releases go elsewhere.
            self.release_keys(who);
        }
    }

    fn release_keys(&mut self, who: usize) {
        for key in self.people[who].keyboard.pressed_keys() {
            self.press(who, key, KeyState::Released);
        }
    }

    /// Say which windows have the focus.
    fn mark_focused(&mut self) {
        let mut changed = Vec::new();
        for root in &mut self.roots {
            let people = self.people.iter();
            let people = people.filter(|p| p.focus.last() == Some(&root.id));
            let seats: Vec<_> = people.map(|p| p.name.as_str()).collect();
            let seats = seats.join(" ");
            if root.focused_by != seats {
                root.focused_by = seats;
                changed.push(root.id.clone());
            }
        }
        changed.iter().for_each(|id| self.refresh(id));
    }

    pub fn press_and_release(&mut self, who: usize, key: Keycode) {
        self.press(who, key, KeyState::Pressed);
        self.press(who, key, KeyState::Released);
    }

    fn press(&mut self, who: usize, key: Keycode, state: KeyState) {
        let keyboard = self.people[who].keyboard.clone();
        let serial = SERIAL_COUNTER.next_serial();
        let forward =
            |_: &mut Self, _: &ModifiersState, _: KeysymHandle<'_>| FilterResult::<()>::Forward;
        keyboard.input(self, key, state, serial, millis(), forward);
    }

    fn set_modifiers(&mut self, who: usize, mods: ModifiersState) {
        let person = &self.people[who];
        let (keyboard, seat) = (person.keyboard.clone(), person.seat.clone());
        if keyboard.set_modifier_state(mods) != 0
            && let Some(focus) = keyboard.current_focus()
        {
            let mods = keyboard.modifier_state();
            focus.modifiers(&seat, self, mods, SERIAL_COUNTER.next_serial());
        }
    }

    /// The keymap with everything that was learned.
    pub fn keymap(&self, who: usize) -> String {
        let person = &self.people[who];
        person.meanings.apply(&person.keymap)
    }

    /// A key means something else than expected. Returns the new keymap.
    pub fn learn(&mut self, who: usize, key: Keycode, level: u32, meaning: xkb::Keysym) -> String {
        self.people[who].meanings.learn(key, level, meaning);
        self.update_keymap(who);
        self.keymap(who)
    }

    /// Send clients the keymap with everything that was learned.
    fn update_keymap(&mut self, who: usize) {
        let person = &self.people[who];
        let keymap = self.keymap(who);
        let keyboard = person.keyboard.clone();
        let old = keyboard.modifier_state();
        if let Err(e) = keyboard.set_keymap_from_string(self, keymap) {
            tracing::error!("can't change the keymap: {e}");
        }
        // Locks are lost with that.
        let mut mods = keyboard.modifier_state();
        (mods.caps_lock, mods.num_lock) = (old.caps_lock, old.num_lock);
        self.set_modifiers(who, mods);
    }

    /// Apps get other keys if people use those of a Mac.
    fn key_pressed(&mut self, who: usize, props: &[Prop]) -> bool {
        let other = self.has_mac_keys.then(|| {
            let focus = self.people[who].focus.last();
            let app = focus.and_then(|id| self.roots.iter().find(|r| r.id == *id));
            let is_terminal = app.is_some_and(|r| mac_keys::is_terminal(&r.app));
            mac_keys::translate(props, is_terminal)
        });
        let Some(other) = other.flatten() else {
            // It was another one while Command was down.
            let code = prop(props, "code").unwrap_or_default();
            if let Some(old) = self.people[who].replaced.remove(code)
                && old != code
            {
                self.key_up(who, &[Prop::val("code", old)]);
            }
            return self.key_down(who, props);
        };
        let code = prop(props, "code").unwrap_or_default().to_owned();
        let replaced = &mut self.people[who].replaced;
        let old = replaced.insert(code, other.code.clone());
        // It was another one before a modifier was pressed.
        if let Some(old) = old.filter(|o| *o != other.code) {
            self.key_up(who, &[Prop::val("code", old)]);
        }
        self.key_down(who, &other.props())
    }

    fn key_released(&mut self, who: usize, props: &[Prop]) -> bool {
        let code = prop(props, "code").unwrap_or_default();
        let Some(other) = self.people[who].replaced.remove(code) else {
            return self.key_up(who, props);
        };
        let handled = self.key_up(who, &[Prop::val("code", other)]);
        // What was sent instead may have had other modifiers than those that are pressed.
        if matches!(prop(props, "key"), Some("Meta" | "Super")) {
            self.match_modifiers(who, props);
        }
        handled
    }

    fn key_down(&mut self, who: usize, props: &[Prop]) -> bool {
        let key = prop(props, "key").unwrap_or_default();
        let text = prop(props, "text");
        let code = prop(props, "code").and_then(keycode);
        let is_repeated = flag(props, "repeat");
        let person = &mut self.people[who];
        if !is_repeated {
            person.last_key = code.map(|c| (c, Instant::now()));
        } else if let Some((_, since)) = person.last_key.take_if(|k| Some(k.0) == code) {
            person.learn_delay(since.elapsed());
        }
        if is_repeated {
            let pressed = person.keyboard.pressed_keys();
            if let Some(code) = code.filter(|c| pressed.contains(c)) {
                if !person.clients_repeat {
                    self.press(who, code, KeyState::Released);
                    self.press(who, code, KeyState::Pressed);
                }
                return true;
            }
        }
        let is_modifier = matches!(
            key,
            "Shift" | "Control" | "Alt" | "AltGraph" | "Meta" | "Super" | "CapsLock" | "NumLock"
        );
        if key == "AltGraph" {
            self.people[who].alt_gr = true;
            let is_known =
                code.is_some_and(|c| self.meaning(who, c) == xkb::Keysym::ISO_Level3_Shift);
            if !is_known {
                // It would be another Alt. We type what it leads to by ourselves.
                return true;
            }
        }
        if !is_modifier {
            self.match_modifiers(who, props);
        }
        let wanted = symbol(key);
        let has_other_text = text.is_some_and(|t| t != key && !t.chars().all(char::is_control));
        let Some(code) = code.filter(|_| !has_other_text) else {
            // Something that no key does. Dead keys and AltGr can lead to that.
            if let Some(text) = text.filter(|t| !t.is_empty()) {
                self.type_text(who, text);
                return true;
            }
            return false;
        };
        // The text that dead keys lead to comes with the next key. If they lead to nothing,
        // that has no meaning.
        let is_composing = key == "Dead"
            || (key == "Unidentified" && xkb::keysym_to_utf32(self.meaning(who, code)) >= 0x20);
        if is_composing {
            return true;
        }
        let Some(wanted) = wanted.filter(|_| !is_modifier) else {
            self.press(who, code, KeyState::Pressed);
            return true;
        };
        let differs = |a: xkb::Keysym| xkb::keysym_to_utf32(a) != xkb::keysym_to_utf32(wanted);
        if !differs(self.meaning(who, code)) {
            self.press(who, code, KeyState::Pressed);
            return true;
        }
        let mut mods = self.people[who].keyboard.modifier_state();
        if prop(props, "code").is_some_and(|c| c.starts_with("Numpad")) {
            mods.num_lock = !mods.num_lock;
            self.set_modifiers(who, mods);
        } else {
            // It may only be Caps Lock that we haven't heard of.
            mods.caps_lock = !mods.caps_lock;
            self.set_modifiers(who, mods);
            if differs(self.meaning(who, code)) {
                mods.caps_lock = !mods.caps_lock;
                self.set_modifiers(who, mods);
            }
        }
        if differs(self.meaning(who, code)) {
            if self.people[who].alt_gr || mods.iso_level3_shift || mods.alt {
                if let Some(text) = text.filter(|t| !t.is_empty()) {
                    self.type_text(who, text);
                    return true;
                }
            } else {
                let is_upper = mods.shift;
                self.people[who]
                    .meanings
                    .learn(code, is_upper as u32, wanted);
                self.update_keymap(who);
            }
        }
        self.press(who, code, KeyState::Pressed);
        true
    }

    /// What a key means now.
    fn meaning(&mut self, who: usize, key: Keycode) -> xkb::Keysym {
        let keyboard = self.people[who].keyboard.clone();
        keyboard.with_xkb_state(self, |context| {
            let xkb = context
                .xkb()
                .lock()
                .expect("nobody panics while they have it");
            // SAFETY: No reference to it is kept.
            unsafe { xkb.state() }.key_get_one_sym(key)
        })
    }

    fn key_up(&mut self, who: usize, props: &[Prop]) -> bool {
        if prop(props, "key") == Some("AltGraph") {
            self.people[who].alt_gr = false;
        }
        let Some(code) = prop(props, "code").and_then(keycode) else {
            return false;
        };
        let keyboard = &self.people[who].keyboard;
        if !keyboard.pressed_keys().contains(&code) {
            return false;
        }
        self.press(who, code, KeyState::Released);
        true
    }

    /// Modifiers may have been pressed or released while something else had the focus.
    fn match_modifiers(&mut self, who: usize, props: &[Prop]) {
        let mut mods = self.people[who].keyboard.modifier_state();
        let old = mods;
        mods.shift = flag(props, "mod-shift");
        mods.ctrl = flag(props, "mod-ctrl");
        mods.alt = flag(props, "mod-alt") && !mods.iso_level3_shift;
        mods.logo = flag(props, "mod-meta");
        if mods != old {
            self.set_modifiers(who, mods);
        }
    }

    /// Type what there may be no key for.
    fn type_text(&mut self, who: usize, text: &str) {
        let is_typing = !self.people[who].to_type.is_empty();
        self.people[who].to_type.extend(text.chars());
        if !is_typing {
            self.type_some(who);
        }
    }

    /// Type as much as there are keys for at once.
    fn type_some(&mut self, who: usize) {
        let mods = self.people[who].keyboard.modifier_state();
        let none = ModifiersState {
            caps_lock: false,
            num_lock: mods.num_lock,
            ..Default::default()
        };
        self.set_modifiers(who, none);
        let mut keys = Vec::new();
        let mut is_new = false;
        let person = &mut self.people[who];
        while let Some(c) = person.to_type.front() {
            match person.meanings.key_for(*c, &keys) {
                Some((key, learned)) => {
                    is_new |= learned;
                    keys.push(key);
                }
                None if keys.is_empty() => {}
                None => break,
            }
            person.to_type.pop_front();
        }
        if is_new {
            self.update_keymap(who);
        }
        for key in keys {
            self.press(who, key, KeyState::Pressed);
            self.press(who, key, KeyState::Released);
        }
        self.set_modifiers(who, mods);
        if self.people[who].to_type.is_empty() {
            return;
        }
        // X11 apps only look at what a key means when they get to it. It shouldn't be
        // something else by then.
        let timer = Timer::from_duration(TYPING);
        let result = self.handle.insert_source(timer, move |_, _, state| {
            state.type_some(who);
            TimeoutAction::Drop
        });
        if let Err(e) = result {
            tracing::warn!("can't wait: {e}");
            self.people[who].to_type.clear();
        }
    }

    // -- Text --------------------------------------------------------------------

    fn text_input(&self, who: usize) -> Option<&crate::text_input::TextInput> {
        let seat = &self.people[who].seat;
        let mut inputs = self.text_inputs.iter();
        inputs.find(|i| i.surface().is_some() && i.field.is_enabled && seat.owns(&i.seat))
    }

    fn insert_text(&mut self, who: usize, props: &[Prop]) {
        let text = prop(props, "text").unwrap_or_default();
        let count = |name| number(props, name).unwrap_or(0.0) as usize;
        let (before, after) = (count("delete-before"), count("delete-after"));
        if let Some(input) = self.text_input(who) {
            input.insert(text, before, after);
            return;
        }
        for (name, count) in [("Backspace", before), ("Delete", after)] {
            let key = keycode(name).expect("it is one");
            for _ in 0..count {
                self.press(who, key, KeyState::Pressed);
                self.press(who, key, KeyState::Released);
            }
        }
        self.type_text(who, text);
    }

    fn compose(&mut self, who: usize, props: &[Prop]) {
        let text = prop(props, "text").unwrap_or_default();
        let cursor = number(props, "cursor").map(|c| c as usize);
        if let Some(input) = self.text_input(who) {
            input.compose(text, cursor);
        }
    }

    pub fn set_focused(&mut self, seat: &Seat<Self>, surface: Option<WlSurface>) {
        if let Some(person) = self.people.iter_mut().find(|p| p.seat == *seat) {
            person.focused = surface;
        }
        self.update_text_inputs();
    }

    /// Tell clients whose text field gets text now.
    pub fn update_text_inputs(&mut self) {
        for person in &self.people {
            for input in &mut self.text_inputs {
                if person.seat.owns(&input.seat) {
                    input.set_focus(person.focused.as_ref());
                }
            }
        }
    }

    /// Clients repeat keys that are held by themselves. But an input method may want such a
    /// key after a while, so in text fields it is done here, for as long as it doesn't.
    /// This can't be done while the focus changes, as Smithay would wait for itself.
    pub fn update_repeats(&mut self) {
        for who in 0..self.people.len() {
            let clients_repeat = self.text_input(who).is_none();
            let person = &mut self.people[who];
            if std::mem::replace(&mut person.clients_repeat, clients_repeat) != clients_repeat {
                person.send_repeats();
            }
        }
    }

    /// A client has said something about its text field.
    pub fn text_field_changed(&mut self, id: &ObjectId) {
        let mut inputs = self.text_inputs.iter();
        let Some(input) = inputs.find(|i| i.id() == *id) else {
            return;
        };
        let field = input.field.clone();
        let surface = input.surface().cloned();
        let Some(surface) = surface else {
            return;
        };
        let Some(root) = self.root_of(&surface) else {
            return;
        };
        let place = root.surfaces.iter().find(|p| p.surface == surface);
        let place = place.map_or(Point::default(), |p| p.rect.loc.to_i32_round());
        root.caret = field.caret.filter(|_| field.is_enabled).map(|mut caret| {
            caret.loc += place;
            caret
        });
        root.purpose = match (field.is_enabled, field.purpose) {
            (true, "") => "text",
            (true, purpose) => purpose,
            (false, _) => "",
        };
        let id = root.id.clone();
        self.refresh(&id);
        self.ask_contexts(&format!("{}:{id}-input", self.client));
    }

    /// `?text-context`: the text around the caret.
    pub fn text_context(&mut self, target: &str, props: &[Prop]) -> Vec<Prop> {
        let who = self.person(prop(props, "seat").unwrap_or("compositor:seat"));
        let Some(input) = self.text_input(who) else {
            return vec![Prop::val("error", "no-text")];
        };
        let field = &input.field;
        let (start, end) = field.selection();
        let mut answer = vec![
            Prop::val("before", &field.text[..start]),
            Prop::val("selected", &field.text[start..end]),
            Prop::val("after", &field.text[end..]),
        ];
        if field.caret.is_some() {
            let id = target.strip_suffix("-input").unwrap_or(target);
            answer.push(Prop::val("caret", format!("{}:{id}-caret", self.client)));
        }
        answer
    }
}

impl IsAlive for Focus {
    fn alive(&self) -> bool {
        match self {
            Self::Wayland(surface) => surface.alive(),
            Self::X11(window) => window.alive(),
        }
    }
}

impl WaylandFocus for Focus {
    fn wl_surface(&self) -> Option<Cow<'_, WlSurface>> {
        match self {
            Self::Wayland(surface) => Some(Cow::Borrowed(surface)),
            Self::X11(window) => window.wl_surface().map(Cow::Owned),
        }
    }

    fn same_client_as(&self, id: &ObjectId) -> bool {
        self.wl_surface().is_some_and(|s| s.id().same_client_as(id))
    }
}

macro_rules! both {
    ($self:ident, $inner:ident => $e:expr) => {
        match $self {
            Self::Wayland($inner) => $e,
            Self::X11($inner) => $e,
        }
    };
}

impl KeyboardTarget<State> for Focus {
    fn enter(
        &self,
        seat: &Seat<State>,
        state: &mut State,
        keys: Vec<KeysymHandle<'_>>,
        serial: Serial,
    ) {
        both!(self, inner => KeyboardTarget::enter(inner, seat, state, keys, serial))
    }

    fn leave(&self, seat: &Seat<State>, state: &mut State, serial: Serial) {
        both!(self, inner => KeyboardTarget::leave(inner, seat, state, serial))
    }

    fn key(
        &self,
        seat: &Seat<State>,
        state: &mut State,
        key: KeysymHandle<'_>,
        pressed: KeyState,
        serial: Serial,
        time: u32,
    ) {
        both!(self, inner => KeyboardTarget::key(inner, seat, state, key, pressed, serial, time))
    }

    fn modifiers(
        &self,
        seat: &Seat<State>,
        state: &mut State,
        modifiers: ModifiersState,
        serial: Serial,
    ) {
        both!(self, inner => KeyboardTarget::modifiers(inner, seat, state, modifiers, serial))
    }
}

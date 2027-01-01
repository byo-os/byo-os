//! What people do with pointers, fingers and keys, for the engine.
//!
//! All of it is caught on its way down to the widgets. They only get what is for them: buttons and fingers that go down on one. Keys always go
//! to the engine, which knows what has the focus.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use adw::prelude::*;
use byo_compositor::engine::{Input, Phase};
use byo_host_gtk::keys;
use gtk::{gdk, glib, graphene};

use crate::content::Content;
use crate::element::ByoElement;
use crate::{inbox, menus};

/// The last button that went down
#[derive(Clone)]
pub struct Press {
    pub device: gdk::Device,
    pub button: i32,
    /// In the surface, not in the content
    pub place: (f64, f64),
    pub time: u32,
}

/// What is held in a window
pub struct Hands(Rc<Held>);

struct Held {
    content: glib::WeakRef<Content>,
    press: RefCell<Option<Press>>,
    /// Buttons that the engine knows to be down
    buttons: RefCell<Vec<u32>>,
    /// Fingers that the engine knows about
    fingers: RefCell<HashSet<u64>>,
    /// Keys by their numbers, as GTK doesn't say which ones only repeat
    keys: RefCell<HashSet<u32>>,
    /// Fingers are scrolling on a touchpad.
    is_scrolling: Cell<bool>,
    /// How large something was made with two fingers so far
    pinched: Cell<f64>,
}

impl Hands {
    pub fn last_press(&self) -> Option<Press> {
        self.0.press.borrow().clone()
    }

    /// Nothing is held any more.
    pub fn let_go(&self) {
        let Some(window) = self.0.content.upgrade().map(|c| c.id()) else {
            return;
        };
        for finger in self.0.fingers.take() {
            inbox::push(Input::Touch {
                window,
                finger,
                phase: Phase::Cancel,
                x: 0.0,
                y: 0.0,
            });
        }
        for button in self.0.buttons.take() {
            inbox::push(Input::Button {
                window,
                button: button_name(button).to_owned(),
                down: false,
            });
        }
        inbox::push(Input::Leave { window });
    }
}

pub fn listen(window: &adw::Window, content: &Content) -> Hands {
    let held = Rc::new(Held {
        content: content.downgrade(),
        press: RefCell::default(),
        buttons: RefCell::default(),
        fingers: RefCell::default(),
        keys: RefCell::default(),
        is_scrolling: Cell::default(),
        pinched: Cell::new(1.0),
    });
    pointer(content);
    others(content, held.clone());
    typing(window, content, held.clone());
    Hands(held)
}

/// The engine always knows where the pointer is, also over widgets, whose cursor and tooltips it can need.
fn pointer(content: &Content) {
    let motion = gtk::EventControllerMotion::new();
    motion.set_propagation_phase(gtk::PropagationPhase::Capture);
    let window = content.id();
    let moved = move |x: f64, y: f64| {
        // It is over the menu, or what is below doesn't matter as long as that is there.
        if menus::is_open() {
            return;
        }
        inbox::push(Input::Pointer {
            window,
            x: x as f32,
            y: y as f32,
        });
    };
    motion.connect_enter(move |_, x, y| moved(x, y));
    motion.connect_motion(move |_, x, y| moved(x, y));
    motion.connect_leave(move |_| inbox::push(Input::Leave { window }));
    content.add_controller(motion);
}

/// Buttons, scrolling, fingers and pinching
fn others(content: &Content, held: Rc<Held>) {
    let all = gtk::EventControllerLegacy::new();
    all.set_propagation_phase(gtk::PropagationPhase::Capture);
    all.connect_event(move |_, event| {
        let Some(content) = held.content.upgrade() else {
            return glib::Propagation::Proceed;
        };
        // Menus of widgets have a surface of their own, and get all of their events themselves.
        if event.surface() != content.native().and_then(|n| n.surface()) {
            return glib::Propagation::Proceed;
        }
        let is_ours = match event.event_type() {
            gdk::EventType::ButtonPress | gdk::EventType::ButtonRelease => event
                .downcast_ref()
                .is_some_and(|e| button(&content, &held, e)),
            gdk::EventType::Scroll => event
                .downcast_ref()
                .is_some_and(|e| scroll(&content, &held, e)),
            gdk::EventType::TouchBegin
            | gdk::EventType::TouchUpdate
            | gdk::EventType::TouchEnd
            | gdk::EventType::TouchCancel => touch(&content, &held, event),
            gdk::EventType::TouchpadPinch => event
                .downcast_ref()
                .is_some_and(|e| pinch(&content, &held, e)),
            _ => false,
        };
        match is_ours {
            true => glib::Propagation::Stop,
            false => glib::Propagation::Proceed,
        }
    });
    content.add_controller(all);
}

/// Where something happened, in the content
fn place(content: &Content, event: &gdk::Event) -> Option<(f64, f64)> {
    let (x, y) = event.position()?;
    in_content(content, x, y)
}

/// The same for a place in the surface of the window
pub fn in_content(content: &Content, x: f64, y: f64) -> Option<(f64, f64)> {
    let native = content.native()?;
    let (left, top) = native.surface_transform();
    let point = graphene::Point::new((x - left) as f32, (y - top) as f32);
    let point = native.compute_point(content, &point)?;
    Some((f64::from(point.x()), f64::from(point.y())))
}

/// A widget of GTK is there that takes pointers, not only something that the engine has us draw.
fn is_on_widget(content: &Content, (x, y): (f64, f64)) -> bool {
    let picked = content.pick(x, y, gtk::PickFlags::DEFAULT);
    let element = picked.and_then(|p| match p.downcast::<ByoElement>() {
        Ok(element) => Some(element),
        Err(other) => other.ancestor(ByoElement::static_type()).and_downcast(),
    });
    element.is_some_and(|e| e.native_widget().is_some_and(|n| n.takes_pointers()))
}

fn button_name(number: u32) -> &'static str {
    match number {
        1 => "left",
        2 => "middle",
        3 => "right",
        8 => "back",
        9 => "forward",
        _ => "",
    }
}

fn button(content: &Content, held: &Held, event: &gdk::ButtonEvent) -> bool {
    let number = event.button();
    let down = event.event_type() == gdk::EventType::ButtonPress;
    let name = button_name(number);
    let Some(place) = place(content, event) else {
        return false;
    };
    if name.is_empty() {
        return false;
    }
    if down {
        if is_on_widget(content, place) {
            return false;
        }
        held.buttons.borrow_mut().push(number);
        if let (Some(device), Some(place)) = (event.device(), event.position()) {
            held.press.replace(Some(Press {
                device,
                button: number as i32,
                place,
                time: event.time(),
            }));
        }
    } else {
        // What has begun on a widget also ends there.
        let mut buttons = held.buttons.borrow_mut();
        let Some(i) = buttons.iter().position(|b| *b == number) else {
            return false;
        };
        buttons.remove(i);
    }
    let window = content.id();
    inbox::push(Input::Pointer {
        window,
        x: place.0 as f32,
        y: place.1 as f32,
    });
    inbox::push(Input::Button {
        window,
        button: name.to_owned(),
        down,
    });
    true
}

/// Also over widgets: what they are in scrolls.
fn scroll(content: &Content, held: &Held, event: &gdk::ScrollEvent) -> bool {
    let (x, y) = match event.direction() {
        gdk::ScrollDirection::Up => (0.0, -1.0),
        gdk::ScrollDirection::Down => (0.0, 1.0),
        gdk::ScrollDirection::Left => (-1.0, 0.0),
        gdk::ScrollDirection::Right => (1.0, 0.0),
        _ => event.deltas(),
    };
    let is_exact = event.unit() == gdk::ScrollUnit::Surface;
    let is_stop = event.is_stop();
    let was_scrolling = held.is_scrolling.get();
    let phase = match (is_stop, is_exact) {
        (true, _) if was_scrolling => Phase::End,
        (true, _) => return true,
        (false, true) if !was_scrolling => Phase::Start,
        _ => Phase::Move,
    };
    held.is_scrolling
        .set(!is_stop && (is_exact || was_scrolling));
    inbox::push(Input::Scroll {
        window: content.id(),
        x: -x as f32,
        y: -y as f32,
        // Only what fingers do ends.
        is_exact: is_exact || is_stop,
        phase,
    });
    true
}

fn touch(content: &Content, held: &Held, event: &gdk::Event) -> bool {
    // It is the same one for as long as the finger is down.
    let finger = event.event_sequence().as_ptr() as usize as u64;
    let phase = match event.event_type() {
        gdk::EventType::TouchBegin => Phase::Start,
        gdk::EventType::TouchUpdate => Phase::Move,
        gdk::EventType::TouchEnd => Phase::End,
        _ => Phase::Cancel,
    };
    // A finger that is taken away by the system isn't anywhere.
    let place = match place(content, event) {
        Some(place) => place,
        None if phase == Phase::Cancel => (0.0, 0.0),
        None => return false,
    };
    let mut fingers = held.fingers.borrow_mut();
    let is_ours = match phase {
        Phase::Start => !is_on_widget(content, place) && fingers.insert(finger),
        Phase::Move => fingers.contains(&finger),
        Phase::End | Phase::Cancel => fingers.remove(&finger),
    };
    if is_ours {
        inbox::push(Input::Touch {
            window: content.id(),
            finger,
            phase,
            x: place.0 as f32,
            y: place.1 as f32,
        });
    }
    is_ours
}

fn pinch(content: &Content, held: &Held, event: &gdk::TouchpadEvent) -> bool {
    match event.gesture_phase() {
        gdk::TouchpadGesturePhase::Begin => held.pinched.set(1.0),
        gdk::TouchpadGesturePhase::Update => {
            let now = event.pinch_scale().max(0.01);
            let before = held.pinched.replace(now);
            inbox::push(Input::Pinch {
                window: content.id(),
                by: (now / before - 1.0) as f32,
            });
        }
        _ => {}
    }
    true
}

fn typing(window: &adw::Window, content: &Content, held: Rc<Held>) {
    let id = content.id();
    // Only while something takes text, see `Window::set_typing`. Otherwise, accents are for whoever takes keys.
    let accents = content.input_method();
    accents.set_client_widget(Some(content));
    let written = Rc::new(RefCell::new(String::new()));
    let is_key = Rc::new(Cell::new(false));
    accents.connect_commit({
        let (written, is_key) = (written.clone(), is_key.clone());
        move |_, text| match is_key.get() {
            true => written.borrow_mut().push_str(text),
            // Such as from a list of candidates that someone has pressed
            false => inbox::push(Input::Text { text: text.into() }),
        }
    });
    accents.connect_preedit_changed(|accents| {
        let (text, _, caret) = accents.preedit_string();
        let caret = caret.max(0) as usize;
        inbox::push(Input::Compose {
            text: text.into(),
            caret,
        });
    });
    let all = gtk::EventControllerKey::new();
    all.set_propagation_phase(gtk::PropagationPhase::Capture);
    all.connect_key_pressed({
        let (held, accents, content) = (held.clone(), accents.clone(), content.clone());
        let window = window.downgrade();
        move |controller, key, number, modifiers| {
            // An open menu has its own keys, and so has a question.
            let window = window.upgrade();
            if window
                .as_ref()
                .is_some_and(|w| w.visible_dialog().is_some())
            {
                return glib::Propagation::Proceed;
            }
            let focus = window.and_then(|w| gtk::prelude::GtkWindowExt::focus(&w));
            if focus.is_some_and(|f| f.ancestor(gtk::Popover::static_type()).is_some()) {
                return glib::Propagation::Proceed;
            }
            let repeat = !held.keys.borrow_mut().insert(number);
            let is_command = modifiers.intersects(
                gdk::ModifierType::CONTROL_MASK
                    | gdk::ModifierType::ALT_MASK
                    | gdk::ModifierType::SUPER_MASK,
            );
            let letter = key.to_unicode();
            let mut name = keys::key(&key.name().unwrap_or_default(), letter);
            let mut text = letter.filter(|c| !c.is_control()).map(String::from);
            let event = controller
                .current_event()
                .filter(|_| !is_command && content.is_typing());
            written.borrow_mut().clear();
            is_key.set(true);
            let is_taken = event.is_some_and(|e| accents.filter_keypress(&e));
            is_key.set(false);
            if is_taken {
                let written = written.take();
                if written.is_empty() {
                    // It waits for the next one.
                    name = "Dead".into();
                    text = None;
                } else if !written.contains(char::is_control) {
                    if written.chars().count() == 1 {
                        name.clone_from(&written);
                    }
                    text = Some(written);
                }
            }
            inbox::push(Input::Key {
                window: id,
                key: name,
                code: keys::code(number).to_owned(),
                text,
                down: true,
                repeat,
            });
            glib::Propagation::Stop
        }
    });
    all.connect_key_released({
        let held = held.clone();
        move |_, key, number, _| {
            // Its press can have been in another window.
            if !held.keys.borrow_mut().remove(&number) {
                return;
            }
            inbox::push(Input::Key {
                window: id,
                key: keys::key(&key.name().unwrap_or_default(), key.to_unicode()),
                code: keys::code(number).to_owned(),
                text: None,
                down: false,
                repeat: false,
            });
        }
    });
    window.add_controller(all);
    let changed = move |window: &adw::Window| {
        if !window.is_active() || window.visible_dialog().is_some() {
            // The engine lets go of them by itself.
            held.keys.borrow_mut().clear();
            accents.reset();
        }
    };
    window.connect_is_active_notify(changed.clone());
    window.connect_visible_dialog_notify(changed);
}

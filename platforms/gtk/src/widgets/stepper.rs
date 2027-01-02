//! Two buttons with a value between them. A `GtkSpinButton` has a text field, which would want keys, and shows no units.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use byo_host_gtk::props::{Props, decimals, rounded};
use gtk::prelude::*;
use gtk::{gdk, glib};

use super::{Kind, Teller};

/// How long someone has to hold a button until it repeats, and how often it does then
const DELAY: Duration = Duration::from_millis(400);
const PERIOD: Duration = Duration::from_millis(60);

struct State {
    teller: Rc<Teller>,
    less: gtk::Button,
    more: gtk::Button,
    value: Cell<f64>,
    min: Cell<f64>,
    max: Cell<f64>,
    step: Cell<f64>,
    /// Goes up with every press, so that the repeating of an older one ends
    press: Cell<u32>,
    /// A button that was held has already done what a click does.
    was_held: Cell<bool>,
}

impl State {
    /// Whether that was possible
    fn go(&self, way: f64) -> bool {
        let (old, step) = (self.value.get(), self.step.get());
        let new = (old + way * step).min(self.max.get()).max(self.min.get());
        if new == old {
            return false;
        }
        let value = rounded(new, decimals(step).max(decimals(old)));
        self.value.set(value.parse().unwrap_or(new));
        self.show_limits();
        self.teller.change(&value);
        true
    }

    fn show_limits(&self) {
        self.less.set_sensitive(self.value.get() > self.min.get());
        self.more.set_sensitive(self.value.get() < self.max.get());
    }
}

pub struct Stepper {
    all: gtk::Box,
    text: gtk::Label,
    state: Rc<State>,
}

impl Stepper {
    pub fn new(teller: &Rc<Teller>) -> Self {
        let all = gtk::Box::builder()
            .spacing(8)
            .accessible_role(gtk::AccessibleRole::SpinButton)
            .build();
        let less = gtk::Button::from_icon_name("list-remove-symbolic");
        let more = gtk::Button::from_icon_name("list-add-symbolic");
        let text = gtk::Label::new(None);
        text.add_css_class("numeric");
        text.set_hexpand(true);
        all.append(&less);
        all.append(&text);
        all.append(&more);
        let state = Rc::new(State {
            teller: teller.clone(),
            less,
            more,
            value: Cell::new(0.0),
            min: Cell::new(f64::NEG_INFINITY),
            max: Cell::new(f64::INFINITY),
            step: Cell::new(1.0),
            press: Cell::new(0),
            was_held: Cell::new(false),
        });
        for (button, way) in [(&state.less, -1.0), (&state.more, 1.0)] {
            button.set_valign(gtk::Align::Center);
            listen(button, way, &state);
        }
        Self { all, text, state }
    }
}

fn listen(button: &gtk::Button, way: f64, state: &Rc<State>) {
    // The state has the button, so the button must not have the state.
    let weak = Rc::downgrade(state);
    button.connect_clicked({
        let weak = weak.clone();
        move |_| {
            if let Some(state) = weak.upgrade().filter(|s| !s.was_held.replace(false)) {
                state.go(way);
            }
        }
    });
    let hold = gtk::EventControllerLegacy::new();
    hold.set_propagation_phase(gtk::PropagationPhase::Capture);
    hold.connect_event(move |_, event| {
        let Some(state) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        match event.event_type() {
            gdk::EventType::ButtonPress | gdk::EventType::TouchBegin => {
                let press = state.press.get().wrapping_add(1);
                state.press.set(press);
                state.was_held.set(false);
                let weak = weak.clone();
                glib::timeout_add_local_once(DELAY, move || repeat(&weak, press, way));
            }
            gdk::EventType::ButtonRelease
            | gdk::EventType::TouchEnd
            | gdk::EventType::TouchCancel => {
                state.press.set(state.press.get().wrapping_add(1));
            }
            _ => {}
        }
        glib::Propagation::Proceed
    });
    button.add_controller(hold);
}

fn repeat(state: &std::rc::Weak<State>, press: u32, way: f64) {
    let Some(state) = state.upgrade().filter(|s| s.press.get() == press) else {
        return;
    };
    state.was_held.set(true);
    if state.go(way) {
        let weak = Rc::downgrade(&state);
        glib::timeout_add_local_once(PERIOD, move || repeat(&weak, press, way));
    }
}

impl Kind for Stepper {
    fn widget(&self) -> gtk::Widget {
        self.all.clone().upcast()
    }

    fn set(&self, props: Props) {
        let state = &self.state;
        state.value.set(props.number("value").unwrap_or(0.0));
        state
            .min
            .set(props.number("min").unwrap_or(f64::NEG_INFINITY));
        state.max.set(props.number("max").unwrap_or(f64::INFINITY));
        state
            .step
            .set(props.number("step").filter(|s| *s > 0.0).unwrap_or(1.0));
        state.show_limits();
        for (button, name) in [(&state.less, "less-label"), (&state.more, "more-label")] {
            button.update_property(&[gtk::accessible::Property::Label(props.text(name))]);
        }
        let text = props.text("text");
        self.text.set_label(text);
        self.text.set_visible(!text.is_empty());
        match text {
            "" => self.all.add_css_class("linked"),
            _ => self.all.remove_css_class("linked"),
        }
        self.all.set_spacing(if text.is_empty() { 0 } else { 8 });
        self.all.update_property(&[
            gtk::accessible::Property::ValueNow(state.value.get()),
            gtk::accessible::Property::ValueText(match text {
                "" => props.text("value"),
                _ => text,
            }),
        ]);
    }

    fn named(&self) -> gtk::Widget {
        self.widget()
    }

    /// The buttons are only for the pointer. The ring is around the one that adds.
    fn focused(&self) -> gtk::Widget {
        self.state.more.clone().upcast()
    }
}

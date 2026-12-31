use std::rc::Rc;

use byo_host_gtk::props::Props;
use gtk::prelude::*;

use super::{Kind, Teller};

pub struct Checkbox(gtk::CheckButton);

impl Checkbox {
    pub fn new(teller: &Rc<Teller>) -> Self {
        let check = gtk::CheckButton::new();
        let teller = teller.clone();
        check.connect_toggled(move |check| {
            if !teller.is_quiet.get() {
                check.set_inconsistent(false);
                teller.check(check.is_active());
            }
        });
        Self(check)
    }
}

impl Kind for Checkbox {
    fn widget(&self) -> gtk::Widget {
        self.0.clone().upcast()
    }

    fn set(&self, props: Props) {
        self.0
            .set_label(props.get("label").filter(|l| !l.is_empty()));
        // Whoever presses one that is neither turns it on.
        let is_mixed = props.has("mixed");
        self.0.set_active(props.has("checked") && !is_mixed);
        self.0.set_inconsistent(is_mixed);
    }
}

/// A switch with its label after it, as we draw it
pub struct Switch {
    all: gtk::Box,
    switch: gtk::Switch,
    label: gtk::Label,
}

impl Switch {
    pub fn new(teller: &Rc<Teller>) -> Self {
        let all = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let switch = gtk::Switch::new();
        switch.set_valign(gtk::Align::Center);
        let label = gtk::Label::new(None);
        all.append(&switch);
        all.append(&label);
        let teller = teller.clone();
        switch.connect_active_notify(move |switch| teller.check(switch.is_active()));
        // The label belongs to it, as with a checkbox.
        let click = gtk::GestureClick::new();
        click.connect_released({
            let switch = switch.clone();
            move |_, _, _, _| switch.set_active(!switch.is_active())
        });
        label.add_controller(click);
        Self { all, switch, label }
    }
}

impl Kind for Switch {
    fn widget(&self) -> gtk::Widget {
        self.all.clone().upcast()
    }

    fn set(&self, props: Props) {
        let label = props.text("label");
        self.label.set_label(label);
        self.label.set_visible(!label.is_empty());
        if !label.is_empty() {
            self.switch
                .update_property(&[gtk::accessible::Property::Label(label)]);
        }
        self.switch.set_active(props.has("checked"));
    }

    fn focused(&self) -> gtk::Widget {
        self.switch.clone().upcast()
    }
}

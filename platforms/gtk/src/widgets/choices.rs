//! One of several things that can all be seen

use std::cell::RefCell;
use std::rc::Rc;

use byo_host_gtk::props::{Line, Props};
use gtk::prelude::*;

use super::{Kind, Teller};

/// Buttons of which one is on, each with the value that it stands for
struct Choices<B> {
    all: gtk::Box,
    options: RefCell<Vec<Line>>,
    buttons: RefCell<Vec<(String, B)>>,
}

impl<B: IsA<gtk::Widget> + Clone> Choices<B> {
    fn new(spacing: i32) -> Self {
        let all = gtk::Box::builder()
            .spacing(spacing)
            .accessible_role(gtk::AccessibleRole::RadioGroup)
            .build();
        Self {
            all,
            options: RefCell::default(),
            buttons: RefCell::default(),
        }
    }

    /// Makes the buttons again if others are needed. `make` gets a value, a label, and the first button.
    fn set_options(&self, props: Props, make: impl Fn(&str, &str, Option<&B>) -> B) {
        let options = props.options();
        if *self.options.borrow() == options {
            return;
        }
        let mut new: Vec<(String, B)> = Vec::new();
        for option in &options {
            if let Line::Choice { value, label } = option {
                let button = make(value, label, new.first().map(|(_, b)| b));
                new.push((value.clone(), button));
            }
        }
        for (_, old) in self.buttons.replace(new) {
            self.all.remove(&old);
        }
        for (_, button) in &*self.buttons.borrow() {
            self.all.append(button);
        }
        self.options.replace(options);
    }

    fn choose(&self, props: Props, turn: impl Fn(&B, bool)) {
        for (value, button) in &*self.buttons.borrow() {
            turn(button, Some(value.as_str()) == props.get("value"));
        }
    }

    /// The one that is on, or the first one
    fn focused(&self, is_on: impl Fn(&B) -> bool) -> gtk::Widget {
        let buttons = self.buttons.borrow();
        let on = buttons.iter().find(|(_, b)| is_on(b)).or(buttons.first());
        on.map_or_else(|| self.all.clone().upcast(), |(_, b)| b.clone().upcast())
    }
}

pub struct Radios {
    choices: Choices<gtk::CheckButton>,
    teller: Rc<Teller>,
}

impl Radios {
    pub fn new(teller: &Rc<Teller>) -> Self {
        Self {
            choices: Choices::new(6),
            teller: teller.clone(),
        }
    }
}

impl Kind for Radios {
    fn widget(&self) -> gtk::Widget {
        self.choices.all.clone().upcast()
    }

    fn set(&self, props: Props) {
        let is_inline = props.has("inline");
        self.choices.all.set_orientation(match is_inline {
            true => gtk::Orientation::Horizontal,
            false => gtk::Orientation::Vertical,
        });
        self.choices.all.set_spacing(if is_inline { 18 } else { 6 });
        self.choices.set_options(props, |value, label, first| {
            let button = gtk::CheckButton::with_label(label);
            button.set_group(first);
            let (teller, value) = (self.teller.clone(), value.to_owned());
            button.connect_toggled(move |button| {
                if button.is_active() {
                    teller.change(&value);
                }
            });
            button
        });
        self.choices
            .choose(props, |button, is_on| button.set_active(is_on));
    }

    fn focused(&self) -> gtk::Widget {
        self.choices.focused(|b| b.is_active())
    }

    fn named(&self) -> gtk::Widget {
        self.widget()
    }
}

pub struct Segments {
    choices: Choices<gtk::ToggleButton>,
    teller: Rc<Teller>,
}

impl Segments {
    pub fn new(teller: &Rc<Teller>) -> Self {
        let choices = Choices::new(0);
        choices.all.add_css_class("linked");
        Self {
            choices,
            teller: teller.clone(),
        }
    }
}

impl Kind for Segments {
    fn widget(&self) -> gtk::Widget {
        self.choices.all.clone().upcast()
    }

    fn set(&self, props: Props) {
        self.choices.set_options(props, |value, label, first| {
            let button = gtk::ToggleButton::with_label(label);
            button.set_hexpand(true);
            button.set_group(first);
            let (teller, value) = (self.teller.clone(), value.to_owned());
            button.connect_toggled(move |button| {
                if button.is_active() {
                    teller.change(&value);
                }
            });
            button
        });
        self.choices
            .choose(props, |button, is_on| button.set_active(is_on));
    }

    fn focused(&self) -> gtk::Widget {
        self.choices.focused(|b| b.is_active())
    }

    fn named(&self) -> gtk::Widget {
        self.widget()
    }
}

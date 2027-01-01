use std::cell::Cell;
use std::rc::Rc;

use byo_host_gtk::props::Props;
use gtk::prelude::*;

use super::{Kind, Teller, place, set_class};

pub struct Button {
    button: gtk::Button,
    /// Its menu comes as soon as the pointer is down.
    opens_menu: Rc<Cell<bool>>,
    /// It was `selected`, or still is.
    was_selected: Cell<bool>,
}

impl Button {
    pub fn new(teller: &Rc<Teller>) -> Self {
        let button = gtk::Button::new();
        let press = {
            let teller = teller.clone();
            move |button: &gtk::Button| {
                let from = place(button.upcast_ref()).unwrap_or_default();
                teller.tell("press", &[("from", from.as_str())]);
            }
        };
        button.connect_clicked(press.clone());
        let opens_menu = Rc::new(Cell::new(false));
        let down = gtk::GestureClick::new();
        down.set_propagation_phase(gtk::PropagationPhase::Capture);
        down.connect_pressed({
            let opens_menu = opens_menu.clone();
            move |down, _, _, _| {
                let button = down.widget().and_downcast::<gtk::Button>();
                if let Some(button) = button.filter(|_| opens_menu.get()) {
                    // So it isn't clicked as well.
                    down.set_state(gtk::EventSequenceState::Claimed);
                    press(&button);
                }
            }
        });
        button.add_controller(down);
        Self {
            button,
            opens_menu,
            was_selected: Cell::new(false),
        }
    }

    /// An icon with words next to it, or below it
    fn set_both(&self, icon: &gtk::Image, label: &str, is_below: bool) {
        let (way, space) = match is_below {
            true => (gtk::Orientation::Vertical, 0),
            false => (gtk::Orientation::Horizontal, 6),
        };
        let all = gtk::Box::new(way, space);
        all.set_halign(gtk::Align::Center);
        all.append(icon);
        let label = gtk::Label::new(Some(label));
        if is_below {
            label.add_css_class("caption");
        }
        all.append(&label);
        self.button.set_child(Some(&all));
    }

    /// What is special about those in toolbars. `is_picture` is whether one sees no words on it.
    fn set_tool(&self, props: Props, is_picture: bool) {
        let button = &self.button;
        let label = props.text("label");
        let is_selected = props.has("selected");
        // A `GtkToggleButton` would turn itself over when it is pressed, before the app has said anything about it. This looks
        // the same.
        match is_selected {
            true => button.set_state_flags(gtk::StateFlags::CHECKED, false),
            false => button.unset_state_flags(gtk::StateFlags::CHECKED),
        }
        if self.was_selected.get() || is_selected {
            self.was_selected.set(true);
            let state = match is_selected {
                true => gtk::AccessibleTristate::True,
                false => gtk::AccessibleTristate::False,
            };
            button.update_state(&[gtk::accessible::State::Pressed(state)]);
        }
        button.update_property(&[
            gtk::accessible::Property::Label(label),
            gtk::accessible::Property::HasPopup(props.has("opens-menu")),
        ]);
        if is_picture && props.get("tooltip").is_none() {
            let name = props.get("aria-label").unwrap_or(label);
            button.set_tooltip_text(Some(name).filter(|n| !n.is_empty()));
        }
        let tone = props.text("tone");
        let is_solid = props.has("solid") && !matches!(tone, "accent" | "danger");
        for (is_on, class) in [
            (true, "byo-tool"),
            (tone == "accent", "suggested-action"),
            (tone == "danger", "destructive-action"),
            (is_solid, "osd"),
            // Toolbars of Adwaita take the background of all others away.
            (is_solid, "raised"),
            // In a group, this can change once it is known what else is in there.
            (!is_solid && !matches!(tone, "accent" | "danger"), "flat"),
        ] {
            set_class(button, class, is_on);
        }
        for spot in ["first", "middle", "last"] {
            set_class(
                button,
                &format!("byo-{spot}"),
                props.get("spot") == Some(spot),
            );
        }
    }
}

impl Kind for Button {
    fn widget(&self) -> gtk::Widget {
        self.button.clone().upcast()
    }

    fn set(&self, props: Props) {
        let button = &self.button;
        self.opens_menu.set(props.has("opens-menu"));
        let is_tool = props.has("toolbar");
        let has_caption = is_tool && props.has("caption");
        let icon = match props.has("drawn-icon") {
            // There is one in it already, which only needs the space.
            true => {
                let empty = gtk::Image::new();
                empty.set_pixel_size(super::ICON);
                Some(empty)
            }
            false => {
                let name = props.get("icon").and_then(super::icon);
                name.map(|name| gtk::Image::from_icon_name(&name))
            }
        };
        let is_picture = is_tool && !has_caption && icon.is_some();
        let label = match props.text("label") {
            _ if is_picture => "",
            label if has_caption => label.trim_end_matches('…'),
            label => label,
        };
        let is_only_icon = icon.is_some() && label.is_empty();
        match icon {
            Some(icon) if label.is_empty() => button.set_child(Some(&icon)),
            // Without a picture for it, there are words instead.
            _ if label.is_empty() => button.set_label(props.text("aria-label")),
            Some(icon) => self.set_both(&icon, label, has_caption),
            _ => button.set_label(label),
        }
        set_class(button, "image-button", is_only_icon);
        let variant = props.text("variant");
        for (is_on, class) in [
            (variant == "primary", "suggested-action"),
            (variant == "danger", "destructive-action"),
            (variant == "plain", "flat"),
        ] {
            match is_on {
                true => button.add_css_class(class),
                false => button.remove_css_class(class),
            }
        }
        if is_tool {
            self.set_tool(props, is_picture);
        }
        let ring = gtk::StateFlags::FOCUSED | gtk::StateFlags::FOCUS_VISIBLE;
        for (is_on, flags) in [
            (props.has("pressed"), gtk::StateFlags::ACTIVE),
            (props.has("focused"), ring),
        ] {
            match is_on {
                true => button.set_state_flags(flags, false),
                false => button.unset_state_flags(flags),
            }
        }
    }
}

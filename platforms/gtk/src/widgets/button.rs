use std::cell::Cell;
use std::rc::Rc;

use byo_host_gtk::props::{Props, theme_icons};
use gtk::gdk;
use gtk::prelude::*;

use super::{Kind, Teller, place};

pub struct Button {
    button: gtk::Button,
    /// Its menu comes as soon as the pointer is down.
    opens_menu: Rc<Cell<bool>>,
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
        Self { button, opens_menu }
    }
}

impl Kind for Button {
    fn widget(&self) -> gtk::Widget {
        self.button.clone().upcast()
    }

    fn set(&self, props: Props) {
        let button = &self.button;
        self.opens_menu.set(props.has("opens-menu"));
        let label = props.text("label");
        let icon = props.get("icon").and_then(|names| {
            let theme = gtk::IconTheme::for_display(&gdk::Display::default()?);
            theme_icons(names).find(|n| theme.has_icon(n))
        });
        match icon {
            Some(icon) if label.is_empty() => button.set_icon_name(icon),
            // Without a picture for it, there are words instead.
            _ if label.is_empty() => button.set_label(props.text("aria-label")),
            Some(icon) => {
                let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
                line.set_halign(gtk::Align::Center);
                line.append(&gtk::Image::from_icon_name(icon));
                line.append(&gtk::Label::new(Some(label)));
                button.set_child(Some(&line));
            }
            _ => button.set_label(label),
        }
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

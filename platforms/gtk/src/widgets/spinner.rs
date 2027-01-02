use byo_host_gtk::props::Props;
use gtk::prelude::*;

use super::Kind;

/// Something goes on, and may have a label next to it.
pub struct Spinner {
    all: gtk::Box,
    wheel: gtk::Spinner,
    label: gtk::Label,
}

impl Spinner {
    pub fn new() -> Self {
        let all = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let wheel = gtk::Spinner::new();
        wheel.set_valign(gtk::Align::Center);
        let label = gtk::Label::new(None);
        all.append(&wheel);
        all.append(&label);
        Self { all, wheel, label }
    }
}

impl Kind for Spinner {
    fn widget(&self) -> gtk::Widget {
        self.all.clone().upcast()
    }

    fn named(&self) -> gtk::Widget {
        self.wheel.clone().upcast()
    }

    fn set(&self, props: Props) {
        let size = match props.text("size") {
            "sm" => 12,
            "lg" => 28,
            "xl" => 40,
            _ => 16,
        };
        self.wheel.set_size_request(size, size);
        self.wheel.set_spinning(!props.has("paused"));
        let label = props.text("label");
        self.label.set_label(label);
        self.label.set_visible(!label.is_empty());
    }
}

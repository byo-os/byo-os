//! What is around the text of a field: an entry without anything in it. The text daemon has the text.

use byo_host_gtk::props::Props;
use gtk::prelude::*;

use super::Kind;

pub struct TextFrame(gtk::Box);

impl TextFrame {
    pub fn new() -> Self {
        let frame = gtk::Box::builder()
            .css_name("entry")
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        frame.add_css_class("byo-frame");
        Self(frame)
    }
}

impl Kind for TextFrame {
    fn widget(&self) -> gtk::Widget {
        self.0.clone().upcast()
    }

    fn set(&self, props: Props) {
        let focus = gtk::StateFlags::FOCUSED | gtk::StateFlags::FOCUS_WITHIN;
        match props.has("focused") {
            true => self.0.set_state_flags(focus, false),
            false => self.0.unset_state_flags(focus),
        }
        super::set_class(&self.0, "error", props.has("invalid"));
    }

    fn takes_pointers(&self) -> bool {
        false
    }
}

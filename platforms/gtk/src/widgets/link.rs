use std::rc::Rc;

use byo_host_gtk::props::Props;
use gtk::glib;
use gtk::prelude::*;

use super::{Kind, Teller, place};

/// Words that lead somewhere. Only the app opens that.
pub struct Link(gtk::LinkButton);

impl Link {
    pub fn new(teller: &Rc<Teller>) -> Self {
        let link = gtk::LinkButton::new("");
        link.add_css_class("byo-link");
        let teller = teller.clone();
        link.connect_activate_link(move |link| {
            let from = place(link.upcast_ref()).unwrap_or_default();
            teller.tell("press", &[("from", from.as_str())]);
            glib::Propagation::Stop
        });
        Self(link)
    }
}

impl Kind for Link {
    fn widget(&self) -> gtk::Widget {
        self.0.clone().upcast()
    }

    fn set(&self, props: Props) {
        let url = props.text("url");
        // It is also in the menu of the right button, and in the hint.
        self.0.set_uri(url);
        self.0.set_label(props.get("label").unwrap_or(url));
        self.0.set_visited(props.has("visited"));
        // A word that is explained
        match props.text("variant") {
            "term" => self.0.add_css_class("term"),
            _ => self.0.remove_css_class("term"),
        }
    }
}

use std::cell::Cell;
use std::time::Duration;

use byo_host_gtk::props::Props;
use gtk::glib;
use gtk::prelude::*;

use super::{Above, Kind};

pub struct Progress {
    all: gtk::Box,
    above: Above,
    bar: gtk::ProgressBar,
    /// Something moves to and fro, as nobody knows how far it is.
    pulse: Cell<Option<glib::SourceId>>,
}

impl Progress {
    pub fn new() -> Self {
        let all = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let above = Above::new();
        let bar = gtk::ProgressBar::new();
        bar.set_pulse_step(0.05);
        all.append(&above.row);
        all.append(&bar);
        Self {
            all,
            above,
            bar,
            pulse: Cell::default(),
        }
    }

    fn pulse(&self, wanted: bool) {
        let old = self.pulse.take();
        let new = match (old, wanted) {
            (Some(old), false) => {
                old.remove();
                None
            }
            (None, true) => {
                let bar = self.bar.clone();
                let step = move || {
                    if bar.is_mapped() {
                        bar.pulse();
                    }
                    glib::ControlFlow::Continue
                };
                Some(glib::timeout_add_local(Duration::from_millis(50), step))
            }
            (same, _) => same,
        };
        self.pulse.set(new);
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        self.pulse(false);
    }
}

impl Kind for Progress {
    fn widget(&self) -> gtk::Widget {
        self.all.clone().upcast()
    }

    fn set(&self, props: Props) {
        let label = props.text("label");
        self.above.set(label, props.text("detail"));
        if !label.is_empty() {
            self.bar
                .update_property(&[gtk::accessible::Property::Label(label)]);
        }
        self.bar
            .update_property(&[gtk::accessible::Property::Description(
                props.text("state-label"),
            )]);
        let value = props.number("value");
        let state = props.text("state");
        self.pulse(value.is_none() && state.is_empty());
        if value.is_some() || !state.is_empty() {
            self.bar.set_fraction(value.unwrap_or(0.0).clamp(0.0, 1.0));
        }
        for (name, class) in [("error", "error"), ("paused", "dim-label")] {
            match state == name {
                true => self.bar.add_css_class(class),
                false => self.bar.remove_css_class(class),
            }
        }
    }

    fn focused(&self) -> gtk::Widget {
        self.bar.clone().upcast()
    }

    fn min_width(&self) -> Option<i32> {
        Some(40)
    }
}

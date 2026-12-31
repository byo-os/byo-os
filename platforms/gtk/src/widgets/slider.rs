use std::cell::{Cell, RefCell};
use std::rc::Rc;

use byo_host_gtk::props::{Props, rounded};
use gtk::prelude::*;
use gtk::{gdk, glib};

use super::{Above, Kind, Teller, later};

/// Digits after the point, so that nobody gets `0.30000000000000004`
const DIGITS: usize = 6;

pub struct Slider {
    all: gtk::Box,
    above: Above,
    scale: gtk::Scale,
    is_dragged: Rc<Cell<bool>>,
    /// The lines at it: `min`, `max`, `mark`, `ticks` and `from`
    marks: RefCell<[Option<f64>; 5]>,
}

impl Slider {
    pub fn new(teller: &Rc<Teller>) -> Self {
        let all = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let above = Above::new();
        let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.01);
        scale.set_draw_value(false);
        all.append(&above.row);
        all.append(&scale);
        let is_dragged = Rc::new(Cell::new(false));
        let has_changed = Rc::new(Cell::new(false));
        // Only for what people do, not for what the props say
        scale.connect_change_value({
            let (teller, is_dragged, has_changed) =
                (teller.clone(), is_dragged.clone(), has_changed.clone());
            move |scale, _, value| {
                let range = scale.adjustment();
                let value = value.clamp(range.lower(), range.upper().max(range.lower()));
                scale.set_value(value);
                let value = rounded(value, DIGITS);
                match is_dragged.get() {
                    true => {
                        has_changed.set(true);
                        teller.tell("input", &[("value", value.as_str())]);
                    }
                    false => teller.change(&value),
                }
                glib::Propagation::Stop
            }
        });
        let hold = gtk::EventControllerLegacy::new();
        hold.set_propagation_phase(gtk::PropagationPhase::Capture);
        hold.connect_event({
            let (teller, is_dragged, scale) =
                (teller.clone(), is_dragged.clone(), scale.downgrade());
            move |_, event| {
                match event.event_type() {
                    gdk::EventType::ButtonPress | gdk::EventType::TouchBegin => {
                        is_dragged.set(true)
                    }
                    gdk::EventType::ButtonRelease
                    | gdk::EventType::TouchEnd
                    | gdk::EventType::TouchCancel => {
                        // The slider hears about it after us, and can still move then.
                        let (teller, scale) = (teller.clone(), scale.clone());
                        let (is_dragged, has_changed) = (is_dragged.clone(), has_changed.clone());
                        later(move || {
                            is_dragged.set(false);
                            if let Some(scale) =
                                scale.upgrade().filter(|_| has_changed.replace(false))
                            {
                                teller.change(&rounded(scale.value(), DIGITS));
                            }
                        });
                    }
                    _ => {}
                }
                glib::Propagation::Proceed
            }
        });
        scale.add_controller(hold);
        Self {
            all,
            above,
            scale,
            is_dragged,
            marks: RefCell::default(),
        }
    }

    fn set_marks(&self, new: [Option<f64>; 5]) {
        if *self.marks.borrow() == new {
            return;
        }
        let [min, max, mark, ticks, from] = new;
        let (min, max) = (min.unwrap_or(0.0), max.unwrap_or(1.0));
        self.scale.clear_marks();
        let ticks = ticks.map_or(0, |t| t.clamp(0.0, 200.0) as u32);
        for i in 0..ticks {
            let part = f64::from(i) / f64::from((ticks - 1).max(1));
            self.scale
                .add_mark(min + (max - min) * part, gtk::PositionType::Bottom, None);
        }
        // GTK only fills it from its start. If that isn't what is meant, a line says where the middle is.
        let origin = from.filter(|f| *f != min);
        self.scale.set_has_origin(origin.is_none());
        for at in [mark, origin].into_iter().flatten() {
            self.scale.add_mark(at, gtk::PositionType::Bottom, None);
        }
        self.marks.replace(new);
    }
}

impl Kind for Slider {
    fn widget(&self) -> gtk::Widget {
        self.all.clone().upcast()
    }

    fn set(&self, props: Props) {
        let label = props.text("label");
        self.above.set(label, props.text("text"));
        if !label.is_empty() {
            self.scale
                .update_property(&[gtk::accessible::Property::Label(label)]);
        }
        let min = props.number("min").unwrap_or(0.0);
        let max = props.number("max").unwrap_or(1.0).max(min);
        let step = props
            .number("step")
            .filter(|s| *s > 0.0)
            .unwrap_or((max - min) / 100.0);
        self.scale.set_range(min, max);
        self.scale.set_increments(step, step * 10.0);
        self.set_marks([
            Some(min),
            Some(max),
            props.number("mark"),
            props.number("ticks"),
            props.number("from"),
        ]);
        // Whoever drags it knows better.
        if !self.is_dragged.get() {
            self.scale.set_value(props.number("value").unwrap_or(min));
        }
    }

    fn focused(&self) -> gtk::Widget {
        self.scale.clone().upcast()
    }

    fn width(&self) -> i32 {
        160
    }

    fn min_width(&self) -> Option<i32> {
        Some(60)
    }
}

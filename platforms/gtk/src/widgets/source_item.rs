//! A row in a sidebar. The list around it is ours, and so is the layout in it: the icon and the texts go into boxes that are reserved
//! for them.

use byo_host_gtk::props::Props;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, graphene, gsk};

use super::{Kind, Slot, set_class};

mod imp {
    use std::cell::Cell;

    use super::*;

    /// The icon, and then the texts
    #[derive(Default)]
    pub struct Parts {
        /// Where each begins and how wide it is, or nothing if it isn't shown
        pub places: Cell<[Option<[f32; 2]>; 2]>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Parts {
        const NAME: &'static str = "ByoRowParts";
        type Type = super::Parts;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Parts {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Parts {
        /// The engine knows how large the row is.
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            (0, 0, -1, -1)
        }

        /// Both are as high as the row, so that they are in one line whatever fonts are in them.
        fn size_allocate(&self, _: i32, height: i32, _: i32) {
            let mut next = self.obj().first_child();
            for place in self.places.get() {
                let Some(child) = next else {
                    return;
                };
                next = child.next_sibling();
                child.set_child_visible(place.is_some());
                let Some([x, width]) = place.filter(|_| child.get_visible()) else {
                    continue;
                };
                let (least, ..) = child.measure(gtk::Orientation::Horizontal, -1);
                let width = (width.round() as i32).max(least);
                let (least, ..) = child.measure(gtk::Orientation::Vertical, width);
                // What is higher than the row is above and below it by the same.
                let full = height.max(least);
                let y = (height - full) as f32 / 2.0;
                let place = gsk::Transform::new().translate(&graphene::Point::new(x, y));
                child.allocate(width, full, -1, Some(place));
            }
        }
    }
}

glib::wrapper! {
    pub struct Parts(ObjectSubclass<imp::Parts>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

pub struct SourceItem {
    /// Stands for the list, as rows only look like those of a sidebar in one
    list: gtk::Box,
    row: gtk::ListBoxRow,
    parts: Parts,
    icon: gtk::Image,
    texts: gtk::Box,
    /// The label, and the second line below it
    names: gtk::Box,
    label: gtk::Label,
    detail: gtk::Label,
    /// Of a heading that can be closed
    arrow: gtk::Image,
    count: gtk::Label,
    badge: gtk::Label,
}

fn line(classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::new(None);
    label.set_xalign(0.0);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_css_classes(classes);
    label
}

impl SourceItem {
    pub fn new() -> Self {
        let list = gtk::Box::builder().css_name("list").build();
        list.set_css_classes(&["navigation-sidebar", "byo-row"]);
        let row = gtk::ListBoxRow::new();
        row.set_hexpand(true);
        list.append(&row);
        list.set_can_focus(false);
        let parts: Parts = glib::Object::new();
        row.set_child(Some(&parts));

        let icon = gtk::Image::new();
        icon.set_parent(&parts);
        let texts = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        texts.set_parent(&parts);

        let names = gtk::Box::new(gtk::Orientation::Vertical, 0);
        names.set_valign(gtk::Align::Center);
        let (label, detail) = (line(&[]), line(&["caption", "dim-label"]));
        names.append(&label);
        names.append(&detail);
        let arrow = gtk::Image::new();
        arrow.set_halign(gtk::Align::Start);
        arrow.add_css_class("dim-label");
        let count = gtk::Label::new(None);
        count.set_css_classes(&["caption", "numeric", "dim-label"]);
        let badge = gtk::Label::new(None);
        badge.set_valign(gtk::Align::Center);
        badge.set_css_classes(&["caption-heading", "numeric", "byo-badge"]);
        texts.append(&names);
        texts.append(&arrow);
        texts.append(&count);
        texts.append(&badge);

        // Its element says all of it to screen readers.
        list.update_state(&[gtk::accessible::State::Hidden(true)]);
        Self {
            list,
            row,
            parts,
            icon,
            texts,
            names,
            label,
            detail,
            arrow,
            count,
            badge,
        }
    }
}

fn show(label: &gtk::Label, text: &str) {
    label.set_label(text);
    label.set_visible(!text.is_empty());
}

impl Kind for SourceItem {
    fn widget(&self) -> gtk::Widget {
        self.list.clone().upcast()
    }

    fn set(&self, props: Props) {
        let is_heading = props.has("heading");
        let can_close = is_heading && props.has("collapsible");
        let is_edited = props.has("editing");

        let is_selected = props.has("selected") && !is_edited;
        match is_selected {
            true => self.row.set_state_flags(gtk::StateFlags::SELECTED, false),
            false => self.row.unset_state_flags(gtk::StateFlags::SELECTED),
        }
        // Only what can be pressed changes while the pointer is on it.
        let can_press = !props.has("disabled") && (!is_heading || can_close);
        self.row.set_activatable(can_press);
        set_class(&self.row, "byo-over", props.has("highlighted"));

        let icon = props.get("icon").filter(|_| !props.has("drawn-icon"));
        let icon = icon.and_then(super::icon);
        self.icon.set_icon_name(icon.as_deref());
        self.icon.set_visible(icon.is_some());

        self.texts.set_visible(!is_edited);
        self.label.set_label(props.text("label"));
        for class in ["heading", "dim-label"] {
            set_class(&self.label, class, is_heading);
        }
        show(&self.detail, props.text("detail"));
        show(&self.count, props.text("count"));
        show(&self.badge, props.text("badge"));
        // One of them takes the space that is left. The arrow is right after the label.
        self.names.set_hexpand(!can_close);
        self.arrow.set_hexpand(can_close);
        self.arrow.set_visible(can_close);
        self.arrow.set_icon_name(Some(match props.has("collapsed") {
            true => "pan-end-symbolic",
            false => "pan-down-symbolic",
        }));
    }

    fn takes_pointers(&self) -> bool {
        false
    }

    fn hover(&self, is_over: bool) {
        match is_over {
            true => self.row.set_state_flags(gtk::StateFlags::PRELIGHT, false),
            false => self.row.unset_state_flags(gtk::StateFlags::PRELIGHT),
        }
    }

    fn place(&self, slots: &[Slot]) {
        let find = |name: &str| slots.iter().find(|s| s.name == name);
        // The app can have something of its own there instead.
        let place = |slot: &Slot| [slot.rect[0], slot.rect[2]];
        let places = ["start", "label"].map(|name| find(name).filter(|s| s.is_empty).map(place));
        if self.parts.imp().places.replace(places) != places {
            self.parts.queue_allocate();
        }
    }
}

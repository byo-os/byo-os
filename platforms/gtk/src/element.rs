//! A widget for each element of the engine: it places what is in it, and draws itself with GSK.

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use byo_compositor::engine::{Element, Look, Text};
use byo_host_gtk::shapes;
use gtk::accessible::{Property, State};
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, graphene, gsk};

use crate::text::Piece;
use crate::widgets::Native;
use crate::{draw, resources, text};

/// Much more than any window, for the direction that nothing is cut off in
const FAR: f32 = 16384.0;

/// The letters of a text, as they were drawn last
pub struct Letters {
    text: Arc<Text>,
    scale: f32,
    pieces: Vec<Piece>,
}

mod imp {
    use std::cell::RefCell;

    use super::*;

    #[derive(Default)]
    pub struct ByoElement {
        pub data: RefCell<Option<Element>>,
        pub letters: RefCell<Option<Letters>>,
        /// It has the children instead, if they are cut off.
        pub clip: RefCell<Option<super::Clip>>,
        pub native: RefCell<Option<Rc<Native>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ByoElement {
        const NAME: &'static str = "ByoElement";
        type Type = super::ByoElement;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for ByoElement {
        fn dispose(&self) {
            self.native.take();
            self.clip.take();
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for ByoElement {
        /// The engine knows how large everything is.
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            (0, 0, -1, -1)
        }

        fn size_allocate(&self, _: i32, _: i32, _: i32) {
            let data = self.data.borrow();
            let Some(data) = &*data else {
                return;
            };
            if let Some(native) = &*self.native.borrow() {
                native.allocate([data.rect[2], data.rect[3]]);
            }
            let clip = self.clip.borrow();
            let Some(clip) = &*clip else {
                allocate_children(self.obj().upcast_ref(), [0.0, 0.0]);
                return;
            };
            let [x, y, w, h] = cut(data);
            if clip.imp().origin.replace([x, y]) != [x, y] {
                // Where its children are depends on that, which GTK doesn't know about.
                clip.queue_allocate();
            }
            let place = gsk::Transform::new().translate(&graphene::Point::new(x, y));
            clip.measure(gtk::Orientation::Horizontal, -1);
            clip.allocate(whole(w), whole(h), -1, Some(place));
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let data = self.data.borrow();
            let Some(data) = &*data else {
                return;
            };
            if data.opacity <= 0.0 {
                return;
            }
            let obj = self.obj();
            let scale = obj.scale();
            let size = [data.rect[2], data.rect[3]];
            let is_faint = data.opacity < 1.0;
            if is_faint {
                snapshot.push_opacity(f64::from(data.opacity));
            }
            match &data.look {
                Look::Box(look) => draw::behind(snapshot, look, size, data.radii, scale),
                Look::Text(text) => {
                    let letters = self.letters(text, scale);
                    draw::text(snapshot, text, &letters.as_ref().unwrap().pieces);
                }
                Look::Widget(_) | Look::Nothing => {}
            }
            let clips = push_clip(snapshot, data);
            let mut child = obj.first_child();
            while let Some(c) = child {
                obj.snapshot_child(&c, snapshot);
                child = c.next_sibling();
            }
            if clips {
                snapshot.pop();
            }
            if let Look::Box(look) = &data.look {
                draw::in_front(snapshot, look, size, data.radii);
            }
            if is_faint {
                snapshot.pop();
            }
        }

        fn contains(&self, x: f64, y: f64) -> bool {
            self.data.borrow().as_ref().is_some_and(|data| {
                let [_, _, w, h] = data.rect.map(f64::from);
                !data.is_inert && (0.0..w).contains(&x) && (0.0..h).contains(&y)
            })
        }
    }

    impl ByoElement {
        /// Only drawn again if they differ, not if a caret blinks
        fn letters(&self, text: &Arc<Text>, scale: f32) -> std::cell::Ref<'_, Option<Letters>> {
            let is_same = self.letters.borrow().as_ref().is_some_and(|old| {
                let same = |old: &Text| old.runs == text.runs && old.shadow == text.shadow;
                old.scale == scale && (Arc::ptr_eq(&old.text, text) || same(&old.text))
            });
            if !is_same {
                let pieces =
                    resources::FONTS.with_borrow_mut(|fonts| text::pieces(text, fonts, scale));
                self.letters.replace(Some(Letters {
                    text: text.clone(),
                    scale,
                    pieces,
                }));
            }
            self.letters.borrow()
        }
    }

    /// Cuts off what is in an element, also for the pointer
    #[derive(Default)]
    pub struct Clip {
        /// Where it is in the element
        pub origin: std::cell::Cell<[f32; 2]>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Clip {
        const NAME: &'static str = "ByoClip";
        type Type = super::Clip;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Clip {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_overflow(gtk::Overflow::Hidden);
        }

        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Clip {
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            (0, 0, -1, -1)
        }

        fn size_allocate(&self, _: i32, _: i32, _: i32) {
            allocate_children(self.obj().upcast_ref(), self.origin.get());
        }

        /// It is much larger than its element if that only cuts off in one direction.
        fn contains(&self, _: f64, _: f64) -> bool {
            false
        }
    }
}

glib::wrapper! {
    pub struct ByoElement(ObjectSubclass<imp::ByoElement>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

glib::wrapper! {
    pub struct Clip(ObjectSubclass<imp::Clip>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

/// Nothing in GTK can have a part of a pixel, nor no size at all if something in it is to be found.
fn whole(length: f32) -> i32 {
    (length.ceil() as i32).max(1)
}

/// The part of an element that what is in it can be seen in
fn cut(data: &Element) -> [f32; 4] {
    let [top, right, bottom, left] = border(data);
    let [_, _, w, h] = data.rect;
    let (x, w) = match data.clips[0] {
        true => (left, (w - left - right).max(0.0)),
        false => (-FAR, 2.0 * FAR),
    };
    let (y, h) = match data.clips[1] {
        true => (top, (h - top - bottom).max(0.0)),
        false => (-FAR, 2.0 * FAR),
    };
    [x, y, w, h]
}

fn border(data: &Element) -> [f32; 4] {
    match &data.look {
        Look::Box(look) => look.border,
        _ => [0.0; 4],
    }
}

/// What the widget cuts off is whole pixels, and has no round corners. This is exact.
fn push_clip(snapshot: &gtk::Snapshot, data: &Element) -> bool {
    if data.clips == [false; 2] {
        return false;
    }
    let is_round = data.clips_corners && data.radii.iter().any(|r| *r > 0.0);
    if data.clips == [true; 2] && is_round {
        let [top, right, bottom, left] = border(data);
        let mut outline = draw::rounded([0.0, 0.0, data.rect[2], data.rect[3]], data.radii);
        outline.shrink(top, right, bottom, left);
        snapshot.push_rounded_clip(&outline);
    } else {
        snapshot.push_clip(&draw::rect(cut(data)));
    }
    true
}

/// `origin` is where `parent` is in its element.
fn allocate_children(parent: &gtk::Widget, origin: [f32; 2]) {
    let mut next = parent.first_child();
    while let Some(child) = next {
        if let Some(element) = child.downcast_ref::<ByoElement>() {
            allocate(element, origin);
        }
        next = child.next_sibling();
    }
}

fn allocate(element: &ByoElement, origin: [f32; 2]) {
    let place = element
        .imp()
        .data
        .borrow()
        .as_ref()
        .map(|d| (d.rect, d.transform));
    let Some(([x, y, w, h], transform)) = place else {
        return;
    };
    let mut to =
        gsk::Transform::new().translate(&graphene::Point::new(x - origin[0], y - origin[1]));
    if let Some(matrix) = transform {
        let Some(turn) = shapes::turn(matrix) else {
            // There is nothing to see of it.
            element.set_child_visible(false);
            return;
        };
        to = to
            .translate(&graphene::Point::new(w / 2.0, h / 2.0))
            .rotate(turn.angle)
            .skew(turn.skew, 0.0)
            .scale(turn.scale[0], turn.scale[1])
            .translate(&graphene::Point::new(-w / 2.0, -h / 2.0));
    }
    element.set_child_visible(true);
    // GTK wants to be asked first.
    element.measure(gtk::Orientation::Horizontal, -1);
    element.allocate(whole(w), whole(h), -1, Some(to));
}

/// The role of that name in ARIA
fn role(name: &str) -> gtk::AccessibleRole {
    use gtk::AccessibleRole as Role;
    match name {
        "button" => Role::Button,
        "checkbox" => Role::Checkbox,
        "combobox" => Role::ComboBox,
        "dialog" => Role::Dialog,
        "grid" => Role::Grid,
        "group" => Role::Group,
        "heading" => Role::Heading,
        "img" => Role::Img,
        "link" => Role::Link,
        "list" => Role::List,
        "listbox" => Role::ListBox,
        "listitem" => Role::ListItem,
        "navigation" => Role::Navigation,
        "option" => Role::Option,
        "progressbar" => Role::ProgressBar,
        "radio" => Role::Radio,
        "radiogroup" => Role::RadioGroup,
        "scrollbar" => Role::Scrollbar,
        "separator" => Role::Separator,
        "slider" => Role::Slider,
        "spinbutton" => Role::SpinButton,
        "switch" => Role::Switch,
        "tab" => Role::Tab,
        "tablist" => Role::TabList,
        "textbox" => Role::TextBox,
        "toolbar" => Role::Toolbar,
        _ => Role::Generic,
    }
}

impl ByoElement {
    pub fn new(element: &Element) -> Self {
        let role = match &element.look {
            Look::Text(_) => gtk::AccessibleRole::Label,
            _ => role(element.aria.get("role").map_or("", String::as_str)),
        };
        glib::Object::builder()
            .property("accessible-role", role)
            .build()
    }

    /// How many physical pixels there are for a logical one
    pub fn scale(&self) -> f32 {
        let surface = self.native().and_then(|n| n.surface());
        surface.map_or(self.scale_factor() as f32, |s| s.scale() as f32)
    }

    /// What screen readers say about it, except for its role, which can't change
    fn say(&self, aria: &BTreeMap<String, String>) {
        let is = |name: &str| aria.get(name).map(|v| v == "true");
        let label = aria.get("aria-label").map_or("", String::as_str);
        self.update_property(&[Property::Label(label)]);
        let number = |name: &str| aria.get(name).and_then(|v| v.parse::<f64>().ok());
        for (name, say) in [
            ("aria-valuenow", Property::ValueNow as fn(f64) -> _),
            ("aria-valuemin", Property::ValueMin),
            ("aria-valuemax", Property::ValueMax),
        ] {
            if let Some(value) = number(name) {
                self.update_property(&[say(value)]);
            }
        }
        self.update_state(&[
            State::Disabled(is("aria-disabled").unwrap_or_default()),
            State::Expanded(is("aria-expanded")),
            State::Selected(is("aria-selected")),
        ]);
        if let Some(checked) = aria.get("aria-checked") {
            self.update_state(&[State::Checked(match checked.as_str() {
                "true" => gtk::AccessibleTristate::True,
                "mixed" => gtk::AccessibleTristate::Mixed,
                _ => gtk::AccessibleTristate::False,
            })]);
        }
    }

    pub fn native_widget(&self) -> Option<Rc<Native>> {
        self.imp().native.borrow().clone()
    }

    pub fn has_children(&self) -> bool {
        self.imp()
            .data
            .borrow()
            .as_ref()
            .is_some_and(|d| !d.children.is_empty())
    }

    /// Only what differs is placed or drawn again.
    pub fn set(&self, new: Element) {
        let imp = self.imp();
        let old = imp.data.borrow_mut().take();
        let old = old.as_ref();
        let is_other = |f: &dyn Fn(&Element) -> bool| old.is_none_or(f);
        let is_moved = is_other(&|o| o.rect != new.rect || o.transform != new.transform);
        let is_resized = is_other(&|o| o.rect[2..] != new.rect[2..]);
        let is_cut = is_other(&|o| o.clips != new.clips || border(o) != border(&new));
        let is_redrawn = is_resized
            || is_cut
            || is_other(&|o| {
                o.look != new.look
                    || o.opacity != new.opacity
                    || o.radii != new.radii
                    || o.clips_corners != new.clips_corners
            });
        if is_other(&|o| o.is_inert != new.is_inert) {
            self.update_state(&[gtk::accessible::State::Hidden(new.is_inert)]);
        }
        if is_other(&|o| o.aria != new.aria) {
            self.say(&new.aria);
        }
        if let Look::Text(text) = &new.look {
            let content =
                |o: &Element| matches!(&o.look, Look::Text(t) if t.content == text.content);
            if !old.is_some_and(content) {
                self.update_property(&[gtk::accessible::Property::Label(&text.content)]);
            }
        } else {
            imp.letters.take();
        }
        imp.data.replace(Some(new));
        if is_moved && let Some(parent) = self.parent() {
            parent.queue_allocate();
        }
        if is_resized || is_cut {
            self.queue_allocate();
        }
        if is_redrawn {
            self.queue_draw();
        }
    }

    pub fn set_native(&self, native: Option<Rc<Native>>) {
        let imp = self.imp();
        let old = imp.native.borrow().clone();
        let is_same = match (&old, &native) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if is_same {
            return;
        }
        if let Some(old) = old
            && old.widget.parent().as_ref() == Some(self.upcast_ref())
        {
            old.widget.unparent();
        }
        if let Some(new) = &native {
            if new.widget.parent().is_some() {
                new.widget.unparent();
            }
            new.widget.set_parent(self);
        }
        imp.native.replace(native);
        self.queue_allocate();
    }

    /// Puts these into it, from the back to the front, and nothing else.
    pub fn arrange(&self, wanted: &[ByoElement]) {
        let imp = self.imp();
        let clips = imp
            .data
            .borrow()
            .as_ref()
            .is_some_and(|d| d.clips != [false; 2]);
        let old = imp.clip.borrow().clone();
        let clip = match (clips, old) {
            (true, None) => {
                let new: Clip = glib::Object::new();
                new.set_parent(self);
                Some(new)
            }
            (false, Some(old)) => {
                release(old.upcast_ref(), None);
                old.unparent();
                None
            }
            (_, old) => old,
        };
        imp.clip.replace(clip.clone());
        let holder: gtk::Widget = match clip {
            Some(clip) => {
                release(self.upcast_ref(), None);
                clip.upcast()
            }
            None => self.clone().upcast(),
        };
        let mut last: Option<gtk::Widget> = None;
        for child in wanted {
            let child: &gtk::Widget = child.upcast_ref();
            let parent = child.parent();
            let is_in = parent.as_ref() == Some(&holder);
            if parent.is_some() && !is_in {
                child.unparent();
            }
            if !is_in || child.prev_sibling() != last {
                child.insert_after(&holder, last.as_ref());
            }
            last = Some(child.clone());
        }
        release(&holder, last);
    }
}

/// Takes out the elements after that one, or all of them.
fn release(holder: &gtk::Widget, after: Option<gtk::Widget>) {
    let mut next = match after {
        Some(last) => last.next_sibling(),
        None => holder.first_child(),
    };
    while let Some(child) = next {
        next = child.next_sibling();
        if child.is::<ByoElement>() {
            child.unparent();
        }
    }
}

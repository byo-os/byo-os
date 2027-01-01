//! All that is in a window, below its title bar. It says how large it is, and has the element of the window in it.

use byo_compositor::engine::{Input, NodeId, Typing};
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib};

use crate::element::ByoElement;
use crate::inbox;

mod imp {
    use std::cell::Cell;

    use super::*;

    #[derive(Default)]
    pub struct Content {
        pub id: Cell<NodeId>,
        pub min: Cell<[f32; 2]>,
        /// How large it wants to be, which only counts if people can't change that
        pub wanted: Cell<[f32; 2]>,
        /// Width, height and scale, as the engine knows them
        pub told: Cell<[f32; 3]>,
        /// Accents, and input methods for languages with more letters than keys
        pub input_method: gtk::IMMulticontext,
        pub is_typing: Cell<bool>,
        /// A question is in front of it, whose field has the input method.
        pub is_behind: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Content {
        const NAME: &'static str = "ByoContent";
        type Type = super::Content;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Content {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Content {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let i = usize::from(orientation == gtk::Orientation::Vertical);
            let min = self.min.get()[i].ceil() as i32;
            let wanted = self.wanted.get()[i].ceil() as i32;
            (min, wanted.max(min), -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _: i32) {
            if let Some(root) = self.obj().root() {
                root.measure(gtk::Orientation::Horizontal, -1);
                root.allocate(width, height, -1, None);
            }
            // Menus are in it, too, but have a surface of their own, which has to be told that it may have moved.
            let mut next = self.obj().first_child();
            while let Some(child) = next {
                if let Some(menu) = child.downcast_ref::<gtk::Popover>() {
                    menu.present();
                }
                next = child.next_sibling();
            }
            self.obj().tell(width as f32, height as f32);
        }
    }
}

glib::wrapper! {
    pub struct Content(ObjectSubclass<imp::Content>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Content {
    pub fn new(id: NodeId) -> Self {
        let new: Self = glib::Object::new();
        new.imp().id.set(id);
        new.set_hexpand(true);
        new.set_vexpand(true);
        new
    }

    pub fn id(&self) -> NodeId {
        self.imp().id.get()
    }

    pub fn set_sizes(&self, min: [f32; 2], wanted: [f32; 2]) {
        let imp = self.imp();
        if imp.min.replace(min) != min || imp.wanted.replace(wanted) != wanted {
            self.queue_resize();
        }
    }

    pub fn root(&self) -> Option<ByoElement> {
        self.first_child().and_downcast()
    }

    pub fn set_root(&self, root: &ByoElement) {
        if self.root().as_ref() == Some(root) {
            return;
        }
        if let Some(old) = self.root() {
            old.unparent();
        }
        if root.parent().is_some() {
            root.unparent();
        }
        // Before a menu that is open
        root.insert_before(self, self.first_child().as_ref());
    }

    /// The buttons of the window are on top of it, so a toolbar there is its title bar.
    pub fn is_below_buttons(&self) -> bool {
        self.parent().is_some_and(|p| p.is::<gtk::Overlay>())
    }

    /// Tells the engine how large it is, if it doesn't know.
    pub fn tell(&self, width: f32, height: f32) {
        let surface = self.native().and_then(|n| n.surface());
        let scale = surface.map_or(self.scale_factor() as f32, |s| s.scale() as f32);
        let new = [width, height, scale];
        if self.imp().told.replace(new) != new {
            inbox::push(Input::Resize {
                window: self.id(),
                width,
                height,
                scale,
            });
        }
    }

    pub fn input_method(&self) -> gtk::IMMulticontext {
        self.imp().input_method.clone()
    }

    pub fn is_typing(&self) -> bool {
        self.imp().is_typing.get()
    }

    /// Something that takes text has the focus, or nothing does. What an input method shows is below the caret, or
    /// the whole field if there is none.
    pub fn set_typing(&self, typing: &Typing, field: Option<&ByoElement>) {
        let method = &self.imp().input_method;
        let bounds = field.and_then(|f| f.compute_bounds(self));
        let is_on = typing.is_on && bounds.is_some();
        let was_on = self.imp().is_typing.replace(is_on);
        let Some(bounds) = bounds.filter(|_| is_on) else {
            // That would take it away from the field of a question.
            if !self.imp().is_behind.get() {
                method.reset();
                method.focus_out();
            }
            return;
        };
        let [x, y, width, height] = match typing.caret {
            Some([x, y, w, h]) => [bounds.x() + x, bounds.y() + y, w.max(1.0), h],
            None => [bounds.x(), bounds.y(), bounds.width(), bounds.height()],
        }
        .map(|v| v as i32);
        method.set_cursor_location(&gdk::Rectangle::new(x, y, width, height));
        method.set_input_purpose(match typing.purpose.as_deref() {
            Some("password") => gtk::InputPurpose::Password,
            Some("email") => gtk::InputPurpose::Email,
            Some("number") => gtk::InputPurpose::Number,
            Some("url") => gtk::InputPurpose::Url,
            _ => gtk::InputPurpose::FreeForm,
        });
        if !was_on && !self.imp().is_behind.get() {
            method.focus_in();
        }
    }

    /// A question has come in front of it, or has gone.
    pub fn set_behind(&self, is_behind: bool) {
        let imp = self.imp();
        if imp.is_behind.replace(is_behind) == is_behind || !imp.is_typing.get() {
            return;
        }
        if is_behind {
            imp.input_method.reset();
            imp.input_method.focus_out();
        } else {
            imp.input_method.focus_in();
        }
    }

    /// The scale has changed, so letters have to be drawn again.
    pub fn scale_changed(&self) {
        if self.width() > 0 {
            self.tell(self.width() as f32, self.height() as f32);
        }
        fn redraw(widget: &gtk::Widget) {
            widget.queue_draw();
            let mut next = widget.first_child();
            while let Some(child) = next {
                redraw(&child);
                next = child.next_sibling();
            }
        }
        redraw(self.upcast_ref());
    }
}

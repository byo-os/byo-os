//! Real widgets of GTK and Adwaita for those in `platforms/WIDGETS.md`

mod bars;
mod button;
mod checks;
mod choices;
mod link;
mod progress;
mod select;
mod slider;
mod source_item;
mod spinner;
mod stepper;
mod text_frame;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::AdwWindowExt;
use byo_compositor::engine::{Asking, Input, Measured, NodeId, Widget, Widgets};
use byo_host_gtk::props::{self, Props};
use gtk::prelude::*;
use gtk::{gdk, glib};

use crate::content::Content;
use crate::{inbox, menus};

pub use bars::{note, settle};

/// All that this host has, for `types`
pub const TYPES: [&str; 23] = [
    "window",
    "menu",
    "alert",
    "file-dialog",
    "color-dialog",
    "font-dialog",
    "font-family-dialog",
    "menu-button",
    "button",
    "checkbox",
    "switch",
    "radio-group",
    "segmented",
    "select",
    "slider",
    "stepper",
    "progress-bar",
    "spinner",
    "hyperlink",
    "toolbar",
    "button-group",
    "source-item",
    "text-frame",
];

/// Sizes that Adwaita has no classes for, and what it only does for its own containers
const STYLE: &str = "
.byo-window-buttons { margin: 6px; }
button.byo-sm, .byo-sm button { min-height: 20px; padding: 2px 8px; font-size: smaller; }
.linked:not(.byo-lg):not(.byo-xl) > button { padding-left: 10px; padding-right: 10px; }
button.byo-lg, .byo-lg button { min-height: 30px; padding: 6px 20px; }
button.byo-xl, .byo-xl button { min-height: 36px; padding: 8px 26px; font-size: larger; }
button.image-button.byo-sm { min-width: 20px; padding: 2px; }
button.image-button.byo-lg { min-width: 30px; padding: 6px; }
button.image-button.byo-xl { min-width: 36px; padding: 8px; }
label.byo-sm, .byo-sm:not(button) > label { font-size: smaller; }
label.byo-xl, .byo-xl:not(button) > label { font-size: larger; }
.toolbar.byo-bar { padding: 0; }
.byo-header, .byo-window-buttons { transition: filter 200ms ease-out; }
.byo-header:backdrop, .byo-has-header .byo-window-buttons:backdrop { filter: opacity(0.5); }
button.osd.byo-tool { min-width: 24px; min-height: 24px; }
.linked button.byo-middle { border-radius: 0; margin-left: -1px; }
.linked button.byo-last:dir(ltr), .linked button.byo-first:dir(rtl) { border-top-left-radius: 0; border-bottom-left-radius: 0; margin-left: -1px; }
.linked button.byo-first:dir(ltr), .linked button.byo-last:dir(rtl) { border-top-right-radius: 0; border-bottom-right-radius: 0; }
button.byo-link { min-height: 0; padding: 0; }
button.byo-link.term { color: inherit; }
.byo-row, .byo-row > row { min-height: 0; margin: 0; padding: 0; }
.byo-row > row.byo-over { box-shadow: inset 0 0 0 2px @accent_bg_color; }
entry.byo-frame { min-width: 0; min-height: 0; padding: 0; }
.byo-badge { min-width: 8px; padding: 1px 5px; border-radius: 9999px; background-color: @accent_bg_color; color: @accent_fg_color; }
";

/// What GTK writes its own labels in, such as `Cantarell` of `Cantarell 11`
pub fn system_font() -> Option<String> {
    let font = gtk::Settings::default()?.gtk_font_name()?;
    let font = gtk::pango::FontDescription::from_string(&font).family()?;
    Some(font.into())
}

pub fn load_style() {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let provider = gtk::CssProvider::new();
    provider.load_from_string(STYLE);
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

/// How large icons in buttons and rows are, as in all of GTK
const ICON: i32 = 16;

/// The name of the icon that the theme of the desktop has for one of these
fn icon(names: &str) -> Option<String> {
    let theme = gtk::IconTheme::for_display(&gdk::Display::default()?);
    props::theme_icons(names)
        .into_iter()
        .find(|name| theme.has_icon(name))
}

fn set_class(widget: &impl IsA<gtk::Widget>, class: &str, is_on: bool) {
    match is_on {
        true => widget.add_css_class(class),
        false => widget.remove_css_class(class),
    }
}

/// What a widget tells the daemon that it is from
pub struct Teller {
    node: NodeId,
    /// Its props are being set, which isn't what someone has done.
    is_quiet: Cell<bool>,
}

impl Teller {
    fn tell(&self, event: &str, props: &[(&str, &str)]) {
        if self.is_quiet.get() {
            return;
        }
        let props = props
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()));
        inbox::push(Input::Widget {
            node: self.node,
            event: event.to_owned(),
            props: props.collect(),
        });
    }

    fn change(&self, value: &str) {
        self.tell("change", &[("value", value)]);
    }

    fn check(&self, checked: bool) {
        self.tell(
            "change",
            &[("checked", if checked { "true" } else { "false" })],
        );
    }
}

/// A box that our layout has reserved in a widget
pub struct Slot {
    pub name: String,
    /// `x y width height` in the widget
    pub rect: [f32; 4],
    /// The app has put nothing into it.
    pub is_empty: bool,
}

/// One of the widgets
trait Kind {
    fn widget(&self) -> gtk::Widget;

    /// Shows what these say, all of it.
    fn set(&self, props: Props);

    /// The part of it that has the ring while it has the focus
    fn focused(&self) -> gtk::Widget {
        self.widget()
    }

    /// The part of it that has its name for screen readers
    fn named(&self) -> gtk::Widget {
        self.focused()
    }

    /// A key that nobody else had a use for. Most widgets are moved and pressed by the daemon.
    fn key(&self, _key: &str) {}

    /// How wide it is at least if nobody says anything about that
    fn width(&self) -> i32 {
        0
    }

    /// How narrow it can be, if its label isn't cut off then
    fn min_width(&self) -> Option<i32> {
        None
    }

    /// Whether GTK gives it what people do with pointers. Otherwise, the engine gets that, as if we had drawn it.
    fn takes_pointers(&self) -> bool {
        true
    }

    /// The pointer is on its element, or not any more. Only those hear it that don't take pointers.
    fn hover(&self, _is_over: bool) {}

    /// Where the boxes in it are
    fn place(&self, _slots: &[Slot]) {}

    /// What it needs around others that are in it: top, right, bottom and left
    fn insets(&self) -> [f32; 4] {
        [0.0; 4]
    }
}

pub struct Native {
    pub widget: gtk::Widget,
    name: String,
    kind: Box<dyn Kind>,
    teller: Rc<Teller>,
    has_focus: Cell<bool>,
    /// What shows the ring at the moment
    ring: RefCell<Option<gtk::Widget>>,
}

thread_local! {
    static NATIVES: RefCell<HashMap<NodeId, Rc<Native>>> = RefCell::default();
}

fn make(node: NodeId, name: &str) -> Option<Native> {
    let teller = Rc::new(Teller {
        node,
        is_quiet: Cell::new(false),
    });
    let kind: Box<dyn Kind> = match name {
        "button" => Box::new(button::Button::new(&teller)),
        "checkbox" => Box::new(checks::Checkbox::new(&teller)),
        "switch" => Box::new(checks::Switch::new(&teller)),
        "radio-group" => Box::new(choices::Radios::new(&teller)),
        "segmented" => Box::new(choices::Segments::new(&teller)),
        "select" => Box::new(select::Select::new(&teller)),
        "slider" => Box::new(slider::Slider::new(&teller)),
        "stepper" => Box::new(stepper::Stepper::new(&teller)),
        "progress-bar" => Box::new(progress::Progress::new()),
        "spinner" => Box::new(spinner::Spinner::new()),
        "hyperlink" => Box::new(link::Link::new(&teller)),
        "button-group" => Box::new(bars::Group::new()),
        "source-item" => Box::new(source_item::SourceItem::new()),
        "text-frame" => Box::new(text_frame::TextFrame::new()),
        _ => {
            eprintln!("byo-host-gtk: there is no widget {name}");
            return None;
        }
    };
    Some(Native {
        widget: kind.widget(),
        name: name.to_owned(),
        kind,
        teller,
        has_focus: Cell::default(),
        ring: RefCell::default(),
    })
}

/// The widget of a node, which now shows what its props say
fn updated(node: NodeId, name: &str, props: Props) -> Option<Rc<Native>> {
    if bars::is_only_style(name) {
        return None;
    }
    let known = NATIVES.with_borrow(|all| all.get(&node).cloned());
    let native = match known.filter(|n| n.name == name) {
        Some(native) => native,
        None => {
            let new = Rc::new(make(node, name)?);
            NATIVES.with_borrow_mut(|all| all.insert(node, new.clone()));
            new
        }
    };
    native.set(props);
    Some(native)
}

pub fn show(node: NodeId, widget: &Widget) -> Option<Rc<Native>> {
    let native = updated(node, &widget.name, Props(&widget.props))?;
    native.has_focus.set(widget.has_focus);
    Some(native)
}

/// Keys that nobody had a use for are for the widget with the focus.
pub fn key(key: &str) {
    let all: Vec<_> = NATIVES.with_borrow(|all| all.values().cloned().collect());
    if let Some(native) = all.iter().find(|n| n.has_focus.get()) {
        native.kind.key(key);
    }
}

/// Forgets those that were only measured, or are gone.
pub fn tidy() {
    let unused = NATIVES.with_borrow_mut(|all| {
        let unused = all.extract_if(|_, n| n.widget.parent().is_none());
        unused.collect::<Vec<_>>()
    });
    drop(unused);
}

/// GTK takes rings away after some seconds, which the engine doesn't know about.
pub fn show_rings() {
    // It would close if the focus went elsewhere. This comes again after that.
    if menus::is_open() {
        return;
    }
    let all: Vec<_> = NATIVES.with_borrow(|all| all.values().cloned().collect());
    for native in all {
        native.show_ring();
    }
    // It gives the focus to the first button of a new window, and to whatever is pressed.
    for window in gtk::Window::list_toplevels() {
        // Dialogs for files are windows, too, and a question is in one of ours. Both have a focus of their own.
        let window = window.downcast::<adw::Window>().ok();
        let window = window.filter(|w| w.visible_dialog().is_none());
        let focus = window.as_ref().and_then(gtk::prelude::GtkWindowExt::focus);
        let is_ours = |f: &gtk::Widget| {
            let has_ring = |n: &Rc<Native>| n.has_focus.get() && f.is_ancestor(&n.widget);
            f.ancestor(gtk::Popover::static_type()).is_some()
                || NATIVES.with_borrow(|all| {
                    all.values()
                        .any(|n| has_ring(n) || n.has_focus.get() && *f == n.widget)
                })
        };
        if let Some(window) = window.filter(|_| focus.is_some_and(|f| !is_ours(&f))) {
            gtk::prelude::GtkWindowExt::set_focus(&window, None::<&gtk::Widget>);
        }
    }
}

impl Native {
    fn set(&self, props: Props) {
        self.teller.is_quiet.set(true);
        let widget = &self.widget;
        let sizes = [("sm", "byo-sm"), ("lg", "byo-lg"), ("xl", "byo-xl")];
        for (size, class) in sizes {
            match props.get("size") == Some(size) {
                true => widget.add_css_class(class),
                false => widget.remove_css_class(class),
            }
        }
        widget.set_sensitive(!props.has("disabled"));
        widget.set_tooltip_text(props.get("tooltip"));
        self.kind.set(props);
        if let Some(label) = props.get("aria-label") {
            let named = self.kind.named();
            named.update_property(&[gtk::accessible::Property::Label(label)]);
        }
        self.teller.is_quiet.set(false);
        // With a label next to it, one can do without.
        let needs_it = self.name == "source-item"
            || self.name == "button" && (props.has("toolbar") || props.text("label").is_empty());
        if let Some(names) = props.get("icon").filter(|i| needs_it && !i.is_empty())
            && !props.has("drawn-icon")
            && icon(names).is_none()
        {
            let size = ICON.to_string();
            self.teller
                .tell("no-icon", &[("icon", names), ("size", &size)]);
        }
    }

    /// The ring is where the engine has the focus. All keys go there, so what GTK thinks only matters to screen readers.
    pub fn show_ring(&self) {
        let flags = gtk::StateFlags::FOCUSED | gtk::StateFlags::FOCUS_VISIBLE;
        let wanted = self.has_focus.get().then(|| self.kind.focused());
        let old = self.ring.borrow().clone();
        if let Some(old) = old.filter(|o| Some(o) != wanted.as_ref()) {
            old.unset_state_flags(flags);
            if wanted.is_none() && old.state_flags().contains(gtk::StateFlags::FOCUS_WITHIN) {
                let window = old.root().and_downcast::<gtk::Window>();
                if let Some(window) = window {
                    gtk::prelude::GtkWindowExt::set_focus(&window, None::<&gtk::Widget>);
                }
            }
        }
        if let Some(new) = &wanted {
            // A menu of it can have it already.
            let has_it = new.state_flags().contains(gtk::StateFlags::FOCUS_WITHIN);
            if new.is_mapped() && !has_it {
                new.grab_focus();
            }
            new.set_state_flags(flags, false);
        }
        self.ring.replace(wanted);
    }

    /// Puts it into its element. It can't be smaller than GTK lets it.
    pub fn allocate(&self, [width, height]: [f32; 2]) {
        let (least, ..) = self.widget.measure(gtk::Orientation::Horizontal, -1);
        let width = (width.round() as i32).max(least);
        let (least, ..) = self.widget.measure(gtk::Orientation::Vertical, width);
        let height = (height.round() as i32).max(least);
        self.widget.allocate(width, height, -1, None);
    }

    fn measure(&self) -> Measured {
        let (least, width, ..) = self.widget.measure(gtk::Orientation::Horizontal, -1);
        let width = width.max(self.kind.width());
        let (_, height, ..) = self.widget.measure(gtk::Orientation::Vertical, width);
        Measured {
            width: width as f32,
            height: height as f32,
            min_width: self.kind.min_width().map(|w| w.max(least) as f32),
            insets: self.kind.insets(),
        }
    }

    pub fn takes_pointers(&self) -> bool {
        self.kind.takes_pointers()
    }

    pub fn hover(&self, is_over: bool) {
        self.kind.hover(is_over);
    }

    pub fn place(&self, slots: &[Slot]) {
        self.kind.place(slots);
    }
}

/// Tells the engine how large they want to be.
pub struct Sizes;

impl Widgets for Sizes {
    fn measure(&mut self, asked: &Asking) -> Measured {
        let native = updated(asked.entity.to_bits(), asked.name, Props(&asked.props.0));
        native.map_or_else(Measured::default, |n| n.measure())
    }
}

/// Where a widget is in its window, for what comes out of it
fn place(widget: &gtk::Widget) -> Option<String> {
    let content = widget.ancestor(Content::static_type())?;
    let bounds = widget.compute_bounds(&content)?;
    let all = [bounds.x(), bounds.y(), bounds.width(), bounds.height()];
    Some(all.map(|v| format!("{v:.1}")).join(" "))
}

/// A row above a widget: a label at its start, and a text at its end
struct Above {
    row: gtk::Box,
    start: gtk::Label,
    end: gtk::Label,
}

impl Above {
    fn new() -> Self {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let (start, end) = (gtk::Label::new(None), gtk::Label::new(None));
        start.set_hexpand(true);
        start.set_xalign(0.0);
        end.add_css_class("dim-label");
        end.add_css_class("numeric");
        row.append(&start);
        row.append(&end);
        Self { row, start, end }
    }

    fn set(&self, start: &str, end: &str) {
        self.start.set_label(start);
        self.end.set_label(end);
        self.row.set_visible(!start.is_empty() || !end.is_empty());
    }
}

/// Calls it once nothing else is to be done, when GTK has finished with what has just happened.
fn later(f: impl FnOnce() + 'static) {
    glib::idle_add_local_once(f);
}

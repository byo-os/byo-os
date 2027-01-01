//! Toolbars and groups of buttons. What is in them are elements that our layout places, and header bars of Adwaita have no
//! background, so all there is to them are style classes of their elements, and the name below a group.

use std::cell::RefCell;
use std::collections::HashMap;

use byo_compositor::engine::{Look, NodeId};
use byo_host_gtk::props::Props;
use gtk::glib;
use gtk::prelude::*;

use super::{Kind, set_class};
use crate::content::Content;
use crate::element::ByoElement;

#[derive(Clone, Copy, PartialEq)]
enum Bar {
    Toolbar,
    Group { has_separators: bool },
}

thread_local! {
    static BARS: RefCell<HashMap<NodeId, (glib::WeakRef<ByoElement>, Bar)>> = RefCell::default();
}

/// Whether there is nothing of GTK for it
pub fn is_only_style(name: &str) -> bool {
    name == "toolbar"
}

/// Remembers it if it is one of these.
pub fn note(id: NodeId, element: &ByoElement, look: &Look) {
    let bar = match look {
        Look::Widget(widget) => match widget.name.as_str() {
            "toolbar" => Some(Bar::Toolbar),
            "button-group" => Some(Bar::Group {
                has_separators: Props(&widget.props).has("separators"),
            }),
            _ => None,
        },
        _ => None,
    };
    let is_toolbar = bar == Some(Bar::Toolbar);
    let old = BARS.with_borrow_mut(|all| match bar {
        Some(bar) => all.insert(id, (element.downgrade(), bar)),
        None => all.remove(&id),
    });
    if bar.is_none() && old.is_none() {
        return;
    }
    // Buttons of Adwaita look at this class around them.
    set_class(element, "toolbar", is_toolbar);
    set_class(element, "byo-bar", is_toolbar);
    if !is_toolbar {
        element.remove_css_class("byo-header");
    }
    if !matches!(bar, Some(Bar::Group { .. })) {
        element.remove_css_class("linked");
    }
}

/// What depends on where they are, and on what is in them, once all of that is known. Returns the content of windows that have a
/// toolbar in their title bar.
pub fn settle() -> Vec<Content> {
    let all: Vec<(ByoElement, Bar)> = BARS.with_borrow_mut(|all| {
        let element = |(element, _): &(glib::WeakRef<ByoElement>, Bar)| {
            element.upgrade().filter(|e| e.parent().is_some())
        };
        all.retain(|_, known| element(known).is_some());
        let known = all.values();
        known
            .filter_map(|known| Some((element(known)?, known.1)))
            .collect()
    });
    let mut headers = Vec::new();
    for (element, bar) in all {
        match bar {
            Bar::Toolbar => {
                let window = title_bar_of(&element);
                set_class(&element, "byo-header", window.is_some());
                headers.extend(window);
            }
            Bar::Group { has_separators } => link(&element, has_separators),
        }
    }
    headers
}

/// The content of its window, if it is next to the buttons of that
fn title_bar_of(toolbar: &ByoElement) -> Option<Content> {
    let content = toolbar.ancestor(Content::static_type());
    let content = content.and_downcast::<Content>()?;
    (content.is_below_buttons() && toolbar.top().abs() < 1.0).then_some(content)
}

/// Buttons are only joined if one has to see that they belong together.
fn link(group: &ByoElement, has_separators: bool) {
    let mut buttons = Vec::new();
    collect_buttons(group, &mut buttons);
    let is_on = |b: &gtk::Widget| b.state_flags().contains(gtk::StateFlags::CHECKED);
    let is_linked = has_separators || buttons.iter().any(is_on);
    set_class(group, "linked", is_linked);
    for button in &buttons {
        let has_color = ["suggested-action", "destructive-action", "osd"]
            .into_iter()
            .any(|class| button.has_css_class(class));
        set_class(button, "flat", !is_linked && !has_color);
    }
}

fn collect_buttons(element: &ByoElement, found: &mut Vec<gtk::Widget>) {
    for inside in element.inside() {
        match inside.native_widget() {
            Some(native) if native.widget.has_css_class("byo-tool") => {
                found.push(native.widget.clone());
            }
            _ => collect_buttons(&inside, found),
        }
    }
}

/// The name below a group, if toolbars have names
pub struct Group(gtk::Label);

impl Group {
    pub fn new() -> Self {
        let name = gtk::Label::new(None);
        name.set_valign(gtk::Align::End);
        name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        name.add_css_class("caption");
        Self(name)
    }
}

impl Kind for Group {
    fn widget(&self) -> gtk::Widget {
        self.0.clone().upcast()
    }

    fn set(&self, props: Props) {
        let label = props.text("label").trim_end_matches('…');
        self.0.set_label(label);
        self.0
            .set_visible(props.has("caption") && !label.is_empty());
    }

    fn takes_pointers(&self) -> bool {
        false
    }

    fn insets(&self) -> [f32; 4] {
        let (_, height, ..) = self.0.measure(gtk::Orientation::Vertical, -1);
        [0.0, 0.0, height as f32, 0.0]
    }
}

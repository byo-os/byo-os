use byo::tree::ObjectState;
use byo_runtime::{
    Action,
    navigation::{Navigation, SPLIT_WIDTH, sidebar_id},
};
use gtk4::{Box as Row, Button, Orientation, Widget, glib, prelude::*};
use std::collections::HashMap;

pub fn create(emit: impl Fn(Action) + 'static) -> Widget {
    let outer = Row::new(Orientation::Vertical, 8);
    let back = Button::with_label("‹  Back");
    back.set_halign(gtk4::Align::Start);
    back.connect_clicked(move |_| emit(Action::Back));
    outer.append(&back);
    outer.append(&Row::new(Orientation::Horizontal, 12));
    let keys = gtk4::EventControllerKey::new();
    keys.connect_key_pressed(move |_, key, _, mods| {
        use gtk4::gdk::{Key, ModifierType};
        if back.is_visible()
            && ((key == Key::Left && mods.contains(ModifierType::ALT_MASK))
                || (key == Key::bracketleft && mods.contains(ModifierType::CONTROL_MASK)))
        {
            back.emit_clicked();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    outer.add_controller(keys);
    outer.upcast()
}

pub fn link(
    outer: &Widget,
    obj: &ObjectState,
    widgets: &HashMap<String, Widget>,
    tree: &byo::tree::ObjectTree,
) -> gtk4::WidgetPaintable {
    let row = outer.last_child().unwrap().downcast::<Row>().unwrap();
    let sidebar = sidebar_id(&obj.id);
    let mut prev = None;
    for key in &obj.children {
        let child = &widgets[key];
        if *key == sidebar {
            child.set_hexpand(true);
        }
        if child.parent().as_ref() != Some(row.upcast_ref()) {
            super::detach(child);
            row.insert_child_after(child, prev);
        } else {
            row.reorder_child_after(child, prev);
        }
        prev = Some(child);
    }
    let panes = [
        Navigation::for_view(obj, false),
        Navigation::for_view(obj, true),
    ];
    let children: Vec<_> = obj
        .children
        .iter()
        .map(|key| {
            let node = tree.get(key).unwrap();
            let hidden = super::text(node, "class")
                .split_whitespace()
                .any(|c| c == "hidden");
            (widgets[key].downgrade(), *key == sidebar, hidden)
        })
        .collect();
    let refresh = move |outer: &Widget| {
        let state = panes[(outer.width() >= SPLIT_WIDTH) as usize];
        outer.first_child().unwrap().set_visible(state.back);
        for (weak, side, hidden) in &children {
            if let Some(child) = weak.upgrade() {
                child.set_visible(!hidden && if *side { state.sidebar } else { state.content });
            }
        }
    };
    refresh(outer);
    // Listen only for allocation changes. Resizing never generates a BYO event.
    let observer = gtk4::WidgetPaintable::new(Some(outer));
    observer.connect_invalidate_size(move |observer| {
        if let Some(outer) = observer.widget() {
            refresh(&outer);
        }
    });
    observer
}

use byo::tree::ObjectState;
use byo_runtime::{
    Action,
    navigation::{BACK_EDGE, Drag, Navigation, SLIDE_MS, SPLIT_WIDTH, back_drag, sidebar_id},
};
use gtk4::{Box as Row, Button, Orientation, Stack, StackTransitionType, Widget, glib, prelude::*};
use std::{cell::Cell, collections::HashMap, rc::Rc};

pub fn create(emit: impl Fn(Action) + 'static) -> Widget {
    let outer = Row::new(Orientation::Vertical, 8);
    let back = Button::with_label("‹  Back");
    back.set_halign(gtk4::Align::Start);
    back.connect_clicked(move |_| emit(Action::Back));
    outer.append(&back);

    let stack = Stack::new();
    stack.set_hhomogeneous(false);
    stack.set_vhomogeneous(false);
    stack.set_transition_duration(SLIDE_MS);
    for name in ["both", "sidebar", "content"] {
        let orientation = if name == "both" {
            Orientation::Horizontal
        } else {
            Orientation::Vertical
        };
        stack.add_named(&Row::new(orientation, 12), Some(name));
    }
    let overlay = gtk4::Overlay::new();
    overlay.set_child(Some(&stack));
    let progress = gtk4::ProgressBar::new();
    progress.set_valign(gtk4::Align::Start);
    progress.set_can_target(false);
    progress.set_visible(false);
    overlay.add_overlay(&progress);
    outer.append(&overlay);
    let drag = gesture(&overlay, &back, &progress);
    let keys = gtk4::EventControllerKey::new();
    keys.connect_key_pressed(move |_, key, _, mods| {
        use gtk4::gdk::{Key, ModifierType};
        if key == Key::Escape && progress.is_visible() {
            drag.reset();
            progress.set_visible(false);
            return glib::Propagation::Stop;
        }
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

fn gesture(
    overlay: &gtk4::Overlay,
    back: &Button,
    progress: &gtk4::ProgressBar,
) -> gtk4::GestureDrag {
    use gtk4::EventSequenceState::{Claimed, Denied};
    let drag = gtk4::GestureDrag::new();
    let active = Rc::new(Cell::new(None));
    let begin = active.clone();
    let visible = back.downgrade();
    drag.connect_drag_begin(move |gesture, x, _| {
        begin.set(None);
        if !(0.0..=BACK_EDGE).contains(&x) || !visible.upgrade().is_some_and(|b| b.is_visible()) {
            gesture.set_state(Denied);
            return;
        }
        begin.set(gesture.widget().map(|w| w.width()));
    });
    let moving = active.clone();
    let bar = progress.clone();
    drag.connect_drag_update(move |gesture, x, y| {
        let Some(width) = moving.get() else { return };
        let decision = back_drag(width.into(), x, y);
        if decision == Drag::Reject || gesture.widget().is_none_or(|w| w.width() != width) {
            moving.set(None);
            bar.set_visible(false);
            gesture.set_state(Denied);
        } else if decision != Drag::Pending {
            gesture.set_state(Claimed);
            bar.set_fraction((x / f64::from(width)).clamp(0., 1.));
            bar.set_visible(true);
        }
    });
    let cancelled = active.clone();
    let bar = progress.clone();
    drag.connect_cancel(move |_, _| {
        cancelled.set(None);
        bar.set_visible(false);
    });
    let back = back.clone();
    let bar = progress.clone();
    drag.connect_drag_end(move |gesture, x, y| {
        let claimed = bar.is_visible();
        bar.set_visible(false);
        let Some(width) = active.take() else { return };
        if claimed
            && back.is_visible()
            && gesture.widget().is_some_and(|w| w.width() == width)
            && back_drag(width.into(), x, y) == Drag::Commit
        {
            back.emit_clicked();
        }
    });
    overlay.add_controller(drag.clone());
    drag
}

pub(super) fn stack(outer: &Widget) -> Stack {
    outer
        .last_child()
        .unwrap()
        .downcast::<gtk4::Overlay>()
        .unwrap()
        .child()
        .unwrap()
        .downcast()
        .unwrap()
}

pub fn link(
    outer: &Widget,
    obj: &ObjectState,
    widgets: &HashMap<String, Widget>,
    tree: &byo::tree::ObjectTree,
) -> gtk4::WidgetPaintable {
    let sidebar = sidebar_id(&obj.id);
    let reverse = super::text(obj, "first") == "content";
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
    let refresh = move |outer: &Widget, animate: bool| {
        let state = panes[(outer.width() >= SPLIT_WIDTH) as usize];
        let back = outer.first_child().unwrap();
        back.set_visible(state.back);
        let stack = stack(outer);
        let page = |name: &str| {
            stack
                .child_by_name(name)
                .unwrap()
                .downcast::<Row>()
                .unwrap()
        };
        let (wide, left, right) = (page("both"), page("sidebar"), page("content"));
        let both = state.sidebar && state.content;
        let mut last: [Option<Widget>; 3] = [None, None, None];
        for (weak, side, hidden) in &children {
            let Some(child) = weak.upgrade() else {
                continue;
            };
            let (row, idx) = if both {
                (&wide, 0)
            } else if *side {
                (&left, 1)
            } else {
                (&right, 2)
            };
            if *side {
                child.set_hexpand(true);
            }
            child.set_visible(!hidden);
            if child.parent().as_ref() != Some(row.upcast_ref()) {
                super::detach(&child);
                row.insert_child_after(&child, last[idx].as_ref());
            } else if child.prev_sibling() != last[idx] {
                row.reorder_child_after(&child, last[idx].as_ref());
            }
            last[idx] = Some(child);
        }
        let name = if both {
            "both"
        } else if state.content {
            "content"
        } else {
            "sidebar"
        };
        if stack.visible_child_name().as_deref() == Some(name) {
            return;
        }
        let slide = animate
            && !both
            && stack.visible_child_name().as_deref() != Some("both")
            && stack.settings().is_gtk_enable_animations();
        let effect = if !slide {
            StackTransitionType::None
        } else if state.content != reverse {
            StackTransitionType::SlideLeft
        } else {
            StackTransitionType::SlideRight
        };
        stack.set_visible_child_full(name, effect);
    };
    refresh(outer, outer.is_mapped());
    let observer = gtk4::WidgetPaintable::new(Some(outer));
    observer.connect_invalidate_size(move |observer| {
        if let Some(outer) = observer.widget() {
            refresh(&outer, false);
        }
    });
    observer
}

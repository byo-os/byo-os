//! Native single-choice controls. Reuse their children on selection changes.
use super::{Action, ObjectState, Orientation, Row, Widget, text};
use byo_runtime::controls::options;
use gtk4::{CheckButton, ToggleButton, prelude::*};

pub fn update(row: &Row, node: &ObjectState, emit: impl Fn(Action) + Clone + 'static) {
    let radio = node.kind.as_type() == Some("radio-group");
    row.set_orientation(if radio && !node.props.contains_key("inline") {
        Orientation::Vertical
    } else {
        Orientation::Horizontal
    });
    row.set_spacing(if radio { 12 } else { 0 });
    if !radio {
        row.add_css_class("linked");
    }
    let mut next = row.first_child();
    let mut group: Option<Widget> = None;
    let options = options(text(node, "options"));
    let selected =
        byo_runtime::controls::chosen(node.kind.as_type().unwrap(), &options, text(node, "value"));
    for (i, (value, label)) in options.into_iter().enumerate() {
        // A retained button is bound to its original value. Replace it
        // and following buttons if an app reorders its option list.
        if next.as_ref().is_some_and(|w| w.widget_name() != value) {
            while let Some(child) = next.take() {
                next = child.next_sibling();
                row.remove(&child);
            }
        }
        let button = next.take().unwrap_or_else(|| {
            let callback = emit.clone();
            let choice = value.to_owned();
            let widget: Widget = if radio {
                let check = CheckButton::new();
                check.set_group(group.as_ref().and_then(|w| w.downcast_ref::<CheckButton>()));
                check.connect_toggled(move |b| {
                    if b.is_active() {
                        callback(Action::Change(choice.clone()))
                    }
                });
                check.upcast()
            } else {
                let segment = ToggleButton::new();
                segment.set_group(
                    group
                        .as_ref()
                        .and_then(|w| w.downcast_ref::<ToggleButton>()),
                );
                segment.set_hexpand(true);
                segment.connect_toggled(move |b| {
                    if b.is_active() {
                        callback(Action::Change(choice.clone()))
                    }
                });
                segment.upcast()
            };
            widget.set_widget_name(value);
            row.append(&widget);
            widget
        });
        let active = selected == Some(i);
        if let Some(button) = button.downcast_ref::<CheckButton>() {
            button.set_label(Some(label));
            button.set_active(active);
        } else if let Some(button) = button.downcast_ref::<ToggleButton>() {
            button.set_label(label);
            button.set_active(active);
        }
        next = button.next_sibling();
        if group.is_none() {
            group = Some(button);
        }
    }
    while let Some(child) = next.take() {
        next = child.next_sibling();
        row.remove(&child);
    }
}

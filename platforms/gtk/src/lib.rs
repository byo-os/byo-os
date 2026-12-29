//! GTK4 host for a single embedded BYO app. Enable the gtk feature on machines
//! with GTK development files. GTK owns its event loop and native measurements.
#![cfg(feature = "gtk")]

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use byo::{
    Command, EventKind,
    tree::{ObjectState, PropValue},
};
use byo_runtime::Runtime;
use gtk4::{
    Application, ApplicationWindow, Box as Row, Button, Label, Orientation, Widget, glib,
    prelude::*,
};

fn text<'a>(obj: &'a ObjectState, key: &str) -> &'a str {
    match obj.props.get(key) {
        Some(PropValue::Str(s)) => s,
        _ => "",
    }
}

struct Host {
    runtime: Runtime,
    widgets: HashMap<String, Widget>,
    windows: HashMap<String, ApplicationWindow>,
    update: Box<dyn FnMut(Command) -> Vec<Command>>,
}

/// Start a GTK application. Root app-windows fill the display in web mode.
/// Parented app-windows remain separate transient windows in either mode.
pub fn run(
    initial: Vec<Command>,
    update: impl FnMut(Command) -> Vec<Command> + 'static,
    web: bool,
) {
    let app = Application::builder()
        .flags(gtk4::gio::ApplicationFlags::NON_UNIQUE)
        .build();
    let host = Rc::new(RefCell::new(Host {
        runtime: Runtime::default(),
        widgets: HashMap::new(),
        windows: HashMap::new(),
        update: Box::new(update),
    }));
    app.connect_activate(move |app| Host::apply(&host, app, &initial, web));
    app.run_with_args::<&str>(&[]);
}

impl Host {
    fn apply(host: &Rc<RefCell<Self>>, app: &Application, commands: &[Command], web: bool) {
        let mut state = host.borrow_mut();
        let changes = state.runtime.apply(commands);
        let state = &mut *state;
        let mut present = vec![];
        for id in &changes.removed {
            if let Some(widget) = state.widgets.remove(id) {
                detach(&widget);
            }
            if let Some(window) = state.windows.remove(id) {
                window.destroy();
            }
        }
        for id in &changes.changed {
            let obj = state.runtime.tree().get(id).unwrap();
            let kind = obj.kind.as_type().unwrap_or("view");
            let weak = Rc::downgrade(host);
            let target = id.clone();
            let application = app.downgrade();
            let emit = move |kind| {
                let (Some(host), Some(app)) = (weak.upgrade(), application.upgrade()) else {
                    return;
                };
                let mut state = host.borrow_mut();
                let Some(event) = state.runtime.event(&target, kind, vec![]) else {
                    return;
                };
                let commands = (state.update)(event);
                drop(state);
                Host::apply(&host, &app, &commands, web);
            };
            let make = || -> Widget {
                match kind {
                    "text" => Label::new(None).upcast(),
                    "button" => {
                        let button = Button::new();
                        button.connect_clicked(move |_| emit(EventKind::Press));
                        button.upcast()
                    }
                    "app-window" => {
                        let window = ApplicationWindow::new(app);
                        let dialog = !text(obj, "parent").is_empty();
                        if dialog {
                            window.connect_close_request(move |_| {
                                emit(EventKind::Other("close".into()));
                                glib::Propagation::Stop
                            });
                        } else if web {
                            window.fullscreen();
                        }
                        let content = Row::new(Orientation::Vertical, 0);
                        window.set_child(Some(&content));
                        state.windows.insert(id.clone(), window);
                        present.push(id.clone());
                        content.upcast()
                    }
                    _ => Row::new(Orientation::Horizontal, 0).upcast(),
                }
            };
            let widget = state.widgets.entry(id.clone()).or_insert_with(make);
            style(widget, obj);
        }
        // Parents may arrive after their children in a batch.
        for id in &changes.changed {
            let obj = state.runtime.tree().get(id).unwrap();
            if let Some(win) = state.windows.get(id) {
                let parent = state.windows.get(text(obj, "parent"));
                win.set_transient_for(parent);
                win.set_modal(
                    parent.is_some()
                        && (obj.props.contains_key("modal") || obj.props.contains_key("sheet")),
                );
                win.set_destroy_with_parent(parent.is_some());
                win.set_title(Some(text(obj, "title")));
                win.set_deletable(text(obj, "closable") != "false");
                win.set_resizable(!obj.props.contains_key("fixed"));
                win.set_default_size(
                    text(obj, "width").parse().unwrap_or(360),
                    text(obj, "height").parse().unwrap_or(420),
                );
            }
            let Some(row) = state.widgets[id].downcast_ref::<Row>() else {
                continue;
            };
            let mut last: Option<&Widget> = None;
            for key in &obj.children {
                let child = &state.widgets[key];
                if child.parent().as_ref() != Some(row.upcast_ref()) {
                    detach(child);
                    row.insert_child_after(child, last);
                } else if child.prev_sibling().as_ref() != last {
                    row.reorder_child_after(child, last);
                }
                last = Some(child);
            }
        }
        present.sort_by_key(|id| state.windows[id].transient_for().is_some());
        for id in present {
            state.windows[&id].present();
        }
    }
}

fn detach(widget: &Widget) {
    if let Some(row) = widget.parent().and_then(|p| p.downcast::<Row>().ok()) {
        row.remove(widget);
    }
}

fn style(widget: &Widget, obj: &ObjectState) {
    let classes = text(obj, "class");
    let has = |token| classes.split_whitespace().any(|s| s == token);
    let spacing = |key: &str| {
        classes
            .split_whitespace()
            .find_map(|s| s.strip_prefix(key)?.parse::<u16>().ok())
            .map(|n| i32::from(n) * 4)
    };
    widget.set_widget_name(&obj.id);
    widget.set_size_request(spacing("w-").unwrap_or(-1), spacing("h-").unwrap_or(-1));
    widget.set_visible(!has("hidden"));
    widget.set_sensitive(!obj.props.contains_key("disabled"));
    widget.set_hexpand(has("flex-1") || has("w-full"));
    widget.set_vexpand(has("flex-1") || has("h-full"));
    if let Some(row) = widget.downcast_ref::<Row>() {
        row.set_orientation(if has("flex-col") {
            Orientation::Vertical
        } else {
            Orientation::Horizontal
        });
        row.set_spacing(spacing("gap-").unwrap_or(0));
        let p = spacing("p-").unwrap_or(if obj.kind.as_type() == Some("app-window") {
            20
        } else {
            0
        });
        row.set_margin_top(p);
        row.set_margin_bottom(p);
        row.set_margin_start(p);
        row.set_margin_end(p);
    } else if let Some(label) = widget.downcast_ref::<Label>() {
        label.set_label(text(obj, "content"));
        label.set_xalign(if has("text-left") { 0.0 } else { 0.5 });
    } else if let Some(button) = widget.downcast_ref::<Button>() {
        button.set_label(text(obj, "label"));
        if obj.props.contains_key("selected") {
            button.add_css_class("suggested-action");
        } else {
            button.remove_css_class("suggested-action");
        }
    }

    let label = widget.downcast_ref::<Label>().cloned().or_else(|| {
        widget
            .downcast_ref::<Button>()?
            .child()?
            .downcast::<Label>()
            .ok()
    });
    if let Some(label) = label {
        use gtk4::pango::{AttrFloat, AttrInt, AttrList, Weight};
        let attrs = AttrList::new();
        for class in classes.split_whitespace() {
            match class {
                "font-bold" => attrs.insert(AttrInt::new_weight(Weight::Bold)),
                "text-xl" => attrs.insert(AttrFloat::new_scale(1.25)),
                "text-3xl" => attrs.insert(AttrFloat::new_scale(2.0)),
                "text-8xl" => attrs.insert(AttrFloat::new_scale(6.0)),
                _ => {}
            }
        }
        label.set_attributes(Some(&attrs));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::byo_vec;

    #[test]
    #[ignore = "requires a display, e.g. xvfb-run -a cargo test -p byo-gtk --features gtk -- --ignored"]
    fn button_opens_a_native_dialog_and_closing_it_calls_the_app() {
        gtk4::init().unwrap();
        let app = Application::builder()
            .flags(gtk4::gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(None::<&gtk4::gio::Cancellable>).unwrap();
        let host = Rc::new(RefCell::new(Host {
            runtime: Runtime::default(),
            widgets: HashMap::new(),
            windows: HashMap::new(),
            update: Box::new(|event| match event {
                Command::Event {
                    kind: EventKind::Press,
                    ..
                } => byo_vec! {
                    +app-window question modal parent=main title="Continue?"
                    @button open disabled
                },
                Command::Event { kind, id, .. } if kind.as_str() == "close" && id == "question" => {
                    byo_vec! {
                        -app-window question
                        @button open ~disabled
                    }
                }
                _ => vec![],
            }),
        }));
        let start = byo_vec! { +app-window main { +button open label="Open" } };
        Host::apply(&host, &app, &start, true);
        let button = host.borrow().widgets["open"]
            .clone()
            .downcast::<Button>()
            .unwrap();
        button.emit_clicked();
        assert!(!button.is_sensitive());
        let dialog = host.borrow().windows["question"].clone();
        assert!(dialog.is_modal());
        assert_eq!(
            dialog.transient_for().unwrap(),
            host.borrow().windows["main"]
        );
        dialog.close();
        assert!(!host.borrow().windows.contains_key("question"));
        assert!(button.is_sensitive());
        host.borrow().windows["main"].destroy();
    }
}

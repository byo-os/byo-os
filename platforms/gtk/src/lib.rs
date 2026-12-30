//! GTK4 host for a single embedded BYO app. Enable the gtk feature on machines
//! with GTK development files. GTK owns its event loop and native measurements.
#![cfg(feature = "gtk")]

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use byo::{
    Command,
    tree::{ObjectState, PropValue},
};
use byo_runtime::{Action, Runtime};
use gtk4::{
    Application, ApplicationWindow, Box as Row, Button, CheckButton, Entry, Label, MenuButton,
    Orientation, Popover, Scale, Widget, glib, prelude::*,
};

fn text<'a>(obj: &'a ObjectState, key: &str) -> &'a str {
    match obj.props.get(key) {
        Some(PropValue::Str(s)) => s,
        _ => "",
    }
}

mod choices;
mod navigation;

struct Host {
    observers: HashMap<String, gtk4::WidgetPaintable>,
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
        observers: HashMap::new(),
        windows: HashMap::new(),
        update: Box::new(update),
    }));
    app.connect_activate(move |app| Host::apply(&host, app, &initial, web));
    app.run_with_args::<&str>(&[]);
}

impl Host {
    fn apply(host: &Rc<RefCell<Self>>, app: &Application, commands: &[Command], web: bool) {
        let mut state = host.borrow_mut();
        let changes = match state.runtime.try_apply(commands) {
            Ok(changes) => changes,
            Err(error) => {
                eprintln!("Rejected BYO batch: {error}");
                return;
            }
        };
        let state = &mut *state;
        let mut present = vec![];
        for id in &changes.removed {
            state.observers.remove(id);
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
            let emit = move |action| {
                let (Some(host), Some(app)) = (weak.upgrade(), application.upgrade()) else {
                    return;
                };
                // GTK emits change signals synchronously during property updates.
                let Ok(mut state) = host.try_borrow_mut() else {
                    return;
                };
                let Some(event) = state.runtime.control(&target, action) else {
                    return;
                };
                let commands = (state.update)(event);
                drop(state);
                Host::apply(&host, &app, &commands, web);
            };
            let choice = emit.clone();
            let make = || -> Widget {
                match kind {
                    "text" => Label::new(None).upcast(),
                    "text-field" => {
                        let field = Entry::new();
                        let input = emit.clone();
                        field.connect_changed(move |e| input(Action::Input(e.text().into())));
                        let enter = emit.clone();
                        field.connect_activate(move |e| enter(Action::Enter(e.text().into())));
                        field.connect_has_focus_notify(move |e| {
                            if !e.has_focus() {
                                emit(Action::Change(e.text().into()));
                            }
                        });
                        field.upcast()
                    }
                    "select" => {
                        let picker = gtk4::DropDown::from_strings(&[]);
                        let target = id.clone();
                        let weak = Rc::downgrade(host);
                        picker.connect_selected_notify(move |dropdown| {
                            let Some(host) = weak.upgrade() else { return };
                            let value = {
                                let Ok(state) = host.try_borrow() else { return };
                                let Some(node) = state.runtime.tree().get(&target) else {
                                    return;
                                };
                                byo_runtime::controls::options(text(node, "options"))
                                    .get(dropdown.selected() as usize)
                                    .map(|(value, _)| value.to_string())
                            };
                            if let Some(value) = value {
                                emit(Action::Change(value));
                            }
                        });
                        picker.upcast()
                    }
                    "switch" => {
                        let row = Row::new(Orientation::Horizontal, 8);
                        let switch = gtk4::Switch::new();
                        switch.set_valign(gtk4::Align::Center);
                        switch.connect_active_notify(move |s| {
                            emit(Action::Change(s.is_active().to_string()))
                        });
                        row.append(&switch);
                        row.append(&Label::new(None));
                        row.upcast()
                    }
                    "stepper" => {
                        let spin = gtk4::SpinButton::with_range(0., 100., 1.);
                        spin.connect_value_changed(move |spin| {
                            emit(Action::Change(spin.value().to_string()))
                        });
                        spin.upcast()
                    }
                    "progress-bar" => gtk4::ProgressBar::new().upcast(),
                    "checkbox" => {
                        let check = CheckButton::new();
                        check.connect_toggled(move |c| {
                            emit(Action::Change(c.is_active().to_string()))
                        });
                        check.upcast()
                    }
                    "slider" => {
                        let scale = Scale::with_range(Orientation::Horizontal, 0., 100., 1.);
                        scale.connect_value_changed(move |s| {
                            let adjustment = s.adjustment();
                            let step = adjustment.step_increment();
                            let min = adjustment.lower();
                            let value = (min + ((s.value() - min) / step).round() * step)
                                .clamp(min, adjustment.upper());
                            if value != s.value() {
                                s.set_value(value);
                                return;
                            }
                            let value = value.to_string();
                            emit(Action::Input(value.clone()));
                            emit(Action::Change(value));
                        });
                        scale.upcast()
                    }
                    "menu" => {
                        let menu = MenuButton::new();
                        let popup = Popover::new();
                        popup.set_child(Some(&Row::new(Orientation::Vertical, 2)));
                        menu.set_popover(Some(&popup));
                        menu.upcast()
                    }
                    "navigation-view" => navigation::create(emit),
                    "toolbar" => {
                        let bar = Row::new(Orientation::Horizontal, 0);
                        bar.add_css_class("toolbar");
                        bar.upcast()
                    }
                    "button" | "menu-item" => {
                        let button = Button::new();
                        button.connect_clicked(move |button| {
                            if let Some(popup) = button
                                .ancestor(Popover::static_type())
                                .and_then(|w| w.downcast::<Popover>().ok())
                            {
                                popup.popdown();
                            }
                            emit(Action::Press);
                        });
                        button.upcast()
                    }
                    "app-window" => {
                        let window = ApplicationWindow::new(app);
                        let dialog = !text(obj, "parent").is_empty();
                        if dialog {
                            window.connect_close_request(move |_| {
                                emit(Action::Close);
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
            if matches!(kind, "radio-group" | "segmented") {
                choices::update(widget.downcast_ref::<Row>().unwrap(), obj, choice);
            }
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
            let widget = &state.widgets[id];
            if obj.kind.as_type() == Some("navigation-view") {
                continue;
            }
            let menu_box = widget
                .downcast_ref::<MenuButton>()
                .and_then(|m| m.popover())
                .and_then(|p| p.child());
            let Some(row) = menu_box.as_ref().unwrap_or(widget).downcast_ref::<Row>() else {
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
        // Styling a direct child can reset its visibility, even if its
        // navigation-view was unchanged in this batch.
        let mut affected = std::collections::HashSet::new();
        for id in &changes.changed {
            let node = state.runtime.tree().get(id).unwrap();
            for key in std::iter::once(id).chain(node.parent.iter()) {
                let Some(view) = state.runtime.tree().get(key) else {
                    continue;
                };
                if view.kind.as_type() == Some("navigation-view") && affected.insert(key) {
                    state.observers.insert(
                        key.clone(),
                        navigation::link(
                            &state.widgets[key],
                            view,
                            &state.widgets,
                            state.runtime.tree(),
                        ),
                    );
                }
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
    widget.set_hexpand(has("flex-1") || has("w-full") || obj.props.contains_key("flexible"));
    widget.set_vexpand(has("flex-1") || has("h-full"));
    let number = |key, fallback| {
        text(obj, key)
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .unwrap_or(fallback)
    };
    if let Some(picker) = widget.downcast_ref::<gtk4::DropDown>() {
        let options = byo_runtime::controls::options(text(obj, "options"));
        let labels = options.iter().map(|(_, label)| *label).collect::<Vec<_>>();
        let unchanged = picker
            .model()
            .and_then(|m| m.downcast::<gtk4::StringList>().ok())
            .is_some_and(|model| {
                model.n_items() as usize == labels.len()
                    && labels
                        .iter()
                        .enumerate()
                        .all(|(i, l)| model.string(i as u32).as_deref() == Some(*l))
            });
        if !unchanged {
            picker.set_model(Some(&gtk4::StringList::new(&labels)));
        }
        picker.set_selected(
            options
                .iter()
                .position(|(value, _)| *value == text(obj, "value"))
                .map_or(gtk4::INVALID_LIST_POSITION, |n| n as u32),
        );
        picker.set_tooltip_text(Some(text(obj, "label")));
    } else if let Some(spin) = widget.downcast_ref::<gtk4::SpinButton>() {
        let min = number("min", 0.);
        let step = number("step", 1.).max(f64::EPSILON);
        let digits = |key| {
            text(obj, key)
                .split_once('.')
                .map_or(0, |(_, s)| s.len() as u32)
        };
        spin.set_digits(digits("step").max(digits("min")).min(6));
        spin.set_range(min, number("max", 100.).max(min));
        spin.set_increments(step, step * 10.);
        spin.set_value(number("value", min));
        spin.set_tooltip_text(Some(text(obj, "label")));
    } else if let Some(progress) = widget.downcast_ref::<gtk4::ProgressBar>() {
        if obj.props.contains_key("value") {
            let max = number("max", 1.).max(f64::EPSILON);
            progress.set_fraction((number("value", 0.) / max).clamp(0., 1.));
        } else {
            progress.pulse();
        }
        progress.set_show_text(!text(obj, "label").is_empty());
        progress.set_text(Some(text(obj, "label")));
    } else if obj.kind.as_type() == Some("switch") {
        let switch = widget
            .first_child()
            .unwrap()
            .downcast::<gtk4::Switch>()
            .unwrap();
        let label = widget.last_child().unwrap().downcast::<Label>().unwrap();
        label.set_label(text(obj, "label"));
        switch.set_active(
            obj.props.contains_key("checked") && !matches!(text(obj, "checked"), "false" | "0"),
        );
        switch.update_property(&[gtk4::accessible::Property::Label(text(obj, "label"))]);
    } else if let Some(entry) = widget.downcast_ref::<Entry>() {
        entry.set_placeholder_text(Some(text(obj, "placeholder")));
        let v = text(obj, "value");
        if entry.text() != v {
            entry.set_text(v);
        }
    } else if let Some(check) = widget.downcast_ref::<CheckButton>() {
        check.set_label(Some(text(obj, "label")));
        check.set_active(
            obj.props.contains_key("checked") && !matches!(text(obj, "checked"), "false" | "0"),
        );
    } else if let Some(scale) = widget.downcast_ref::<Scale>() {
        let min = number("min", 0.);
        let max = number("max", 100.).max(min);
        let step = number("step", 1.).max(f64::EPSILON);
        scale.set_range(min, max);
        scale.set_increments(step, step * 10.);
        scale.set_value(number("value", min));
        scale.set_tooltip_text(Some(text(obj, "label")));
    } else if let Some(menu) = widget.downcast_ref::<MenuButton>() {
        menu.set_label(text(obj, "label"));
    } else if let Some(row) = widget.downcast_ref::<Row>() {
        row.set_orientation(
            if has("flex-col") || obj.kind.as_type() == Some("navigation-view") {
                Orientation::Vertical
            } else {
                Orientation::Horizontal
            },
        );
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
        label.set_xalign(if has("text-left") {
            0.0
        } else if has("text-right") {
            1.0
        } else {
            0.5
        });
        label.set_wrap(has("wrap"));
        label.set_ellipsize(if has("wrap") {
            gtk4::pango::EllipsizeMode::None
        } else {
            gtk4::pango::EllipsizeMode::Start
        });
    } else if let Some(button) = widget.downcast_ref::<Button>() {
        button.set_label(text(obj, "label"));
        if obj.props.contains_key("selected") || obj.props.contains_key("primary") {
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
                "text-xs" => attrs.insert(AttrFloat::new_scale(0.82)),
                "text-xl" => attrs.insert(AttrFloat::new_scale(1.25)),
                "text-3xl" => attrs.insert(AttrFloat::new_scale(2.0)),
                "text-8xl" => attrs.insert(AttrFloat::new_scale(6.0)),
                _ => {}
            }
        }
        if let Ok(size) = text(obj, "font-size").parse::<i32>() {
            attrs.insert(gtk4::pango::AttrSize::new_size_absolute(
                size.clamp(1, 512) * gtk4::pango::SCALE,
            ));
        }
        label.set_attributes(Some(&attrs));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::{EventKind, byo_vec};

    #[test]
    #[ignore = "requires a display, e.g. xvfb-run -a cargo test -p byo-gtk --features gtk -- --ignored"]
    fn native_dialog_and_navigation_round_trips() {
        gtk4::init().unwrap();
        let app = Application::builder()
            .flags(gtk4::gio::ApplicationFlags::NON_UNIQUE)
            .build();
        app.register(None::<&gtk4::gio::Cancellable>).unwrap();
        let host = Rc::new(RefCell::new(Host {
            runtime: Runtime::default(),
            widgets: HashMap::new(),
            observers: HashMap::new(),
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
        host.borrow_mut().update = Box::new(|event| {
            assert!(
                matches!(event, Command::Event {kind, id, ..} if kind.as_str()=="back" && id=="nav")
            );
            byo_vec! { @navigation-view nav panes=sidebar }
        });
        let nav = byo::parser::parse("@app-window main { +navigation-view nav name=primary route=home panes=content { ::sidebar { +text list } +text detail } }").unwrap();
        Host::apply(&host, &app, &nav, true);
        let back = host.borrow().widgets["nav"]
            .first_child()
            .unwrap()
            .downcast::<Button>()
            .unwrap();
        assert!(back.is_visible());
        back.emit_clicked();
        assert!(!back.is_visible());
        assert_eq!(
            navigation::stack(&host.borrow().widgets["nav"])
                .visible_child_name()
                .as_deref(),
            Some("sidebar")
        );
        assert!(host.borrow().widgets["list"].parent().unwrap().is_visible());
        host.borrow().windows["main"].destroy();
    }
}

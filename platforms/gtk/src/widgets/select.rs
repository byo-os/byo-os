use std::cell::{Cell, RefCell};
use std::rc::Rc;

use byo_host_gtk::props::{Line, Props};
use gtk::glib;
use gtk::prelude::*;

use super::{Kind, Teller};

/// What is in the menu
#[derive(Default, PartialEq)]
struct Shown {
    lines: Vec<Line>,
    /// The name of an icon for each line, or nothing
    icons: Vec<Option<String>>,
}

pub struct Select {
    menu: gtk::DropDown,
    /// What GTK shows as long as nothing is chosen. It says “(None)” by itself.
    placeholder: Option<gtk::Label>,
    shown: Rc<RefCell<Shown>>,
    width: Cell<i32>,
}

impl Select {
    pub fn new(teller: &Rc<Teller>) -> Self {
        let menu = gtk::DropDown::from_strings(&[]);
        let placeholder = empty(menu.upcast_ref());
        if let Some(label) = &placeholder {
            label.add_css_class("dim-label");
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            label.set_xalign(0.0);
        }
        let shown: Rc<RefCell<Shown>> = Rc::default();
        menu.connect_selected_notify({
            let (teller, shown) = (teller.clone(), shown.clone());
            move |menu| {
                if teller.is_quiet.get() {
                    return;
                }
                let shown = shown.borrow();
                let line = shown.lines.get(menu.selected() as usize);
                if let Some(value) = line.and_then(Line::value) {
                    teller.change(value);
                }
            }
        });
        Self {
            menu,
            placeholder,
            shown,
            width: Cell::new(0),
        }
    }

    fn set_lines(&self, new: Shown) {
        let is_plain =
            new.icons.iter().all(Option::is_none) && !new.lines.contains(&Line::Separator);
        let factory = (!is_plain).then(|| rows(&self.menu, self.shown.clone()));
        let labels: Vec<String> = new.lines.iter().map(label_of).collect();
        // Rows are made for what is in it now.
        self.shown.replace(new);
        self.menu.set_list_factory(factory.as_ref());
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        self.menu.set_model(Some(&gtk::StringList::new(&labels)));
    }
}

/// The label for nothing, which is in a stack somewhere inside the button
fn empty(around: &gtk::Widget) -> Option<gtk::Label> {
    if let Some(stack) = around.downcast_ref::<gtk::Stack>() {
        return stack.child_by_name("empty")?.downcast().ok();
    }
    let mut next = around.first_child();
    while let Some(child) = next {
        if let Some(found) = empty(&child) {
            return Some(found);
        }
        next = child.next_sibling();
    }
    None
}

fn label_of(line: &Line) -> String {
    match line {
        Line::Choice { label, .. } => label.clone(),
        Line::Separator => String::new(),
    }
}

/// Rows with icons, and lines between them, which GTK's own menu doesn't have
fn rows(menu: &gtk::DropDown, shown: Rc<RefCell<Shown>>) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    let menu = menu.downgrade();
    factory.connect_bind(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let shown = shown.borrow();
        let i = item.position();
        let Some(Line::Choice { label, .. }) = shown.lines.get(i as usize) else {
            item.set_selectable(false);
            item.set_activatable(false);
            item.set_child(Some(&gtk::Separator::new(gtk::Orientation::Horizontal)));
            return;
        };
        item.set_selectable(true);
        item.set_activatable(true);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        if let Some(Some(icon)) = shown.icons.get(i as usize) {
            row.append(&gtk::Image::from_icon_name(icon));
        }
        let text = gtk::Label::new(Some(label));
        text.set_xalign(0.0);
        text.set_hexpand(true);
        row.append(&text);
        let check = gtk::Image::from_icon_name("object-select-symbolic");
        row.append(&check);
        item.set_child(Some(&row));
        let Some(menu) = menu.upgrade() else {
            return;
        };
        // It keeps its space, so that nothing moves.
        let mark = move |menu: &gtk::DropDown, check: &gtk::Image| {
            check.set_opacity(if menu.selected() == i { 1.0 } else { 0.0 });
        };
        mark(&menu, &check);
        let check = check.downgrade();
        let id = Rc::new(RefCell::new(None::<glib::SignalHandlerId>));
        let new = menu.connect_selected_notify({
            let id = id.clone();
            move |menu| match check.upgrade() {
                Some(check) => mark(menu, &check),
                None => {
                    if let Some(id) = id.take() {
                        menu.disconnect(id);
                    }
                }
            }
        });
        id.replace(Some(new));
    });
    factory
}

/// Icons are only for lines that can be chosen, in their order.
fn icons(lines: &[Line], names: &str) -> Vec<Option<String>> {
    let mut names = names.split('\n');
    let icon = |line: &Line| {
        let names = line.value().and_then(|_| names.next())?;
        super::icon(names)
    };
    lines.iter().map(icon).collect()
}

impl Kind for Select {
    fn key(&self, key: &str) {
        if matches!(key, "Enter" | " " | "ArrowDown" | "ArrowUp") {
            self.menu.emit_activate();
        }
    }

    fn widget(&self) -> gtk::Widget {
        self.menu.clone().upcast()
    }

    fn set(&self, props: Props) {
        let lines = props.options();
        let icons = icons(&lines, props.text("icons"));
        let new = Shown { lines, icons };
        if *self.shown.borrow() != new {
            self.set_lines(new);
        }
        let width = props.text("width").trim_end_matches("px").parse::<f32>();
        self.width
            .set(width.map_or(0, |w| w.clamp(0.0, 4096.0) as i32));
        let value = props.get("value");
        let shown = self.shown.borrow();
        let chosen = shown
            .lines
            .iter()
            .position(|l| value.is_some() && l.value() == value);
        drop(shown);
        self.menu
            .set_selected(chosen.map_or(gtk::INVALID_LIST_POSITION, |i| i as u32));
        if let Some(label) = &self.placeholder {
            label.set_label(props.text("placeholder"));
        }
    }

    fn focused(&self) -> gtk::Widget {
        self.menu.clone().upcast()
    }

    fn width(&self) -> i32 {
        // GTK only has a row for what is chosen once it is in a window, so the text is missing in its width until then.
        let shown = self.shown.borrow();
        let line = shown.lines.get(self.menu.selected() as usize);
        let label = self
            .placeholder
            .as_ref()
            .filter(|_| !self.menu.root().is_some());
        let (Some(line), Some(font)) = (line, label) else {
            return self.width.get();
        };
        let (text, _) = font.create_pango_layout(Some(&label_of(line))).pixel_size();
        let (_, rest, ..) = self.menu.measure(gtk::Orientation::Horizontal, -1);
        self.width.get().max(rest + text)
    }

    /// What is chosen is cut off if there isn't enough space.
    fn min_width(&self) -> Option<i32> {
        Some(80)
    }
}

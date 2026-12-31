use std::cell::{Cell, RefCell};
use std::rc::Rc;

use byo_host_gtk::props::{Line, Props, theme_icons};
use gtk::prelude::*;
use gtk::{gdk, glib};

use super::{Kind, Teller};

/// What is in the menu
#[derive(Default, PartialEq)]
struct Shown {
    lines: Vec<Line>,
    /// The name of an icon for each line, or nothing
    icons: Vec<Option<String>>,
}

pub struct Select {
    all: gtk::Overlay,
    menu: gtk::DropDown,
    /// It is there as long as nothing is chosen.
    placeholder: gtk::Label,
    shown: Rc<RefCell<Shown>>,
    width: Cell<i32>,
}

impl Select {
    pub fn new(teller: &Rc<Teller>) -> Self {
        let menu = gtk::DropDown::from_strings(&[]);
        let placeholder = gtk::Label::new(None);
        placeholder.set_halign(gtk::Align::Start);
        // As far from the edges as what is chosen, and the arrow
        placeholder.set_margin_start(12);
        placeholder.set_margin_end(36);
        placeholder.set_can_target(false);
        placeholder.add_css_class("dim-label");
        let all = gtk::Overlay::new();
        all.set_child(Some(&menu));
        all.add_overlay(&placeholder);
        all.set_measure_overlay(&placeholder, true);
        let shown: Rc<RefCell<Shown>> = Rc::default();
        menu.connect_selected_notify({
            let (teller, shown, placeholder) = (teller.clone(), shown.clone(), placeholder.clone());
            move |menu| {
                if teller.is_quiet.get() {
                    return;
                }
                let shown = shown.borrow();
                let line = shown.lines.get(menu.selected() as usize);
                if let Some(value) = line.and_then(Line::value) {
                    placeholder.set_visible(false);
                    teller.change(value);
                }
            }
        });
        Self {
            all,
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
        let labels: Vec<String> = new.lines.iter().map(label).collect();
        // Rows are made for what is in it now.
        self.shown.replace(new);
        self.menu.set_list_factory(factory.as_ref());
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        self.menu.set_model(Some(&gtk::StringList::new(&labels)));
    }
}

fn label(line: &Line) -> String {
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
    let theme = gdk::Display::default().map(|d| gtk::IconTheme::for_display(&d));
    let mut names = names.split('\n');
    let icon = |line: &Line| {
        let names = line.value().and_then(|_| names.next())?;
        let theme = theme.as_ref()?;
        theme_icons(names)
            .find(|n| theme.has_icon(n))
            .map(str::to_owned)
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
        self.all.clone().upcast()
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
        let placeholder = props.text("placeholder");
        self.placeholder.set_label(placeholder);
        self.placeholder
            .set_visible(chosen.is_none() && !placeholder.is_empty());
    }

    fn focused(&self) -> gtk::Widget {
        self.menu.clone().upcast()
    }

    fn width(&self) -> i32 {
        self.width.get()
    }

    /// What is chosen is cut off if there isn't enough space.
    fn min_width(&self) -> Option<i32> {
        Some(80)
    }
}

//! Menus of GTK for those in “Menus” of `platforms/WIDGETS.md`, except for menu bars.
//!
//! What is in one is a `GMenu`, and each item has an action of its own. Whether it is checked or can be used is said by the action, so that
//! changes without the menu being made again. Everything else that changes takes the items that it is about out, and puts new ones in, also
//! while the menu is open.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use byo_compositor::engine::{Input, Menu, MenuItem, NodeId};
use byo_host_gtk::keys;
use byo_host_gtk::props::Props;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};

use crate::content::Content;
use crate::window::Window;
use crate::{inbox, input, widgets};

/// What actions of menus begin with
const GROUP: &str = "menu";

/// The name of the first page of a menu whose submenus slide in
const MAIN: &str = "main";

/// Nobody sees it, but names that end with it are different ones.
const BLANK: char = '\u{200b}';

thread_local! {
    static OPEN: Cell<Option<NodeId>> = const { Cell::new(None) };
}

/// Whether one has the pointer and the keyboard at the moment
pub fn is_open() -> bool {
    OPEN.get().is_some()
}

/// All that the engine has, also those that people have closed already
#[derive(Default)]
pub struct Menus(HashMap<NodeId, Shown>);

impl Menus {
    pub fn show(&mut self, menu: &Menu, window: &Window) {
        if let Some(known) = self.0.get_mut(&menu.id) {
            return known.set(&menu.items);
        }
        if !window.content.is_mapped() {
            return tell(menu.id, "close", &[]);
        }
        // GTK can't have two that don't belong together.
        for other in self.0.values() {
            other.popover.popdown();
        }
        // The menu gets all that happens from now on.
        window.let_go();
        let mut new = Shown::new(menu);
        new.set(&menu.items);
        new.open(menu, &window.content);
        self.0.insert(menu.id, new);
    }

    pub fn remove(&mut self, gone: &[NodeId]) {
        for id in gone {
            if let Some(shown) = self.0.remove(id) {
                shown.end();
            }
        }
    }
}

struct Shown {
    id: NodeId,
    popover: gtk::PopoverMenu,
    /// Submenus are next to it, as in menus at the pointer. Those of a button slide in instead.
    is_nested: bool,
    group: gio::SimpleActionGroup,
    actions: HashMap<NodeId, (Kind, gio::SimpleAction)>,
    level: Level,
    names: Rc<RefCell<Names>>,
    /// The engine knows that it is closed.
    is_over: Rc<Cell<bool>>,
}

/// What submenus are called. Those that slide in are only known by that, so no two are the same.
type Names = HashMap<NodeId, String>;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Plain,
    Check,
    Radio,
    Submenu,
}

impl Kind {
    fn of(item: &MenuItem) -> Self {
        let props = Props(&item.props);
        match props.text("type") {
            _ if props.has("submenu") || !item.items.is_empty() => Self::Submenu,
            "radio" => Self::Radio,
            "checkbox" => Self::Check,
            _ if props.has("checked") => Self::Check,
            _ => Self::Plain,
        }
    }
}

/// What an item is made from. With anything else here, it has to be made again.
#[derive(PartialEq)]
struct Looks {
    id: NodeId,
    kind: Kind,
    label: String,
    accel: Option<String>,
}

/// An item as it has to be, with the sections of its submenu
struct Wanted {
    looks: Looks,
    inside: Option<Vec<Vec<Wanted>>>,
}

/// What is in a menu or submenu: parts with a line between them
#[derive(Default)]
struct Level {
    menu: gio::Menu,
    sections: Vec<Section>,
}

#[derive(Default)]
struct Section {
    menu: gio::Menu,
    lines: Vec<Line>,
}

struct Line {
    looks: Looks,
    level: Option<Level>,
}

fn is_separator(item: &MenuItem) -> bool {
    Props(&item.props).text("type") == "separator"
}

fn action_name(id: NodeId) -> String {
    format!("i{id}")
}

fn tell(node: NodeId, event: &str, props: &[(&str, f32)]) {
    let props = props.iter();
    inbox::push(Input::Widget {
        node,
        event: event.to_owned(),
        props: props
            .map(|(name, value)| ((*name).to_owned(), format!("{value:.1}")))
            .collect(),
    });
}

impl Shown {
    fn new(menu: &Menu) -> Self {
        let [_, _, width, height] = menu.at;
        let is_at_button = width > 0.0 && height > 0.0 && !Props(&menu.props).has("at-pointer");
        let level = Level::default();
        let flags = match is_at_button {
            true => gtk::PopoverMenuFlags::SLIDING,
            false => gtk::PopoverMenuFlags::NESTED,
        };
        let popover = gtk::PopoverMenu::from_model_full(&level.menu, flags);
        if !is_at_button {
            popover.set_has_arrow(false);
            popover.set_halign(gtk::Align::Start);
        }
        let group = gio::SimpleActionGroup::new();
        popover.insert_action_group(GROUP, Some(&group));
        let id = menu.id;
        let names: Rc<RefCell<Names>> = Rc::default();
        if is_at_button {
            // It only tells the action of a submenu if someone has clicked on it, not if they have used the arrow keys.
            let names = names.clone();
            popover.connect_visible_submenu_notify(move |popover| {
                if let Some(id) = visible(popover, &names.borrow()) {
                    tell(id, "open-menu", &[]);
                }
            });
        }
        let is_over = Rc::new(Cell::new(false));
        popover.connect_closed({
            let is_over = is_over.clone();
            move |popover| closed(id, popover, &is_over)
        });
        Self {
            id,
            popover,
            is_nested: !is_at_button,
            group,
            actions: HashMap::new(),
            level,
            names,
            is_over,
        }
    }

    fn open(&self, menu: &Menu, content: &Content) {
        let popover = &self.popover;
        let [x, y, width, height] = menu.at;
        let is_at_pointer = Props(&menu.props).has("at-pointer");
        let pointer = pointer(content).filter(|_| is_at_pointer);
        let [x, y, width, height] = match pointer {
            Some((x, y, _)) => [x, y, 0.0, 0.0],
            None => [x, y, width, height],
        };
        let [x, y] = [x, y].map(|v| v.floor() as i32);
        let [width, height] = [width, height].map(|v| (v.ceil() as i32).max(1));
        popover.set_parent(content);
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x, y, width, height)));
        OPEN.set(Some(self.id));
        popover.popup();
        if popover.is_mapped() {
            take_focus(popover);
        } else {
            // The system doesn't want it there.
            popover.popdown();
        }
    }

    /// Has these in it now.
    fn set(&mut self, items: &[MenuItem]) {
        if self.is_over.get() {
            return;
        }
        let shown = visible(&self.popover, &self.names.borrow());
        let mut used = HashSet::new();
        self.set_actions(items, &mut used);
        // GTK can ask for the names while the menu changes, so they are finished before.
        let wanted = wanted(items, &mut self.names.borrow_mut());
        self.names.borrow_mut().retain(|id, _| used.contains(id));
        self.level.remove_others(&wanted);
        self.level.add(wanted, self.is_nested);
        self.actions.retain(|id, _| {
            let is_used = used.contains(id);
            if !is_used {
                self.group.remove_action(&action_name(*id));
            }
            is_used
        });
        // The submenu that was shown has been made again, or is gone.
        if !self.is_nested && self.popover.visible_submenu().is_none() {
            let name = shown.and_then(|id| self.names.borrow().get(&id).cloned());
            let name = name.as_deref().unwrap_or(MAIN);
            self.popover.set_visible_submenu(Some(name));
        }
        if self.popover.is_mapped() {
            take_focus(&self.popover);
        }
    }

    fn set_actions(&mut self, items: &[MenuItem], used: &mut HashSet<NodeId>) {
        for item in items.iter().filter(|i| !is_separator(i)) {
            used.insert(item.id);
            let kind = Kind::of(item);
            let known = self.actions.get(&item.id).filter(|(k, _)| *k == kind);
            let action = match known {
                Some((_, action)) => action.clone(),
                None => {
                    let new = self.action(item.id, kind);
                    self.group.add_action(&new);
                    self.actions.insert(item.id, (kind, new.clone()));
                    new
                }
            };
            let props = Props(&item.props);
            action.set_enabled(!props.has("disabled"));
            if matches!(kind, Kind::Check | Kind::Radio) {
                action.set_state(&props.has("checked").to_variant());
            }
            self.set_actions(&item.items, used);
        }
    }

    fn action(&self, id: NodeId, kind: Kind) -> gio::SimpleAction {
        let name = action_name(id);
        let off = false.to_variant();
        let action = match kind {
            Kind::Plain => gio::SimpleAction::new(&name, None),
            Kind::Check | Kind::Submenu => gio::SimpleAction::new_stateful(&name, None, &off),
            // With a value to compare its state with, GTK draws it as one of several.
            Kind::Radio => {
                gio::SimpleAction::new_stateful(&name, Some(glib::VariantTy::BOOLEAN), &off)
            }
        };
        if kind == Kind::Submenu {
            // Its state is whether it is shown.
            action.connect_change_state(move |action, new| {
                let is_shown = |v: &glib::Variant| v.get::<bool>() == Some(true);
                let Some(new) = new else {
                    return;
                };
                let was_shown = action.state().as_ref().is_some_and(is_shown);
                action.set_state(&is_shown(new).to_variant());
                if is_shown(new) && !was_shown {
                    tell(id, "open-menu", &[]);
                }
            });
            return action;
        }
        // Its state stays as it is until the app says something else.
        let popover = self.popover.downgrade();
        action.connect_activate(move |_, _| {
            tell(id, "press", &[]);
            // GTK leaves it open if someone checks something with the space bar.
            if let Some(popover) = popover.upgrade() {
                popover.popdown();
            }
        });
        action
    }

    /// The engine doesn't have it any more.
    fn end(self) {
        self.is_over.set(true);
        self.popover.popdown();
        give_back_focus(&self.popover);
        if self.popover.parent().is_some() {
            self.popover.unparent();
        }
    }
}

/// GTK has closed it. Nothing else is told before what someone has chosen, which comes only after this.
fn closed(id: NodeId, popover: &gtk::PopoverMenu, is_over: &Rc<Cell<bool>>) {
    if OPEN.get() == Some(id) {
        OPEN.set(None);
    }
    let content = popover.parent().and_downcast::<Content>();
    let pressed = content
        .and_then(|c| pointer(&c).filter(|(x, y, _)| c.contains(f64::from(*x), f64::from(*y))));
    let pressed = pressed.filter(|(_, _, held)| {
        held.intersects(
            gdk::ModifierType::BUTTON1_MASK
                | gdk::ModifierType::BUTTON2_MASK
                | gdk::ModifierType::BUTTON3_MASK,
        )
    });
    let (popover, is_over) = (popover.downgrade(), is_over.clone());
    glib::idle_add_local_once(move || {
        if let Some(popover) = popover.upgrade() {
            give_back_focus(&popover);
        }
        if !is_over.replace(true) {
            match pressed {
                Some((x, y, _)) => tell(id, "close", &[("client-x", x), ("client-y", y)]),
                None => tell(id, "close", &[]),
            }
        }
        widgets::show_rings();
    });
}

/// Where the pointer is in the content, and what is held, if it is over the window
fn pointer(content: &Content) -> Option<(f32, f32, gdk::ModifierType)> {
    let pointer = content.display().default_seat()?.pointer()?;
    let surface = content.native()?.surface()?;
    let (x, y, held) = surface.device_position(&pointer)?;
    let (x, y) = input::in_content(content, x, y)?;
    Some((x as f32, y as f32, held))
}

fn focus_of(popover: &gtk::PopoverMenu) -> Option<(gtk::Window, gtk::Widget)> {
    let window = popover.root().and_downcast::<gtk::Window>()?;
    let focus = gtk::prelude::GtkWindowExt::focus(&window)?;
    Some((window, focus)).filter(|(_, f)| f == popover || f.is_ancestor(popover))
}

/// Keys only go to the menu if the focus is in it, also if there is nothing in it that can be chosen.
fn take_focus(popover: &gtk::PopoverMenu) {
    if focus_of(popover).is_none() {
        popover.set_focusable(true);
        popover.grab_focus();
        popover.child_focus(gtk::DirectionType::TabForward);
    }
}

/// Otherwise, keys would still go to the menu that nobody sees any more.
fn give_back_focus(popover: &gtk::PopoverMenu) {
    if let Some((window, _)) = focus_of(popover) {
        gtk::prelude::GtkWindowExt::set_focus(&window, None::<&gtk::Widget>);
    }
}

/// The submenu that has slid in
fn visible(popover: &gtk::PopoverMenu, names: &Names) -> Option<NodeId> {
    let shown = popover.visible_submenu()?;
    let found = names.iter().find(|(_, name)| *name == shown.as_str());
    found.map(|(id, _)| *id)
}

fn wanted(items: &[MenuItem], names: &mut Names) -> Vec<Vec<Wanted>> {
    let sections = items.split(is_separator).filter(|s| !s.is_empty());
    sections
        .map(|section| section.iter().map(|item| one(item, names)).collect())
        .collect()
}

fn one(item: &MenuItem, names: &mut Names) -> Wanted {
    let props = Props(&item.props);
    let kind = Kind::of(item);
    // GTK would take a single one for the mark of a letter to press.
    let label = props.text("label").replace('_', "__");
    let is_submenu = kind == Kind::Submenu;
    Wanted {
        looks: Looks {
            id: item.id,
            kind,
            label: match is_submenu {
                true => unique(item.id, label, names),
                false => label,
            },
            accel: props.get("keys").filter(|_| !is_submenu).and_then(accel),
        },
        inside: is_submenu.then(|| wanted(&item.items, names)),
    }
}

/// The label of a submenu, which nothing else is called. It stays the same as long as its label does.
fn unique(id: NodeId, label: String, names: &mut Names) -> String {
    let is_same = |name: &&String| {
        let rest = name.strip_prefix(&label);
        rest.is_some_and(|rest| rest.chars().all(|c| c == BLANK))
    };
    if let Some(known) = names.get(&id).filter(is_same) {
        return known.clone();
    }
    let mut new = label;
    while new == MAIN || names.values().any(|n| *n == new) {
        new.push(BLANK);
    }
    names.insert(id, new.clone());
    new
}

/// Keys such as `Control+Shift+N`, as GTK writes them. It only shows them.
fn accel(keys: &str) -> Option<String> {
    let (held, key) = match keys.strip_suffix('+') {
        // The plus is the key itself.
        Some(held) => (held, "+"),
        None => keys.rsplit_once('+').unwrap_or(("", keys)),
    };
    let mut modifiers = gdk::ModifierType::empty();
    for name in held.split('+').filter(|h| !h.is_empty()) {
        modifiers |= match name {
            "Control" => gdk::ModifierType::CONTROL_MASK,
            "Alt" => gdk::ModifierType::ALT_MASK,
            "Shift" => gdk::ModifierType::SHIFT_MASK,
            "Meta" => gdk::ModifierType::SUPER_MASK,
            _ => return None,
        };
    }
    let key = gdk::Key::from_name(keys::gdk_name(key))?.to_lower();
    Some(gtk::accelerator_name(key, modifiers).into())
}

impl Level {
    /// Takes out what isn't wanted, before anything new comes in, as something can have moved from one section to another.
    fn remove_others(&mut self, wanted: &[Vec<Wanted>]) {
        for (i, section) in self.sections.iter_mut().enumerate() {
            section.remove_others(wanted.get(i).map(Vec::as_slice).unwrap_or_default());
        }
        while self.sections.len() > wanted.len() {
            self.sections.pop();
            self.menu.remove(self.sections.len() as i32);
        }
    }

    fn add(&mut self, wanted: Vec<Vec<Wanted>>, is_nested: bool) {
        for (i, lines) in wanted.into_iter().enumerate() {
            if let Some(section) = self.sections.get_mut(i) {
                section.add(lines, is_nested);
                continue;
            }
            let mut new = Section::default();
            new.add(lines, is_nested);
            self.menu.append_section(None, &new.menu);
            self.sections.push(new);
        }
    }
}

impl Section {
    fn remove_others(&mut self, wanted: &[Wanted]) {
        let mut rest = wanted.iter();
        let mut i = 0;
        while let Some(line) = self.lines.get_mut(i) {
            let mut after = rest.clone();
            let same = after.find(|w| w.looks == line.looks);
            if let Some(level) = &mut line.level {
                // All of it if it goes, as GTK forgets submenus only one by one.
                let inside = same.and_then(|w| w.inside.as_deref());
                level.remove_others(inside.unwrap_or_default());
            }
            if same.is_some() {
                rest = after;
                i += 1;
            } else {
                self.menu.remove(i as i32);
                self.lines.remove(i);
            }
        }
    }

    /// What is there already is wanted, and in the right order.
    fn add(&mut self, wanted: Vec<Wanted>, is_nested: bool) {
        for (i, Wanted { looks, inside }) in wanted.into_iter().enumerate() {
            if let Some(line) = self.lines.get_mut(i).filter(|l| l.looks == looks) {
                if let (Some(level), Some(inside)) = (&mut line.level, inside) {
                    level.add(inside, is_nested);
                }
                continue;
            }
            let level = inside.map(|inside| {
                let mut level = Level::default();
                level.add(inside, is_nested);
                level
            });
            let line = Line { looks, level };
            self.menu.insert_item(i as i32, &line.item(is_nested));
            self.lines.insert(i, line);
        }
    }
}

impl Line {
    fn item(&self, is_nested: bool) -> gio::MenuItem {
        let Looks {
            id,
            kind,
            label,
            accel,
        } = &self.looks;
        let action = format!("{GROUP}.{}", action_name(*id));
        let item = gio::MenuItem::new(Some(label), None);
        let target = (*kind == Kind::Radio).then(|| true.to_variant());
        item.set_action_and_target_value(Some(&action), target.as_ref());
        if let Some(accel) = accel {
            item.set_attribute_value("accel", Some(&accel.to_variant()));
        }
        if let Some(level) = &self.level {
            item.set_submenu(Some(&level.menu));
            if is_nested {
                // GTK changes the state of this one when it shows the submenu.
                item.set_attribute_value("submenu-action", Some(&action.to_variant()));
            }
        }
        item
    }
}

//! The menus of an app in its windows, if a theme or someone wants them there: next to each other below the
//! title bar, or behind a button. They are ordinary `menu` objects, see "Menu bars" in `DESKTOP.md`, and `byo-popups` shows
//! what is in them. The menu with the name of the app isn't there, see [`appmenu`](crate::appmenu).

use std::collections::BTreeMap;
use std::io::{self, Write};

use byo::emitter::Emitter;
use byo::protocol::{Command, EventKind, Prop};
use byo::tree::ObjectTree;
use byo_kit::bar;
use byo_kit::objects::text;
use byo_kit::out::val;
use byo_kit::page::Page;

use crate::appmenu::{self, AppItem, Shown};
use crate::controls::{MENUS_BUTTON as SIDE, Menus};
use crate::manager::seat_prop;
use crate::window::{Decorations, Mode, Window, length};
use crate::{Daemon, prop};

/// The parts of the frame: the row, whose titles have a number after that, what has those that don't fit,
/// and the button with all of them
pub const MENUS: &str = "menus";
const MORE: &str = "menusmore";
pub const MENUS_BUTTON: &str = "menusbutton";

/// The start of the IDs of our popups
const POPUP: &str = "app-menu-";

/// What has to be known about others for this
const OBSERVED: [&str; 2] = ["menu", "menu-item"];

/// One of the menus of an app
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuTitle {
    pub id: String,
    pub label: String,
    /// It is what all apps have, with the name of the app. Windows don't show it, but what is in it.
    pub is_app: bool,
    /// Which of those that are the same everywhere it is, such as `edit`
    pub standard: String,
}

/// Which of the menus of a window is open
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Title(usize),
    /// Those that don't fit, or all of them behind a button
    Rest,
    /// What the second button opens on the row, to have a button instead
    Choice,
}

/// At the end of the ID of what changes between a row and a button
const CHANGE: &str = "-bar";

impl Which {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "more" | "button" => Some(Self::Rest),
            "choice" => Some(Self::Choice),
            number => number.parse().ok().map(Self::Title),
        }
    }

    fn popup(self) -> String {
        match self {
            Self::Title(n) => format!("{POPUP}{n}"),
            Self::Rest => format!("{POPUP}more"),
            Self::Choice => format!("{POPUP}choice"),
        }
    }
}

#[derive(Default)]
pub struct MenuBars {
    /// The menus of everyone, as long as we show them
    tree: ObjectTree,
    follows: bool,
    /// They may have changed, or the windows that they are for.
    pub is_old: bool,
    /// The window with an open menu
    open: Option<(String, Which)>,
    /// Which apps have a row or not, as someone has chosen that
    choices: BTreeMap<String, bool>,
}

impl MenuBars {
    pub fn choice(&self, app: &str) -> Option<bool> {
        self.choices.get(app).copied()
    }

    /// Remember what others say about their menus.
    pub fn learn(&mut self, commands: &[Command]) {
        let is_menu = |c: &Command| match c {
            Command::Upsert { kind, .. }
            | Command::Patch { kind, .. }
            | Command::Destroy { kind, .. } => OBSERVED.iter().any(|o| **kind == **o),
            _ => false,
        };
        if !self.follows || !commands.iter().any(is_menu) {
            return;
        }
        let is_object = |c: &&Command| {
            matches!(
                c,
                Command::Upsert { .. }
                    | Command::Patch { .. }
                    | Command::Destroy { .. }
                    | Command::Push { .. }
                    | Command::Pop
            )
        };
        let objects: Vec<_> = commands.iter().filter(is_object).cloned().collect();
        self.tree.apply(&objects, str::to_owned, |_, _| ());
        self.is_old = true;
    }

    /// The menus of a window as they are now, and what is in that of the app. `name` is that of its app.
    fn titles(&self, id: &str, window: &Window, name: &str) -> (Vec<MenuTitle>, Vec<AppItem>) {
        let (app, old) = (window.app.as_str(), &window.titles[..]);
        let title = |t: bar::Title| MenuTitle {
            label: t.label.to_owned(),
            is_app: t.is_app,
            standard: text(t.object, "standard").to_owned(),
            id: t.id,
        };
        let new = bar::titles_of(&self.tree, id, app).into_iter();
        let new: Vec<_> = new.map(title).collect();
        // Only the window that one uses has the standard ones. The others look as they did when they were that.
        let has_standard = |titles: &[MenuTitle]| titles.iter().any(|t| t.is_app);
        match (has_standard(&new), has_standard(old)) {
            (false, true) => (old.to_vec(), window.app_items.clone()),
            // Nobody has used it since windows have menus.
            (false, false) if !name.is_empty() => {
                let all = bar::titles_before(&self.tree, id, app).into_iter();
                let mut all: Vec<_> = all.map(title).collect();
                // While no window is active, the one of the app isn't there, but whoever makes the others makes that.
                let menus = self.tree.objects_of_type("menu");
                let maker = menus.iter().find(|m| text(m, "standard") == "edit");
                let maker = maker.and_then(|m| m.id.split_once(':'));
                if let Some((client, _)) = maker.filter(|_| !has_standard(&all)) {
                    let id = format!("{client}:app");
                    let label = String::new();
                    all.insert(
                        0,
                        MenuTitle {
                            id,
                            label,
                            is_app: true,
                            standard: "app".to_owned(),
                        },
                    );
                }
                for title in all.iter_mut().filter(|t| t.is_app) {
                    title.label = name.to_owned();
                }
                let items = appmenu::items_before(&self.tree, &all);
                (all, items)
            }
            _ => {
                let items = appmenu::items(&self.tree, &new);
                (new, items)
            }
        }
    }
}

/// Whether an app can be in the list of choices
fn is_name(app: &str) -> bool {
    let is_fine = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
    !app.is_empty() && app.len() <= 100 && app.chars().all(is_fine)
}

/// How many titles fit into a row, which is known well enough without measuring text. `high` is how high the row is.
fn fitting(titles: &[Shown], width: f64, high: f64) -> usize {
    let letter = high / 3.0;
    let of = |title: &Shown| title.label.chars().count() as f64 * letter + 2.0 * letter;
    let all: f64 = titles.iter().map(of).sum();
    if all <= width {
        return titles.len();
    }
    let mut left = width - 4.0 * letter;
    let fits = |title: &&Shown| {
        left -= of(title);
        left >= 0.0
    };
    titles.iter().take_while(fits).count()
}

/// What is in a popup of ours: the ID of an item, and which other one it stands for. Lines stand for nothing.
type Extra = (String, Option<String>);

/// Items of the menu of the app in the popup or item `parent`, with a line before each group
fn extras(parent: &str, groups: &[Vec<String>]) -> Vec<Extra> {
    let mut all = Vec::new();
    for (g, group) in groups.iter().enumerate() {
        all.push((format!("{parent}-line{g}"), None));
        let of = |(i, from): (usize, &String)| (format!("{parent}-app{g}-{i}"), Some(from.clone()));
        all.extend(group.iter().enumerate().map(of));
    }
    all
}

fn put_extras(page: &mut Page, all: &[Extra]) {
    for (id, from) in all {
        let props = match from {
            Some(from) => vec![val("type", "item"), val("from", from.clone())],
            None => vec![val("type", "separator")],
        };
        page.put("menu-item", id, &props);
    }
}

impl Window {
    /// The titles that it shows. That of the app isn't one of them, but what is in it has other places.
    fn shown_menus(&self) -> Vec<Shown> {
        match self.shown_as() {
            Menus::Button => appmenu::in_button(&self.titles, &self.app_items).0,
            _ => appmenu::in_row(&self.titles, &self.app_items),
        }
    }

    /// How this one has its menus. Without a toolbar of its own, there is nothing that a row would be in the way of.
    fn menus(&self) -> Menus {
        let is_row = self.chosen_menu_bar.or(self.wants_menu_bar);
        match self.look.menus {
            // There are no buttons of ours that another one could be next to. With `Button`, the platform has it.
            Menus::Auto if self.native.is_some() => Menus::Rows,
            Menus::Auto if is_row.unwrap_or(self.decorations == Decorations::Bar) => Menus::Rows,
            Menus::Auto => Menus::Button,
            menus => menus,
        }
    }

    /// The same as one sees it now. A phone only has buttons, whatever is right on the desktop.
    fn shown_as(&self) -> Menus {
        match self.phone.is_some() {
            true => Menus::Button,
            false => self.menus(),
        }
    }

    /// People can choose for each app. The choice is remembered by its name.
    fn can_change_menus(&self) -> bool {
        self.look.menus == Menus::Auto
            && self.phone.is_none()
            && self.native.is_none()
            && is_name(&self.app)
    }

    /// Whether it can have menus of its own. Dialogs don't, and an app that draws its own frame may have
    /// something at any place of it.
    fn can_have_menus(&self) -> bool {
        self.look.menus != Menus::Elsewhere
            && !self.is_wrapped()
            && !self.is_undecorated()
            && !self.is_unlisted
            && self.parent.is_none()
    }

    /// There is a row below the title bar, unless it is in the full screen.
    pub fn has_menus_row(&self) -> bool {
        self.can_have_menus() && self.menus() == Menus::Rows
    }

    pub fn has_shown_row(&self) -> bool {
        self.phone.is_none() && self.has_menus_row() && self.mode != Mode::Fullscreen
    }

    pub fn has_menus_button(&self) -> bool {
        if self.phone.is_some() {
            return self.has_row_button();
        }
        self.can_have_menus()
            && self.menus() == Menus::Button
            && self.mode != Mode::Fullscreen
            && (self.native.is_some() || self.around_buttons_without_menus() > 0.0)
    }

    /// Whoever has a menu bar for all apps leaves out those of this window.
    pub fn shows_menus(&self) -> bool {
        self.has_shown_row() || self.has_menus_button()
    }

    /// How many of these titles there are in the row
    fn count_shown(&self, titles: &[Shown]) -> usize {
        match self.shown_as() {
            Menus::Rows => fitting(titles, self.drawn().w, self.look.menus_height()),
            _ => 0,
        }
    }

    fn menu_title_class(&self, which: Which) -> String {
        let open = match self.open_title == Some(which) {
            true => " skin-menu-bar-item-active skin-pulldown-active",
            false => "",
        };
        format!(
            "flex-row items-center flex-none h-full px-2 pointer-events-auto skin-menu-bar-item \
             skin-pulldown{open}"
        )
    }

    fn draw_title<W: Write>(
        &self,
        em: &mut Emitter<W>,
        name: &str,
        which: Which,
        label: &str,
    ) -> io::Result<()> {
        let id = format!("{}-{name}", self.prefix);
        let props = [
            val("class", self.menu_title_class(which)),
            val("events", "pointerdown"),
        ];
        em.upsert_with("view", &id, &props, |em| {
            let class = "text-sm whitespace-nowrap skin-menu-bar-label";
            let text = [val("content", label), val("class", class)];
            em.upsert("text", &format!("{id}text"), &text)?;
            let sign = [val("class", "shrink-0 skin-pulldown-sign")];
            em.upsert("view", &format!("{id}sign"), &sign)
        })
    }

    /// The row below the title bar, if there is one
    pub fn draw_menus_row<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        if !self.has_shown_row() {
            return Ok(());
        }
        let class = "absolute left-0 right-0 flex-row items-center overflow-hidden px-1 pointer-events-auto \
                     skin-window-menu-bar";
        let props = [
            val("class", class),
            length("top", self.title_bar()),
            length("height", self.look.menus_height()),
            val("events", "pointerdown"),
        ];
        em.upsert_with("view", &format!("{}-{MENUS}", self.prefix), &props, |em| {
            let titles = self.shown_menus();
            let shown = self.count_shown(&titles);
            for (n, title) in titles.iter().take(shown).enumerate() {
                let name = format!("{MENUS}{n}");
                self.draw_title(em, &name, Which::Title(n), &title.label)?;
            }
            match shown < titles.len() {
                true => self.draw_title(em, MORE, Which::Rest, "»"),
                false => Ok(()),
            }
        })
    }

    /// The button with all menus, after those of the window
    pub fn draw_menus_button<W: Write>(
        &self,
        em: &mut Emitter<W>,
        left: f64,
        top: f64,
    ) -> io::Result<()> {
        let id = format!("{}-{MENUS_BUTTON}", self.prefix);
        let open = match self.open_title {
            Some(_) => " skin-menu-bar-item-active",
            None => "",
        };
        let class = format!(
            "absolute items-center justify-center pointer-events-auto skin-menu-bar-item{open}"
        );
        let props = [
            val("class", class),
            length("left", left),
            length("top", top),
            length("width", SIDE),
            length("height", SIDE),
            val("events", "pointerdown"),
        ];
        em.upsert_with("view", &id, &props, |em| {
            let icon = [
                val("name", "sf:line.3.horizontal fd:open-menu"),
                val("size", "14"),
                val("class", "w-3.5 h-3.5 shrink-0 pointer-events-none"),
            ];
            em.upsert("icon", &format!("{id}icon"), &icon)
        })
    }

    /// Show which one is open.
    fn mark_title<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        if self.has_menus_button() {
            // That of the platform isn't ours.
            return match self.native {
                Some(_) => Ok(()),
                None => self.draw_controls(em),
            };
        }
        if !self.has_shown_row() {
            return Ok(());
        }
        let all = self.shown_menus();
        let shown = self.count_shown(&all);
        let titles = (0..shown).map(|n| (format!("{MENUS}{n}"), Which::Title(n)));
        let more = (shown < all.len()).then(|| (MORE.to_owned(), Which::Rest));
        for (name, which) in titles.chain(more) {
            let class = [val("class", self.menu_title_class(which))];
            em.patch("view", &format!("{}-{name}", self.prefix), &class)?;
        }
        Ok(())
    }
}

impl Daemon {
    /// Windows show menus now, or not any more.
    pub fn follow_menus(&mut self) -> io::Result<()> {
        // On a phone, they are behind a button in each window.
        let follows = self.look.menus != Menus::Elsewhere || self.has_phone();
        self.bars.is_old |= follows;
        if self.bars.follows == follows {
            return Ok(());
        }
        self.bars.follows = follows;
        if !follows {
            self.close_app_menu()?;
            self.bars.tree = ObjectTree::new();
            for window in self.windows.values_mut() {
                window.titles.clear();
                window.app_items.clear();
            }
        }
        Emitter::new(&mut self.out).frame(|em| match follows {
            true => em.observe_many(&OBSERVED),
            false => em.unobserve_many(&OBSERVED),
        })
    }

    /// Draw the menus of all windows that have others now.
    pub fn update_menus(&mut self) -> io::Result<()> {
        let is_gone = |id: &String| !self.windows.contains_key(id);
        if self.bars.open.as_ref().is_some_and(|(id, _)| is_gone(id)) {
            self.close_app_menu()?;
        }
        if !std::mem::take(&mut self.bars.is_old) || !self.bars.follows {
            return Ok(());
        }
        for id in self.stack.clone() {
            let name = self.app_of(&id).map_or("", |app| text(app, "name"));
            let window = &self.windows[&id];
            let (titles, items) = self.bars.titles(&id, window, name);
            if titles == window.titles && items == window.app_items {
                continue;
            }
            let before = window.shown_menus();
            let window = self.windows.get_mut(&id).expect("it was there");
            (window.titles, window.app_items) = (titles, items);
            let labels =
                |all: &[Shown]| -> Vec<String> { all.iter().map(|t| t.label.clone()).collect() };
            let after = window.shown_menus();
            let is_same = labels(&before) == labels(&after);
            if is_same || !window.has_shown_row() {
                self.refresh_app_menu(&id, &before, &after)?;
                continue;
            }
            let part = |name: &str| format!("{}-{name}", window.prefix);
            Emitter::new(&mut self.out).frame(|em| {
                em.destroy("view", &part(MENUS))?;
                em.patch_with("view", &part("root"), &[] as &[Prop], |em| {
                    window.draw_menus_row(em)
                })
            })?;
            self.refresh_app_menu(&id, &before, &after)?;
        }
        Ok(())
    }

    /// The menus of a window have changed while one of them may be open.
    fn refresh_app_menu(&mut self, id: &str, before: &[Shown], after: &[Shown]) -> io::Result<()> {
        let open = self.bars.open.as_ref().filter(|(window, _)| window == id);
        // Those behind something else name the menus that they open, which are still there.
        let Some(&(_, Which::Title(n))) = open else {
            return Ok(());
        };
        let Some(old) = before.get(n) else {
            return Ok(());
        };
        if after
            .get(n)
            .is_some_and(|new| (&new.id, &new.label) == (&old.id, &old.label))
        {
            let popup = Which::Title(n).popup();
            let (old, new) = (
                extras(&popup, &old.groups),
                extras(&popup, &after[n].groups),
            );
            if old == new {
                return Ok(());
            }
            let mut page = Page::new(());
            put_extras(&mut page, &new);
            return Emitter::new(&mut self.out).frame(|em| {
                for (id, _) in old
                    .iter()
                    .filter(|(id, _)| new.iter().all(|(i, _)| i != id))
                {
                    em.destroy("menu-item", id)?;
                }
                em.patch_with("popup", &popup, &[] as &[Prop], |em| em.raw(&page.commands))
            });
        }
        let seat = self.windows[id].seat.clone();
        match after.iter().position(|t| t.label == old.label) {
            Some(to) => self.open_app_menu(id, Which::Title(to), &seat),
            None => self.close_app_menu(),
        }
    }

    /// Have a row instead of a button in the windows of an app, or the other way around.
    fn change_menus(&mut self, id: &str) -> io::Result<()> {
        self.close_app_menu()?;
        let window = &self.windows[id];
        let mut all = self.bars.choices.clone();
        all.insert(window.app.clone(), !window.has_menus_row());
        let line = |(app, is_row): (&String, &bool)| {
            format!("{app}={}", if *is_row { "bar" } else { "button" })
        };
        let value: Vec<_> = all.iter().map(line).collect();
        let value = value.join(" ");
        Emitter::new(&mut self.out)
            .frame(|em| em.message("set", "menu-bars", &[val("value", value.as_str())]))?;
        self.use_menu_bars(&value)
    }

    /// What people have chosen for apps, such as `byo-notes=bar byo-paint=button`
    pub fn use_menu_bars(&mut self, value: &str) -> io::Result<()> {
        let all = value.split_whitespace().filter_map(|word| {
            let (app, look) = word.split_once('=')?;
            Some((app.to_owned(), look == "bar")).filter(|_| is_name(app))
        });
        self.bars.choices = all.collect();
        for id in self.stack.clone() {
            let window = &self.windows[&id];
            let is_other = self.bars.choice(&window.app) != window.chosen_menu_bar;
            // Those on a phone find out when they are on the desktop again.
            if is_other && window.phone.is_none() {
                self.build_again(&id, self.look)?;
            }
        }
        // A button and a row don't have the same titles.
        self.bars.is_old |= self.bars.follows;
        Ok(())
    }

    pub fn close_app_menu(&mut self) -> io::Result<()> {
        let Some((id, which)) = self.bars.open.take() else {
            return Ok(());
        };
        Emitter::new(&mut self.out).frame(|em| em.destroy("popup", &which.popup()))?;
        let Some(window) = self.windows.get_mut(&id) else {
            return Ok(());
        };
        window.open_title = None;
        Emitter::new(&mut self.out).frame(|em| window.mark_title(em))
    }

    /// Open the first one, as with a key. Returns whether the window has any.
    pub fn open_first_menu(&mut self, id: &str, seat: &str) -> io::Result<bool> {
        let id = self.owner(id);
        let Some(window) = self.windows.get(&id).filter(|w| w.shows_menus()) else {
            return Ok(false);
        };
        let which = match window.count_shown(&window.shown_menus()) {
            0 => Which::Rest,
            _ => Which::Title(0),
        };
        self.open_app_menu(&id, which, seat)?;
        Ok(true)
    }

    fn open_app_menu(&mut self, id: &str, which: Which, seat: &str) -> io::Result<()> {
        self.close_app_menu()?;
        let window = &self.windows[id];
        let titles = window.shown_menus();
        let shown = window.count_shown(&titles);
        let part = |name: String| format!("{}-{name}", window.prefix);
        let rest = match window.has_menus_button() {
            true => MENUS_BUTTON,
            false => MORE,
        };
        let mut props = Vec::new();
        match which {
            Which::Title(n) => {
                let Some(title) = titles.get(n).filter(|_| n < shown) else {
                    return Ok(());
                };
                if !title.id.is_empty() {
                    props.push(val("menu", title.id.clone()));
                }
                props.push(val("at", part(format!("{MENUS}{n}"))));
            }
            Which::Rest => props.push(val("at", part(rest.to_owned()))),
            Which::Choice => props.push(val("at", part(MENUS.to_owned()))),
        }
        if shown > 0 {
            let more = (shown < titles.len()).then(|| MORE.to_owned());
            let all = (0..shown).map(|n| format!("{MENUS}{n}")).chain(more);
            let all: Vec<_> = all.map(part).collect();
            props.push(val("bar", all.join(" ")));
        }
        props.push(val("window", id));
        props.extend(seat_prop(seat));
        // Otherwise, Settings and so on would only be in a menu that nobody sees.
        props.push(Prop::flag("app-items"));
        let popup = which.popup();
        let mut page = Page::new(());
        page.put_with("popup", &popup, &props, |page| {
            if let Which::Title(n) = which {
                put_extras(page, &extras(&popup, &titles[n].groups));
            }
            let rest = titles.iter().enumerate().skip(shown);
            for (n, title) in rest.filter(|_| which == Which::Rest) {
                let mut props = vec![val("label", title.label.clone())];
                if !title.id.is_empty() {
                    props.extend([val("type", "menu"), val("from", title.id.clone())]);
                }
                let id = format!("{popup}-{n}");
                let extras = extras(&id, &title.groups);
                match extras.is_empty() {
                    true => page.put("menu-item", &id, &props),
                    false => page.put_with("menu-item", &id, &props, |page| {
                        put_extras(page, &extras);
                    }),
                }
            }
            let is_button = window.shown_as() == Menus::Button;
            if is_button && which == Which::Rest {
                let (_, groups) = appmenu::in_button(&window.titles, &window.app_items);
                put_extras(page, &extras(&popup, &groups));
            }
            let has_change = which == Which::Choice || which == Which::Rest && shown == 0;
            if !has_change || !window.can_change_menus() {
                return;
            }
            let has_others = which == Which::Rest && !window.titles.is_empty();
            if has_others {
                let props = [val("type", "separator")];
                page.put("menu-item", &format!("{popup}-line"), &props);
            }
            let mut props = vec![val("label", "Menu Bar"), val("type", "checkbox")];
            props.extend(window.has_menus_row().then(|| Prop::flag("checked")));
            page.put("menu-item", &format!("{popup}{CHANGE}"), &props);
        });
        self.bars.open = Some((id.to_owned(), which));
        let window = self.windows.get_mut(id).expect("it was there");
        window.open_title = Some(which);
        Emitter::new(&mut self.out).frame(|em| {
            em.raw(&page.commands)?;
            window.mark_title(em)
        })
    }

    /// Someone has pressed the button for all menus that the platform has.
    pub fn press_menus(&mut self, id: &str, seat: &str) -> io::Result<()> {
        match &self.bars.open {
            Some((open, _)) if open == id => self.close_app_menu(),
            _ => self.open_app_menu(id, Which::Rest, seat),
        }
    }

    /// Something happens in the menus of a window. `None` if it is about something else.
    pub fn title_pressed(
        &mut self,
        kind: &EventKind,
        id: &str,
        part: &str,
        props: &[Prop],
    ) -> io::Result<Option<bool>> {
        let Some(name) = part.strip_prefix(MENUS) else {
            return Ok(None);
        };
        if *kind != EventKind::PointerDown {
            return Ok(Some(false));
        }
        let seat = prop(props, "seat").unwrap_or_default();
        self.emit_activate(id, seat)?;
        let is_primary = prop(props, "button").is_none_or(|b| b == "0");
        if let Some(which) = Which::parse(name).filter(|_| is_primary) {
            self.open_app_menu(id, which, seat)?;
        }
        let can_change = self.windows.get(id).is_some_and(Window::can_change_menus);
        if !is_primary && can_change {
            self.open_app_menu(id, Which::Choice, seat)?;
        }
        Ok(Some(true))
    }

    /// What `byo-popups` says about them. Returns whether it was about one of them.
    pub fn app_menu_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> io::Result<bool> {
        let id = id.rsplit(':').next().unwrap_or(id);
        let Some(name) = id.strip_prefix(POPUP) else {
            return Ok(false);
        };
        if let Some(which) = name.strip_suffix(CHANGE).and_then(Which::parse) {
            let open = self.bars.open.clone();
            if let Some((window, _)) = open.filter(|(_, w)| kind == "activate" && *w == which) {
                self.change_menus(&window)?;
            }
            return Ok(true);
        }
        // One that has been replaced may still say something.
        let open = self.bars.open.clone();
        let Some((window, _)) = open.filter(|(_, w)| Which::parse(name) == Some(*w)) else {
            return Ok(true);
        };
        match kind {
            "close" => self.close_app_menu()?,
            "switch" => {
                let to = prop(props, "to").unwrap_or_default();
                let to = to.rsplit(':').next().unwrap_or(to);
                let name = self.split(to).and_then(|(_, p)| p.strip_prefix(MENUS));
                if let Some(which) = name.and_then(Which::parse) {
                    let seat = prop(props, "seat").unwrap_or_default();
                    self.open_app_menu(&window, which, seat)?;
                }
            }
            _ => {}
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_many_as_fit() {
        let title = |label: &str| Shown {
            id: String::new(),
            label: label.into(),
            groups: Vec::new(),
        };
        let titles = ["File", "Edit", "View", "Window"].map(title);
        // 48 for each, and 64 for the last one
        assert_eq!(fitting(&titles, 208.0, 24.0), 4);
        // With space for what has the others
        assert_eq!(fitting(&titles, 200.0, 24.0), 3);
        assert_eq!(fitting(&titles, 100.0, 24.0), 1);
        assert_eq!(fitting(&titles, 20.0, 24.0), 0);
        assert_eq!(fitting(&[], 0.0, 24.0), 0);
    }
}

//! What a view looks like.

use std::collections::HashSet;
use std::path::PathBuf;

use byo::Prop;
use byo_kit::formats;
use byo_kit::out::{flag, val};
use byo_kit::page::{flag_if, shorten};
use byo_kit::{tr, trc};

use super::{
    COLUMN, EDITS, IN_STACK, MODES, Mode, Pane, SMALL, Stack, Told, View, draw_open, draw_sign,
    name_of, tile_space,
};
use crate::folder::{About, Entry, Folders, Sort, describe_kind, describe_time, home, search_of};
use crate::page::{Files as _, Page};
use crate::place::{self, describe as short_path};

impl View {
    pub fn customize(&self, seat: &str, page: &mut Page) {
        let seat = (!seat.is_empty()).then(|| val("seat", seat));
        page.message(
            "customize",
            &format!("{}-bar", self.prefix),
            seat.as_slice(),
        );
    }

    /// All of it
    pub fn draw(&mut self, folders: &mut Folders, page: &mut Page) -> Vec<Told> {
        self.load_all(folders);
        let mut told = Vec::new();
        if self.panel.is_some() {
            told.push(self.renew_panel());
        }
        let id = |part: &str| format!("{}-{part}", self.prefix);
        let class = format!(
            "relative flex-col-reverse overflow-clip {}",
            self.settings.class
        );
        let mut props = vec![
            val("class", class),
            val(
                "events",
                match (self.settings.is_editable, self.settings.is_browser) {
                    (true, true) => "keydown, pointerdown, dragover, resize",
                    (true, false) => EDITS,
                    (false, true) => "keydown, resize",
                    (false, false) => "keydown",
                },
            ),
        ];
        let sizes = self.settings.others.iter();
        props.extend(sizes.filter(|p| p.key() != "autofocus").cloned());
        page.put("view", &id("root"), &props);
        page.commands.extend(b" {");
        // From the bottom to the top: the buttons in the bar mirror what is below them, so that has
        // to be drawn before.
        self.draw_status(page);
        page.put(
            "view",
            &id("mid"),
            &[
                val("class", "flex-row flex-1 min-h-0"),
                // The bar is above it.
                val("safe-area", "0 inherit inherit"),
            ],
        );
        page.commands.extend(b" {");
        let class = match self.settings.is_browser {
            true => "w-full flex-1 min-h-0 flex-col",
            false => "flex-col flex-1 min-w-0 h-full",
        };
        if self.settings.is_browser {
            let mut nav = vec![
                val("name", "org.byo.Files"),
                // Whoever has the view knows whether a folder has an address.
                flag("private"),
                val("sidebar-width", "176"),
                flag("collapsible"),
                val("class", "flex-1 min-w-0 h-full"),
            ];
            nav.extend(self.pane_props());
            page.put("navigation-view", &id("nav"), &nav);
            page.commands.extend(b" {");
            page.slot("sidebar", |page| self.draw_places(page));
        }
        self.banner = self.banner_now(page);
        let mut main = vec![val("class", class)];
        main.extend(self.main_events().filter(|_| self.settings.is_browser));
        page.put("view", &id("main"), &main);
        page.commands.extend(b" {");
        self.draw_banner(page);
        self.draw_body(page);
        page.commands.extend(b"\n}");
        if self.settings.is_browser {
            page.commands.extend(b"\n}");
        }
        self.draw_panel(page);
        page.commands.extend(b"\n}");
        if self.settings.is_browser {
            self.draw_bar(page);
        }
        page.commands.extend(b"\n}");
        self.tell_desk(&mut told);
        told
    }

    pub(super) fn draw_bar(&self, page: &mut Page) {
        let id = |part: &str| format!("{}-{part}", self.prefix);
        // In a window without a title bar, the buttons are next to it.
        let class =
            "w-full h-safe-top-or-toolbar-md px-safe-top-or-toolbar border-b border-line-faint";
        let mut bar = vec![val("class", class)];
        if let Some(name) = &self.settings.toolbar {
            bar.push(val("name", &**name));
            bar.extend(self.settings.window.as_deref().map(|w| val("window", w)));
        }
        page.put_with("toolbar", &id("bar"), &bar, |page| {
            let button =
                |page: &mut Page, name: &str, [icon, label]: [&str; 2], rest: Vec<Prop>| {
                    let mut props = vec![val("icon", icon), val("label", label)];
                    props.extend(rest);
                    page.put("button", &id(name), &props);
                };
            let unless = |can: bool| (!can).then(|| flag("disabled"));
            let look = ["sf:sidebar.left fd:sidebar-show", tr!("Sidebar")];
            button(page, "side", look, self.side_props());
            let (back, forward) = (!self.past.is_empty(), !self.future.is_empty());
            let mut props = vec![
                val("name", "past"),
                val("label", tr!("Back and Forward")),
                flag("separators"),
            ];
            props.extend(unless(back || forward));
            page.put_with("button-group", &id("past"), &props, |page| {
                let look = ["sf:arrow.left fd:go-previous", tr!("Back")];
                button(page, "back", look, unless(back).into_iter().collect());
                let look = ["sf:arrow.right fd:go-next", tr!("Forward")];
                button(page, "forward", look, unless(forward).into_iter().collect());
            });
            let mut props = vec![val("name", "up")];
            let has_parent = self.search().is_some() || place::above(&self.path).is_some();
            props.extend(unless(has_parent));
            // Translators: a button that goes to the folder that this one is in
            let look = ["sf:arrow.up.folder fd:go-up", tr!("Enclosing Folder")];
            button(page, "up", look, props);
            let props = [
                val("name", "place"),
                val("label", tr!("Path")),
                val("min-width", "140"),
                flag("flexible"),
                flag("always"),
            ];
            page.put("toolbar-item", &id("place"), &props);
            page.commands.extend(b" {");
            if let Some((text, folder)) = self.search() {
                // Keys that the field has no use for
                let class = "flex-row flex-1 items-center px-2";
                let props = [val("class", class), val("events", "keydown")];
                page.put_with("view", &id("find"), &props, |page| {
                    let props = [
                        val("value", text),
                        val(
                            "placeholder",
                            // Translators: {name} is the folder in which one searches
                            tr!("Search “{name}”", name = name_of(folder)),
                        ),
                        val("purpose", "search"),
                        val("spelling", "off"),
                        val("events", "input,change"),
                        val("variant", "bubble"),
                        val("class", "w-full"),
                    ];
                    page.put("text-field", &id("query"), &props);
                });
            }
            let class = match self.search() {
                Some(_) => "hidden",
                None => "flex-row flex-1 min-w-0 items-center px-2 gap-1 overflow-clip",
            };
            page.view(&id("trail"), class, |page| {
                if self.search().is_some() {
                    return;
                }
                let home = home();
                let mut all = place::trail(self.here());
                // What home is in says nothing, here and on other computers.
                let known = |p: &PathBuf| {
                    let mut places = self.places.iter();
                    places.find(|k| k.path == *p && k.about != About::Heading)
                };
                let is_home =
                    |p: &PathBuf| *p == home || (!place::is_local(p) && known(p).is_some());
                if let Some(at) = all.iter().position(is_home) {
                    all.truncate(at + 1);
                }
                let trash = crate::ops::trash_files();
                if let Some(at) = all.iter().position(|p| Some(p) == trash.as_ref()) {
                    all.truncate(at + 1);
                }
                // The last few matter most.
                let most = if self.is_narrow() { 1 } else { 5 };
                for (i, path) in all.iter().enumerate().take(most).rev() {
                    let start = known(path).filter(|_| !place::is_local(path));
                    let name = start.map_or_else(|| name_of(path), |known| known.label.clone());
                    let name = shorten(&name, 24);
                    let outside = all.get(i + 1);
                    let is_mount =
                        !place::is_local(path) && outside.is_none_or(|p| place::is_local(p));
                    let color = if i == 0 { "text-fg" } else { "text-fg-muted" };
                    let class = "flex-row items-center gap-1 px-1 rounded shrink-0";
                    let events = match i {
                        0 => "pointerdown, pointermove, pointerup",
                        _ => "pointerdown",
                    };
                    let mut props = vec![
                        val("class", class),
                        val("events", events),
                        val("cursor", "pointer"),
                    ];
                    props.extend((i == 0).then(|| flag("draggable")));
                    page.put_with("view", &id(&format!("trail{i}")), &props, |page| {
                        if is_mount {
                            // One sees where the archive or the other computer begins.
                            let icon = match start {
                                Some(place) => place.icon(),
                                None => page.icons.of_mount(path),
                            };
                            let id = id(&format!("trail{i}-icon"));
                            page.named(&id, &icon, SMALL, "pointer-events-none");
                        } else if i == 0 {
                            // It stands for the folder, and can be dragged.
                            let icon = match known(path) {
                                Some(place) => place.icon(),
                                None => "mime:inode/directory".to_owned(),
                            };
                            page.named(&id("trail0-icon"), &icon, SMALL, "pointer-events-none");
                        }
                        let class = format!("text-sm whitespace-nowrap {color}");
                        page.text(&id(&format!("trail{i}-name")), &name, &class);
                    });
                    if i > 0 {
                        let class = "text-sm text-fg-faint/60";
                        page.text(&id(&format!("trail{i}-after")), "›", class);
                    }
                }
                self.draw_branch(page);
            });
            page.commands.extend(b"\n}");
            let mut props = vec![val("name", "search")];
            props.extend(self.search().map(|_| flag("selected")));
            let look = ["sf:magnifyingglass fd:edit-find", tr!("Search")];
            button(page, "look", look, props);
            let props = [
                val("name", "modes"),
                // Translators: as icons, a list and so on
                val("label", trc!("noun", "View")),
                val("size", "sm"),
                val("priority", "-1"),
            ];
            page.put_with("button-group", &id("modes"), &props, |page| {
                for (mode, name, icon) in MODES {
                    let label = match mode {
                        Mode::Grid => tr!("Icons"),
                        Mode::List => tr!("List"),
                        // Translators: Shows folders in a list that can be opened in place
                        Mode::Tree => tr!("Tree"),
                        // Translators: A view of files with one column for each folder
                        Mode::Columns => tr!("Columns"),
                    };
                    let selected = (mode == self.mode).then(|| flag("selected"));
                    let rest = selected.into_iter().collect();
                    button(page, &format!("mode-{name}"), [icon, label], rest);
                }
            });
            if self.settings.toolbar.is_some() {
                let props = byo_kit::share::props(self.can_share());
                page.put("button", &id("act-share"), &props);
            }
            // For those who want them. They do the same as those in the menu.
            let more = [
                (
                    "folder",
                    "sf:folder.badge.plus fd:folder-new",
                    tr!("New Folder"),
                ),
                ("trash", "sf:trash fd:user-trash", tr!("Move to Trash")),
                (
                    "info",
                    "sf:info.circle fd:dialog-information",
                    tr!("Show Info"),
                ),
                ("peek", "sf:eye fd:view-reveal", tr!("Quick Look")),
                (
                    "hidden",
                    "sf:eye.slash fd:view-hidden",
                    tr!("Show Hidden Files"),
                ),
            ];
            for (name, icon, label) in more {
                let changes = matches!(name, "folder" | "trash");
                if self.settings.toolbar.is_some() && (self.settings.is_editable || !changes) {
                    let props = vec![val("name", name), flag("hidden")];
                    button(page, &format!("act-{name}"), [icon, label], props);
                }
            }
        });
    }

    pub(crate) fn draw_places(&self, page: &mut Page) {
        let id = |part: &str| format!("{}-{part}", self.prefix);
        // Something can also be dropped next to the places, and has a menu there.
        let events = match self.settings.is_editable {
            true => "dragover, pointerdown",
            false => "pointerdown",
        };
        let class = "w-full h-full flex-col";
        let props = [val("class", class), val("events", events)];
        page.put_with("view", &id("places"), &props, |page| {
            let list = [
                self.here_at_side(),
                val("focusable", "controls"),
                val("class", "w-full flex-1 min-h-0"),
            ];
            page.put_with("source-list", &id("list"), &list, |page| {
                for (i, place) in self.places.iter().enumerate() {
                    let mut props = vec![
                        val("index", i.to_string()),
                        val("label", shorten(&place.label, 80)),
                    ];
                    let id = id(&format!("place{i}"));
                    if place.about == About::Heading {
                        props.push(flag("heading"));
                        page.put("source-item", &id, &props);
                        continue;
                    }
                    props.push(val("icon", place.icon()));
                    if let About::Device { away: Some(why) } = place.about {
                        props.extend([val("detail", why), flag("disabled")]);
                    }
                    page.put_with("source-item", &id, &props, |page| {
                        let over = [
                            val("class", "absolute inset-0"),
                            val("events", "pointerdown"),
                        ];
                        page.put("view", &format!("{id}-in"), &over);
                    });
                }
            });
        });
    }

    /// Which of the places is shown, if any
    pub(super) fn here_at_side(&self) -> Prop {
        let at = self.places.iter().position(|p| p.path == self.path);
        val("selected", at.map_or(String::new(), |i| i.to_string()))
    }

    pub(crate) fn body_id(&self) -> String {
        format!("{}-b{}", self.prefix, self.body)
    }

    /// The lists, in a new object
    pub(super) fn draw_body(&mut self, page: &mut Page) {
        let chosen: Vec<String> = self.panes.iter().map(|p| self.chosen(&p.rows)).collect();
        let mut panes = std::mem::take(&mut self.panes);
        let mut desk = self.desk.take();
        let id = self.body_id();
        if self.mode == Mode::Columns {
            let props = [
                val("class", "flex-1 min-h-0 w-full"),
                val("direction", "horizontal"),
            ];
            page.put_with("scroll-view", &id, &props, |page| {
                page.view(&format!("{id}-row"), "flex-row h-full", |page| {
                    for (pane, chosen) in panes.iter_mut().zip(&chosen) {
                        self.draw_pane(pane, chosen, page);
                    }
                    self.draw_look(page);
                });
            });
        } else {
            page.view(
                &id,
                "relative flex-col flex-1 min-h-0 w-full overflow-clip",
                |page| {
                    for (pane, chosen) in panes.iter_mut().zip(&chosen) {
                        match &mut desk {
                            Some(desk) if self.mode == Mode::Grid => {
                                self.draw_desk(desk, pane, page);
                            }
                            _ => self.draw_pane(pane, chosen, page),
                        }
                    }
                },
            );
        }
        self.desk = desk;
        self.panes = panes;
    }

    /// What the header of a list has, in the way that lists want it
    pub(super) fn columns(&self) -> String {
        let width = |name: &str, usual: u32| {
            let mut all = self.widths.split_whitespace();
            all.find_map(|w| w.strip_prefix(name)?.strip_prefix('=')?.parse().ok())
                .unwrap_or(usual)
        };
        let mut text = format!("name={} {}", tr!("Name"), width("name", 300));
        for sort in &self.columns_shown() {
            let (label, usual, more) = match sort {
                Sort::Size => (tr!("Size"), 90, " right"),
                // Translators: When a file was changed last
                Sort::Modified => (trc!("date", "Modified"), 140, ""),
                Sort::Place => (tr!("Where"), 160, ""),
                _ => (tr!("Kind"), 130, ""),
            };
            let name = sort.name();
            text += &format!("\n{name}={label} {}{more}", width(name, usual));
        }
        text
    }

    pub(super) fn columns_shown(&self) -> Vec<Sort> {
        let place = self.search().map(|_| Sort::Place);
        place.into_iter().chain(self.shown.clone()).collect()
    }

    pub(super) fn sort_props(&self) -> [Prop; 2] {
        let down = match self.sort.1 {
            true => flag("descending"),
            false => Prop::remove("descending"),
        };
        let by_fit = self.search().is_some() && self.sort == Default::default();
        let name = if by_fit { "" } else { self.sort.0.name() };
        [val("sort", name), down]
    }

    pub(super) fn draw_pane(&self, pane: &mut Pane, chosen: &str, page: &mut Page) {
        let id = self.pane_id(pane);
        let is_column = self.mode == Mode::Columns;
        let mut props = vec![
            val("count", pane.rows.len().to_string()),
            val("selected", chosen),
            val("class", "flex-1 min-h-0 w-full p-1"),
        ];
        match self.mode {
            Mode::Grid => {
                props.push(val("item-width", (self.size + 48).to_string()));
                props.push(val("item-height", (self.size + 54).to_string()));
            }
            _ => props.push(val("item-height", "26")),
        }
        if matches!(self.mode, Mode::List | Mode::Tree) {
            props.push(val("columns", self.columns()));
            props.extend(
                self.sort_props()
                    .into_iter()
                    .filter(|p| p.key() != "descending" || self.sort.1),
            );
        }
        if self.settings.is_multiple {
            props.push(val("selection", "multiple"));
        }
        if self.settings.is_editable {
            props.push(val("events", "focus, blur"));
        }
        if self.mode != Mode::Columns {
            // On a phone, nobody double-clicks.
            props.push(val("tap", "open"));
        }
        let focus = self.settings.others.iter().any(|p| p.key() == "autofocus");
        flag_if(&mut props, "draggable", self.settings.is_editable);
        flag_if(&mut props, "autofocus", focus && pane.number == 1);
        let class = match is_column {
            true => "relative flex-col h-full shrink-0 border-e border-line-faint",
            false => "relative flex-col flex-1 min-h-0 w-full",
        };
        let mut outer = vec![val("class", class)];
        if is_column {
            outer.push(val("width", COLUMN.to_string()));
        }
        pane.made.clear();
        pane.flights.stop();
        page.put_with("view", &format!("{id}-pane"), &outer, |page| {
            page.put_with(self.list_kind(), &id, &props, |page| {
                let rows = pane.range.0..(pane.range.1 + 1).min(pane.rows.len());
                for i in rows {
                    self.draw_row(pane, i, page);
                    pane.made.insert(pane.item(i));
                }
            });
            self.put_note(pane, page);
        });
    }

    pub(crate) fn put_note(&self, pane: &Pane, page: &mut Page) {
        let id = format!("{}-note", self.pane_id(pane));
        let class = "absolute left-0 top-16 w-full px-4 flex-col gap-3 items-center justify-center \
                     pointer-events-none";
        page.view(&id, class, |page| {
            let note = pane.note.as_deref().unwrap_or_default();
            // What is after the first line explains that.
            let (title, more) = note.split_once('\n').unzip();
            let class = match more {
                Some(_) => "max-w-full text-base font-semibold text-center text-fg",
                None => "max-w-full text-sm text-center text-fg-faint",
            };
            page.text(&format!("{id}-text"), title.unwrap_or(note), class);
            let class = "max-w-full text-sm text-center text-fg-muted";
            let more = more.unwrap_or_default();
            // It stays there, as most notes are changed later.
            page.text(
                &format!("{id}-more"),
                more,
                if more.is_empty() { "hidden" } else { class },
            );
            let button = |page: &mut Page, name: &str, label: &str| {
                let props = [
                    val("label", label),
                    val("size", "sm"),
                    val("class", "pointer-events-auto"),
                ];
                page.put("button", &format!("{id}-{name}"), &props);
            };
            if !note.is_empty() && page.icons.devices.can_stop(&pane.folder) {
                button(page, "cancel", tr!("Cancel"));
            }
            if !note.is_empty()
                && pane.rows.is_empty()
                && page.icons.devices.can_retry(&pane.folder)
            {
                button(page, "again", tr!("Try Again"));
            }
        });
    }

    pub(super) fn draw_note(&self, pane: &Pane, page: &mut Page) {
        let id = self.pane_id(pane);
        if page.icons.devices.device_of(&pane.folder).is_some() {
            page.remove("button", &format!("{id}-note-again"));
            page.remove("button", &format!("{id}-note-cancel"));
        }
        page.patch_with("view", &format!("{id}-pane"), |page| {
            self.put_note(pane, page)
        });
    }

    /// Make the items that the list wants, and none that it doesn't.
    pub(crate) fn fill(&self, pane: &mut Pane, page: &mut Page, is_new: bool) {
        self.fill_with(pane, page, is_new, &HashSet::new());
    }

    /// Make all of them anew, except for these places, which look the same as before.
    pub(super) fn fill_but(&self, pane: &mut Pane, page: &mut Page, same: &HashSet<usize>) {
        self.fill_with(pane, page, true, same);
    }

    pub(super) fn fill_with(
        &self,
        pane: &mut Pane,
        page: &mut Page,
        is_new: bool,
        same: &HashSet<usize>,
    ) {
        let wanted = pane.range.0..(pane.range.1 + 1).min(pane.rows.len());
        let id = self.pane_id(pane);
        let items: HashSet<usize> = wanted.clone().map(|i| pane.item(i)).collect();
        let mut gone: Vec<usize> = pane.made.iter().copied().collect();
        gone.retain(|i| !items.contains(i) && !pane.flights.is_leaving(*i));
        gone.sort_unstable();
        for i in gone {
            page.remove("list-item", &format!("{id}-r{i}"));
            pane.made.remove(&i);
        }
        let mut new: Vec<usize> = wanted
            .filter(|i| is_new || !pane.made.contains(&pane.item(*i)))
            .filter(|i| !same.contains(i))
            .collect();
        if pane.flights.has_names() {
            // Files come out from behind their stacks.
            new.sort_by_key(|i| pane.rows[*i].stack.is_some());
        }
        if new.is_empty() {
            return;
        }
        page.patch_with(self.list_kind(), &id, |page| {
            if is_new {
                self.draw_leaving(pane, page);
            }
            for i in new {
                self.draw_row(pane, i, page);
                pane.made.insert(pane.item(i));
            }
        });
    }

    pub(crate) fn draw_row(&self, pane: &Pane, index: usize, page: &mut Page) {
        let row = &pane.rows[index];
        if let Some(stack) = &row.stack {
            return self.draw_stack(pane, index, stack, page);
        }
        let entry = &*row.entry;
        let item = pane.item(index);
        let id = format!("{}-r{item}", self.pane_id(pane));
        let part = |name: &str| format!("{id}-{name}");
        let name = &entry.name;
        let color = if entry.is_hidden {
            "text-fg-faint"
        } else {
            "text-fg"
        };
        let class = match self.mode {
            Mode::Grid => tile_space(self.size),
            Mode::Columns => "flex-row items-center px-2 gap-2",
            _ => "",
        };
        let mut props = vec![val("index", index.to_string()), val("class", class)];
        props.extend(pane.flights.props(item));
        props.extend(self.is_renaming(entry).then(|| flag("editing")));
        page.put_with("list-item", &id, &props, |page| match self.mode {
            Mode::Grid if self.is_renaming(entry) => {
                page.icon(&part("i"), entry, self.size);
                self.draw_field(&part("e"), "w-full", page);
            }
            Mode::Grid => {
                page.icon(&part("i"), entry, self.size);
                let color = self.settings.color_on_desktop().unwrap_or(color);
                let class = format!("text-xs text-center break-words w-full {color}");
                page.text(&part("n"), &shorten(name, 30), &class);
                // At the lower right corner of the icon, which is in the middle, and 8 pixels from the top
                let (x, y) = (self.size / 2 - 12, self.size - 8);
                let class = format!(
                    "absolute top-[{y}px] left-1/2 ml-[{x}px] h-4 min-w-4 px-1 flex-row \
                     items-center justify-center rounded-full bg-surface border border-line-faint \
                     pointer-events-none"
                );
                let mut props = vec![val("class", class)];
                let has_badge = self
                    .has_badges(page)
                    .then(|| page.icons.versions.badge(&entry.path));
                flag_if(&mut props, "hidden", has_badge.flatten().is_none());
                if has_badge.is_some() {
                    page.put_with("view", &part("vb"), &props, |page| {
                        self.draw_badge(&part("v"), entry, "text-[10px]", page);
                    });
                }
            }
            Mode::Columns => {
                page.icon(&part("i"), entry, SMALL);
                page.view(&part("m"), "flex-1 min-w-0 overflow-clip", |page| {
                    if self.is_renaming(entry) {
                        return self.draw_field(&part("e"), "w-full", page);
                    }
                    let class = format!("text-sm whitespace-nowrap {color}");
                    page.text(&part("n"), &shorten(name, 26), &class);
                });
                self.draw_badge(&part("v"), entry, "text-xs shrink-0", page);
                let sign = self.leads_to(entry).map_or("", |_| "›");
                page.text(&part("a"), sign, "text-sm text-fg-faint");
            }
            Mode::List | Mode::Tree => {
                let in_name = |page: &mut Page| {
                    if self.mode == Mode::Tree || pane.has_stacks {
                        // In a list, only stacks open where they are.
                        let to = self.leads_to(entry).filter(|_| self.mode == Mode::Tree);
                        let is_open = to.map(|to| pane.open.contains(&to));
                        draw_sign(&id, row.depth, is_open, page);
                    }
                    page.icon(&part("i"), entry, SMALL);
                    if self.is_renaming(entry) {
                        return self.draw_field(&part("e"), "flex-1", page);
                    }
                    let class = format!("text-sm whitespace-nowrap {color}");
                    page.text(&part("n"), &shorten(name, 80), &class);
                    self.draw_badge(&part("v"), entry, "text-xs shrink-0 ps-1", page);
                };
                page.slot("name", |page| {
                    let class = "w-full flex-row items-center gap-1";
                    page.view(&part("m"), class, in_name);
                });
                for sort in &self.columns_shown() {
                    let text = match sort {
                        Sort::Size if entry.is_folder => String::new(),
                        Sort::Size => formats::bytes(entry.size),
                        Sort::Place => {
                            let folder = entry.path.parent().map(short_path);
                            shorten(&folder.unwrap_or_default(), 40)
                        }
                        Sort::Modified => describe_time(entry.modified, &jiff::Zoned::now()),
                        _ => describe_kind(entry.kind),
                    };
                    let name = sort.name();
                    page.slot(name, |page| {
                        let class = "text-xs text-fg-muted whitespace-nowrap";
                        page.text(&part(name), &text, class);
                    });
                }
            }
        });
    }

    /// Those that `byo-versions` is asked about
    pub fn folders_with_badges(&self) -> Vec<PathBuf> {
        if !self.settings.is_editable || self.settings.is_desktop {
            return Vec::new();
        }
        let folders = self
            .panes
            .iter()
            .flat_map(|p| p.open.iter().chain([&p.folder]));
        let folders = folders.filter(|f| search_of(f).is_none() && place::is_local(f));
        folders.cloned().collect()
    }

    pub(super) fn has_badges(&self, page: &Page) -> bool {
        page.icons.versions.is_used && self.settings.is_editable && !self.settings.is_desktop
    }

    pub(super) fn draw_badge(&self, id: &str, entry: &Entry, place: &str, page: &mut Page) {
        if !self.has_badges(page) {
            return;
        }
        let badge = page.icons.versions.badge(&entry.path);
        let (letter, color) = badge.unwrap_or_default();
        let class = format!("font-medium {color} {place}");
        let mut props = vec![val("content", letter), val("class", class)];
        flag_if(&mut props, "hidden", badge.is_none());
        page.put("text", id, &props);
    }

    pub fn redraw_badges(&self, files: &HashSet<PathBuf>, page: &mut Page) {
        if files.is_empty() || self.folders_with_badges().is_empty() {
            return;
        }
        for pane in &self.panes {
            let is_other = |i: &usize| {
                let row = &pane.rows[*i];
                row.stack.is_none()
                    && files.contains(&row.entry.path)
                    && !self.is_renaming(&row.entry)
                    && pane.made.contains(&pane.item(*i))
            };
            let rows: Vec<usize> = (0..pane.rows.len()).filter(is_other).collect();
            if !rows.is_empty() {
                page.patch_with(self.list_kind(), &self.pane_id(pane), |page| {
                    rows.iter().for_each(|i| self.draw_row(pane, *i, page));
                });
            }
        }
    }

    /// After the path: the branch that the folder is on. It opens what has changed.
    pub(super) fn draw_branch(&self, page: &mut Page) {
        let Some(branch) = &self.branch else { return };
        let id = |part: &str| format!("{}-branch{part}", self.prefix);
        let class = "flex-row items-center gap-1 ms-2 px-1 rounded min-w-0 overflow-clip";
        let props = [
            val("class", class),
            val("events", "pointerdown"),
            val("cursor", "pointer"),
        ];
        page.put_with("view", &id(""), &props, |page| {
            let icon = "sf:arrow.triangle.branch fd:vcs-branch fd:git-branch";
            page.named(&id("-icon"), icon, 14, "pointer-events-none");
            page.text(&id("-name"), branch, "text-xs text-fg-muted truncate");
        });
    }

    pub fn update_branch(&mut self, page: &mut Page) {
        let branch = page.icons.versions.branch(self.here());
        if branch == self.branch.as_deref() {
            return;
        }
        self.branch = branch.map(str::to_owned);
        if !self.settings.is_browser || self.search().is_some() {
            return;
        }
        match self.branch {
            Some(_) => {
                let trail = format!("{}-trail", self.prefix);
                page.patch_with("view", &trail, |page| self.draw_branch(page));
            }
            None => page.remove("view", &format!("{}-branch", self.prefix)),
        }
    }

    /// Several files in a row like that of a folder
    pub(super) fn draw_stack_row(&self, pane: &Pane, index: usize, stack: &Stack, page: &mut Page) {
        let row = &pane.rows[index];
        let id = format!("{}-r{index}", self.pane_id(pane));
        let part = |name: &str| format!("{id}-{name}");
        let is_column = self.mode == Mode::Columns;
        let class = match is_column {
            true => "flex-row items-center px-2 gap-2",
            false => "",
        };
        let icon = |page: &mut Page| {
            let names = "sf:square.stack.3d.up.fill fd:folder";
            page.named(&part("i"), names, SMALL, "shrink-0");
        };
        let name = |page: &mut Page| {
            let label = format!("{} ({})", row.entry.name, stack.files.len());
            page.text(&part("n"), &label, "text-sm whitespace-nowrap text-fg");
        };
        let props = [val("index", index.to_string()), val("class", class)];
        page.put_with("list-item", &id, &props, |page| {
            if is_column {
                icon(page);
                page.view(&part("m"), "flex-1 min-w-0 overflow-clip", name);
                page.text(&part("a"), "›", "text-sm text-fg-faint");
                return;
            }
            page.slot("name", |page| {
                let class = "w-full flex-row items-center gap-1";
                page.view(&part("m"), class, |page| {
                    draw_sign(&id, row.depth, Some(stack.is_open), page);
                    icon(page);
                    name(page);
                });
            });
            if self.columns_shown().contains(&Sort::Size) {
                let size: u64 = stack.files.iter().map(|f| f.size).sum();
                page.slot(Sort::Size.name(), |page| {
                    let class = "text-xs text-fg-muted whitespace-nowrap";
                    page.text(&part(Sort::Size.name()), &formats::bytes(size), class);
                });
            }
        });
    }

    /// Several files on top of each other
    pub(super) fn draw_stack(&self, pane: &Pane, index: usize, stack: &Stack, page: &mut Page) {
        if self.mode != Mode::Grid {
            return self.draw_stack_row(pane, index, stack, page);
        }
        let item = pane.item(index);
        let id = format!("{}-r{item}", self.pane_id(pane));
        let part = |name: &str| format!("{id}-{name}");
        let class = tile_space(self.size);
        let mut props = vec![val("index", index.to_string()), val("class", class)];
        props.extend(pane.flights.props(item));
        page.put_with("list-item", &id, &props, |page| {
            let size = self.size;
            let space = format!("relative w-[{size}px] h-[{size}px] shrink-0");
            page.view(&part("s"), &space, |page| {
                if stack.is_open {
                    return draw_open(&part("o"), size, page);
                }
                let shown = stack.files.len().min(IN_STACK.len());
                let files = stack.files[..shown].iter().rev();
                for (i, (file, class)) in files.zip(&IN_STACK[3 - shown..]).enumerate() {
                    page.view(&part(&format!("f{i}")), class, |page| {
                        page.icon(&part(&format!("f{i}i")), file, size);
                    });
                }
            });
            let label = format!("{} ({})", pane.rows[index].entry.name, stack.files.len());
            let color = self.settings.color_on_desktop().unwrap_or("text-fg");
            page.text(
                &part("n"),
                &label,
                &format!("text-xs text-center w-full {color}"),
            );
        });
    }
}

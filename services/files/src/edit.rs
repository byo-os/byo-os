//! What a view does with files besides showing them: renaming, menus, and what is dropped on it.

use std::path::{Path, PathBuf};

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::props::{get, has};

use crate::folder::{Entry, Folders, Sort};
use crate::ops::{self, Job};
use crate::page::Page;
use crate::view::{Act, Mode, Status, Told, View};

/// Pairs of these are what menus have.
type Item = (&'static str, &'static str, &'static str);

/// Files that are selected
/// Those that begin with a star are there with Alt, for the one before them.
const FILES: [Item; 13] = [
    ("open", "Open", "Enter"),
    ("with", "Open with", ""),
    ("", "", ""),
    ("cut", "Cut", "Ctrl+X"),
    ("copy", "Copy", "Ctrl+C"),
    ("*copy-path", "Copy as path", "Ctrl+Alt+C"),
    ("duplicate", "Duplicate", "Ctrl+D"),
    ("", "", ""),
    ("rename", "Rename…", "F2"),
    ("trash", "Move to trash", "Delete"),
    ("*delete", "Delete for good…", "Shift+Delete"),
    ("info", "Information", "Ctrl+I"),
    ("favor", "Add to the sidebar", ""),
];

const FOLDER: [Item; 9] = [
    ("folder", "New folder", "Ctrl+Shift+N"),
    ("paste", "Paste", "Ctrl+V"),
    ("*move-here", "Move here", "Ctrl+Alt+V"),
    ("", "", ""),
    ("sort", "Sort by", ""),
    ("size", "Icon size", ""),
    ("column", "Show", ""),
    ("hidden", "Show hidden files", "Ctrl+H"),
    ("info", "Information", "Ctrl+I"),
];

const TRASHED: [Item; 4] = [
    ("restore", "Put back", ""),
    ("copy", "Copy", "Ctrl+C"),
    ("", "", ""),
    ("delete", "Delete for good…", "Delete"),
];

const TRASH: [Item; 1] = [("empty", "Empty trash…", "")];

/// The keys for what an app can have done, for its own menus
pub fn keys_of(name: &str) -> Option<(&'static str, &'static [&'static str])> {
    const CTRL: &[&str] = &["mod-ctrl"];
    const ALT: &[&str] = &["mod-ctrl", "mod-alt"];
    const BOTH: &[&str] = &["mod-ctrl", "mod-shift"];
    Some(match name {
        "cut" => ("x", CTRL),
        "copy" => ("c", CTRL),
        "copy-path" => ("c", ALT),
        "move-here" => ("v", ALT),
        "delete" => ("Delete", &["mod-shift"]),
        "paste" => ("v", CTRL),
        "duplicate" => ("d", CTRL),
        "undo" => ("z", CTRL),
        "redo" => ("z", BOTH),
        "folder" => ("n", BOTH),
        "rename" => ("F2", &[]),
        "trash" => ("Delete", &[]),
        "hidden" => ("h", CTRL),
        "peek" => (" ", &[]),
        "icons" => ("1", CTRL),
        "list" => ("2", CTRL),
        "tree" => ("3", CTRL),
        "columns" => ("4", CTRL),
        "info" => ("i", CTRL),
        "find" => ("f", CTRL),
        "larger" => ("+", CTRL),
        "smaller" => ("-", CTRL),
        "usual-size" => ("0", CTRL),
        _ => return None,
    })
}

pub(crate) const SORTS: [(Sort, &str); 4] = [
    (Sort::Name, "Name"),
    (Sort::Size, "Size"),
    (Sort::Modified, "Modified"),
    (Sort::Kind, "Kind"),
];

impl View {
    pub(crate) fn is_renaming(&self, entry: &Entry) -> bool {
        self.renaming
            .as_ref()
            .is_some_and(|(p, _)| *p == entry.path)
    }

    pub(crate) fn draw_field(&self, id: &str, class: &str, page: &mut Page) {
        let Some((_, name)) = &self.renaming else {
            return;
        };
        let props = [
            val("value", &**name),
            val("events", "input,change"),
            val("variant", "inline"),
            val("class", class),
        ];
        page.put("text-field", id, &props);
    }

    pub(crate) fn pane_with(&self, path: &Path) -> Option<usize> {
        let has_it = |r: &crate::view::Row| r.entry.path == path;
        self.panes.iter().position(|p| p.rows.iter().any(has_it))
    }

    /// The row with a file, if it can be seen: which it is, and its ID.
    fn row_of(&self, path: &Path) -> Option<(usize, usize, String)> {
        let pane = self.pane_with(path)?;
        let rows = &self.panes[pane].rows;
        let row = rows.iter().position(|r| r.entry.path == path)?;
        let id = format!("{}-r{row}", self.pane_id(&self.panes[pane]));
        self.panes[pane]
            .made
            .contains(&row)
            .then_some((pane, row, id))
    }

    /// What will be there soon is to be selected, and gets a name if a seat wants that.
    pub fn expect(&mut self, coming: Vec<PathBuf>, naming: Option<String>) {
        self.coming = coming;
        self.naming = naming;
    }

    /// Give the file that is selected another name.
    pub(crate) fn rename(&mut self, seat: &str, page: &mut Page) {
        let Some(entry) = self.single() else {
            return;
        };
        let (path, name, is_folder) = (entry.path.clone(), entry.name.clone(), entry.is_folder);
        let Some((pane, row, id)) = self.row_of(&path) else {
            return;
        };
        // What comes after the dot mostly stays.
        let end = name.rfind('.').filter(|d| *d > 0 && !is_folder);
        let rest = end.map_or(0, |d| name[d..].chars().count());
        self.renaming = Some((path, name));
        page.remove("text", &format!("{id}-n"));
        self.redraw_row(pane, row, page);
        let field = format!("{id}-e");
        page.focus(&field, seat);
        let seat = (!seat.is_empty()).then(|| val("seat", seat));
        let mut send = |kind: &str, props: &[Prop]| {
            let props: Vec<_> = props.iter().chain(&seat).cloned().collect();
            page.message(kind, &field, &props);
        };
        send("select", &[val("by", "all")]);
        if rest <= 8 {
            let back = [
                val("by", "character"),
                val("to", "backward"),
                flag("extend"),
            ];
            (0..rest).for_each(|_| send("move", &back));
        }
    }

    fn redraw_row(&self, pane: usize, row: usize, page: &mut Page) {
        let pane = &self.panes[pane];
        page.patch_with(self.list_kind(), &self.pane_id(pane), |page| {
            self.draw_row(pane, row, page);
        });
    }

    /// Put the name in the place of the field. Returns what has to be done for the new one.
    pub(crate) fn finish_renaming(&mut self, is_wanted: bool, page: &mut Page) -> Option<Told> {
        let (path, name) = self.renaming.take()?;
        if let Some((pane, row, id)) = self.row_of(&path) {
            page.remove("text-field", &format!("{id}-e"));
            self.redraw_row(pane, row, page);
        }
        let name = name.trim();
        if !is_wanted || name.is_empty() || path.file_name().is_some_and(|n| n == name) {
            return None;
        }
        if name.contains('/') || matches!(name, "." | "..") {
            let text = "Names can't have a “/” in them".to_owned();
            self.say(Some(Status::Error(text)), page);
            return None;
        }
        let to = path.with_file_name(name);
        self.coming = vec![to.clone()];
        Some(Told::Run(Job::Rename(vec![(path, to)])))
    }

    // -- What is below ----------------------------------------------------------

    pub fn say(&mut self, status: Option<Status>, page: &mut Page) {
        if self.status == status {
            return;
        }
        if self.status.is_some() {
            page.remove("view", &format!("{}-status", self.prefix));
        }
        self.status = status;
        let root = format!("{}-root", self.prefix);
        page.patch_with("view", &root, |page| {
            self.draw_status(page);
            // It is below this, so before it.
            page.patch("view", &format!("{}-mid", self.prefix), &[]);
        });
    }

    pub(crate) fn draw_status(&self, page: &mut Page) {
        let id = |part: &str| format!("{}-{part}", self.prefix);
        let (text, buttons): (_, &[_]) = match &self.status {
            None => return,
            Some(Status::Busy(text)) => (text, &[("stop", "Stop", "default")]),
            Some(Status::Error(text)) => (text, &[("no", "OK", "default")]),
            Some(Status::Ask(text, _)) => (
                text,
                &[("no", "Cancel", "default"), ("yes", "Delete", "danger")],
            ),
        };
        let class = "flex-row items-center gap-2 px-3 h-11 shrink-0 border-t border-line";
        page.view(&id("status"), class, |page| {
            page.view(
                &id("status-space"),
                "flex-1 min-w-0 overflow-clip",
                |page| {
                    page.text(
                        &id("status-text"),
                        text,
                        "text-sm text-fg whitespace-nowrap",
                    );
                },
            );
            for (name, label, variant) in buttons {
                let props = [
                    val("label", *label),
                    val("variant", *variant),
                    val("size", "sm"),
                ];
                page.put("button", &id(&format!("say-{name}")), &props);
            }
        });
    }

    fn ask_to_delete(&mut self, paths: Vec<PathBuf>, page: &mut Page) {
        let text = match &paths[..] {
            [] => return,
            [path] => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                format!("Delete “{name}”? It can't be brought back.")
            }
            all => format!("Delete {} files? They can't be brought back.", all.len()),
        };
        self.say(Some(Status::Ask(text, Job::Delete(paths))), page);
    }

    // -- What is dropped --------------------------------------------------------

    /// Which file an object of ours is for, or the pane that it is in.
    fn at(&self, target: &str) -> Option<(usize, Option<usize>)> {
        let id = target.split_once(':').map_or(target, |(_, id)| id);
        let mut parts = id.strip_prefix(&*self.prefix)?.split('-').skip(1);
        let number: u64 = parts.next()?.strip_prefix('p')?.parse().ok()?;
        let pane = self.panes.iter().position(|p| p.number == number)?;
        let row = parts.next().and_then(|r| r.strip_prefix('r')?.parse().ok());
        let row = row.filter(|r| *r < self.panes[pane].rows.len());
        Some((pane, row))
    }

    /// The folder that something would get into there, and the object that is for it.
    pub fn drop_at(&self, target: &str) -> Option<(PathBuf, (&'static str, String))> {
        let id = target.split_once(':').map_or(target, |(_, id)| id);
        if let Some(rest) = id.strip_prefix(&format!("{}-place", self.prefix)) {
            let number = rest.split('-').next()?.parse::<usize>().ok()?;
            let path = self.places.get(number)?.path.clone();
            return Some((path, ("view", format!("{}-place{number}", self.prefix))));
        }
        // Next to the places, it becomes one.
        if id == format!("{}-places", self.prefix) {
            return Some((PathBuf::new(), ("view", id.to_owned())));
        }
        let (pane, row) = self.at(target)?;
        let pane = &self.panes[pane];
        let id = self.pane_id(pane);
        let folder = row
            .map(|r| (r, &pane.rows[r].entry))
            .filter(|(_, e)| e.is_folder);
        Some(match folder {
            Some((row, entry)) => (entry.path.clone(), ("list-item", format!("{id}-r{row}"))),
            None => (pane.folder.clone(), ("view", format!("{id}-pane"))),
        })
    }

    /// Show where something would get to.
    pub fn show_over(&mut self, place: Option<(&str, String)>, page: &mut Page) {
        let id = place.as_ref().map(|(_, id)| id.clone());
        if self.over == id {
            return;
        }
        let mark = format!("{}-over", self.prefix);
        if self.over.is_some() {
            page.remove("view", &mark);
        }
        self.over = id;
        if let Some((kind, id)) = place {
            page.patch_with(kind, &id, |page| {
                let class = "absolute left-0 top-0 w-full h-full rounded-md border-2 \
                             border-accent bg-accent/15 pointer-events-none";
                page.view(&mark, class, |_| ());
            });
        }
    }

    // -- Events -----------------------------------------------------------------

    /// `None` if it isn't about changing files.
    #[expect(clippy::too_many_arguments, reason = "all are needed for some event")]
    pub(crate) fn edit_event(
        &mut self,
        kind: &str,
        part: &str,
        props: &[Prop],
        seat: &str,
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) -> Option<bool> {
        let act = |act| Told::Act(act, seat.to_owned());
        match (kind, part) {
            ("close", "menu") => told.push(act(Act::CloseMenu)),
            ("press", "say-stop") => told.push(act(Act::Stop)),
            ("press", "say-no") => self.say(None, page),
            ("press", "say-yes") => {
                if let Some(Status::Ask(_, job)) = self.status.clone() {
                    self.say(None, page);
                    told.push(Told::Run(job));
                }
            }
            ("input", _) if part.ends_with("-e") => {
                if let Some((_, name)) = &mut self.renaming {
                    get(props, "value").unwrap_or_default().clone_into(name);
                }
            }
            ("change", _) if part.ends_with("-e") => {
                if let Some((_, name)) = &mut self.renaming {
                    get(props, "value").unwrap_or_default().clone_into(name);
                }
                told.extend(self.finish_renaming(true, page));
                if has(props, "entered") {
                    self.focus(seat, page);
                }
            }
            ("change", "info-locked" | "info-runs") => {
                let is_on = get(props, "checked") == Some("true");
                self.set_right(&part["info-".len()..], is_on, page);
            }
            ("pointerdown", part)
                if get(props, "button") == Some("2") && part.starts_with("place") =>
            {
                let index = part["place".len()..].parse().ok()?;
                told.extend(self.place_menu(index, props, seat));
            }
            // The folder that is shown can be dragged by its name.
            ("pointerdown", "trail0") => self.holds_name = true,
            ("pointerup" | "lostpointercapture", "trail0") => self.holds_name = false,
            ("pointermove", "trail0") => {
                if get(props, "buttons") == Some("1") && std::mem::take(&mut self.holds_name) {
                    told.push(act(Act::DragFolder));
                }
            }
            ("activate", _) => {
                let name = part.strip_prefix("do-")?;
                if let Some(index) = name.strip_prefix("app") {
                    told.push(act(Act::With(index.parse().ok()?)));
                    return Some(true);
                }
                self.choose_item(name, seat, folders, page, told);
            }
            ("pointerdown", "root") => {
                let is_second = get(props, "button") == Some("2");
                let at = self.at(get(props, "target")?).filter(|_| is_second);
                let Some((pane, row)) = at else {
                    return Some(false);
                };
                let row = row.map(|r| &self.panes[pane].rows[r].entry.path);
                let is_for_files = row.is_some_and(|p| self.selected.contains(p));
                self.active = pane;
                let place = [("x", "client-x"), ("y", "client-y")];
                let place = place.map(|(n, from)| val(n, get(props, from).unwrap_or("0")));
                told.push(act(Act::Menu(place.into(), is_for_files)));
            }
            _ => return None,
        }
        Some(true)
    }

    pub(crate) fn choose_item(
        &mut self,
        name: &str,
        seat: &str,
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) {
        let act = |act| Told::Act(act, seat.to_owned());
        let selected = self.selected.clone();
        match name {
            "open" => match self.single() {
                Some(entry) if entry.is_folder && !self.settings.is_desktop => {
                    let path = entry.path.clone();
                    told.extend(self.change(seat, folders, page, |v| v.navigate(path)));
                }
                _ => told.extend(selected.into_iter().map(Told::Open)),
            },
            "cut" => told.push(act(Act::Cut)),
            "copy" => told.push(act(Act::Copy)),
            "paste" => told.push(act(Act::Paste)),
            "copy-path" => told.push(act(Act::CopyPath)),
            "move-here" => told.push(act(Act::MoveHere)),
            "duplicate" => told.push(act(Act::Duplicate)),
            "folder" => told.push(act(Act::NewFolder)),
            "restore" => told.push(act(Act::Restore)),
            "rename" => self.rename(seat, page),
            "trash" if !selected.is_empty() => told.push(Told::Run(Job::Trash(selected))),
            "delete" => self.ask_to_delete(selected, page),
            "empty" => {
                let files = std::fs::read_dir(ops::trash_files());
                let files = files.into_iter().flatten().flatten().map(|e| e.path());
                self.ask_to_delete(files.collect(), page);
            }
            "hidden" => {
                self.show_hidden = !self.show_hidden;
                self.reload_all(folders, page);
            }
            "info" => self.toggle_panel(page, told),
            "favor" => told.push(act(Act::Favor(selected, true))),
            _ => {
                let number = |start| name.strip_prefix(start)?.parse::<usize>().ok();
                let place = |n: usize| Some(self.places.get(n)?.path.clone());
                if let Some(path) = number("at").and_then(place) {
                    told.extend(self.change(seat, folders, page, |v| v.navigate(path)));
                } else if let Some(path) = number("unfavor").and_then(place) {
                    told.push(act(Act::Favor(vec![path], false)));
                } else if let Some(size) = number("size") {
                    told.extend(self.change(seat, folders, page, |v| v.set_size(size as u32)));
                } else if let Some(name) = name.strip_prefix("column-") {
                    let sort = Sort::parse(name);
                    told.extend(self.change(seat, folders, page, |v| v.toggle_column(sort)));
                }
                let sort = SORTS
                    .iter()
                    .find(|(s, _)| name == format!("by-{}", s.name()));
                if let Some((sort, _)) = sort {
                    self.sort_by(*sort, folders, page);
                }
            }
        }
    }

    pub(crate) fn edit_key(
        &mut self,
        key: &str,
        props: &[Prop],
        seat: &str,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) -> Option<bool> {
        let act = |act| Told::Act(act, seat.to_owned());
        if self.renaming.is_some() {
            // What the field has no use for
            if matches!(key, "Enter" | "Escape") {
                told.extend(self.finish_renaming(key == "Enter", page));
                self.focus(seat, page);
            }
            return Some(matches!(key, "Enter" | "Escape"));
        }
        let ctrl = has(props, "mod-ctrl") || has(props, "mod-meta");
        let (shift, alt) = (has(props, "mod-shift"), has(props, "mod-alt"));
        let is_trash = ops::is_in_trash(self.here());
        let selected = self.selected.clone();
        let is_some = !selected.is_empty();
        let lower = key.to_lowercase();
        match &*lower {
            "backspace" if ctrl && is_trash => self.ask_to_delete(selected, page),
            "backspace" if ctrl && is_some => told.push(Told::Run(Job::Trash(selected))),
            "backspace" if ctrl => {}
            "c" if ctrl && alt && is_some => told.push(act(Act::CopyPath)),
            "v" if ctrl && alt && !is_trash => told.push(act(Act::MoveHere)),
            _ if alt => return None,
            "escape" if matches!(self.status, Some(Status::Ask(..) | Status::Error(_))) => {
                self.say(None, page);
            }
            "f2" if !is_trash => self.rename(seat, page),
            "delete" if shift || is_trash => self.ask_to_delete(selected, page),
            "delete" if is_some => told.push(Told::Run(Job::Trash(selected))),
            "contextmenu" | "f10" if shift || lower == "contextmenu" => {
                let first = selected.first().and_then(|p| self.row_of(p));
                let at = first.map_or_else(
                    || format!("{}-root", self.prefix),
                    |(.., id)| format!("{id}-i"),
                );
                told.push(act(Act::Menu(vec![val("at", at)], is_some)));
            }
            "c" if ctrl && is_some => told.push(act(Act::Copy)),
            "x" if ctrl && is_some && !is_trash => told.push(act(Act::Cut)),
            "v" if ctrl && !is_trash => told.push(act(Act::Paste)),
            "d" if ctrl && is_some && !is_trash => told.push(act(Act::Duplicate)),
            "n" if ctrl && shift && !is_trash => told.push(act(Act::NewFolder)),
            "z" if ctrl => told.push(act(if shift { Act::Redo } else { Act::Undo })),
            _ => return None,
        }
        Some(true)
    }

    /// What can be done, as a menu. Apps for "Open with" come later.
    pub fn draw_menu(&self, at: &[Prop], for_files: bool, can_paste: bool, page: &mut Page) {
        let is_trash = ops::is_in_trash(self.here());
        let items: &[Item] = match (is_trash, for_files) {
            (false, true) => &FILES,
            (false, false) => &FOLDER,
            (true, true) => &TRASHED,
            (true, false) => &TRASH,
        };
        let is_single = self.selected.len() == 1;
        let is_folder = self.single().is_some_and(|e| e.is_folder);
        let is_file = self.single().is_some_and(|e| !e.is_folder);
        page.put_with("popup", &format!("{}-menu", self.prefix), at, |page| {
            for (i, (name, label, shortcut)) in items.iter().enumerate() {
                if name.is_empty() {
                    let id = format!("{}-line-{i}", self.prefix);
                    page.put("menu-item", &id, &[val("type", "separator")]);
                    continue;
                }
                let is_on = match *name {
                    "with" if !is_file => continue,
                    "favor" if !self.settings.is_browser || !is_folder => continue,
                    "size" if self.mode != Mode::Grid => continue,
                    "column" if !matches!(self.mode, Mode::List | Mode::Tree) => continue,
                    // There is no place for it on the desktop.
                    "info" if self.settings.is_desktop => continue,
                    "rename" => is_single,
                    "paste" | "*move-here" => can_paste,
                    _ => true,
                };
                let mut props = vec![val("label", *label), val("shortcut", *shortcut)];
                byo_kit::page::flag_if(&mut props, "disabled", !is_on);
                byo_kit::page::flag_if(&mut props, "alternate", name.starts_with('*'));
                let name = &name.trim_start_matches('*');
                byo_kit::page::flag_if(&mut props, "danger", *name == "delete");
                if matches!(*name, "hidden" | "info") {
                    let is_shown = match *name {
                        "info" => self.panel.is_some(),
                        _ => self.show_hidden,
                    };
                    props.push(val("type", "checkbox"));
                    byo_kit::page::flag_if(&mut props, "checked", is_shown);
                }
                let id = format!("{}-do-{name}", self.prefix);
                match *name {
                    "size" | "column" => {
                        page.put_with("menu-item", &id, &props, |page| self.note_items(name, page));
                    }
                    "sort" => page.put_with("menu-item", &id, &props, |page| {
                        for (sort, label) in SORTS {
                            let id = format!("{}-do-by-{}", self.prefix, sort.name());
                            let mut props = vec![val("label", label), val("type", "radio")];
                            byo_kit::page::flag_if(&mut props, "checked", self.sort.0 == sort);
                            page.put("menu-item", &id, &props);
                        }
                    }),
                    "with" => page.put_with("menu-item", &id, &props, |page| {
                        let id = format!("{}-do-none", self.prefix);
                        let props = [val("label", "No app for it"), flag("disabled")];
                        page.put("menu-item", &id, &props);
                    }),
                    _ => page.put("menu-item", &id, &props),
                }
            }
        });
    }
}

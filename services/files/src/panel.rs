//! What is next to the files of a view: what there is to know about those that are selected, and
//! the places at the side that people have chosen themselves.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::formats;
use byo_kit::out::{flag, val};
use byo_kit::page::{flag_if, shorten};
use byo_kit::props::get;
use byo_kit::{tr, tr_later, tr_now, trc, trn};

use crate::devices::{Devices, device_in};
use crate::folder::{About, Entry, Folders, Place, describe_kind, describe_time};
use crate::groups::GROUPINGS;
use crate::page::{Files as _, Page};
use crate::place::{self, describe as short_path};
use crate::sources::Sources;
use crate::system;
use crate::view::usual_size;
use crate::view::{Act, Mode, Told, View};

/// How long something has to be held over a folder until that opens
const SPRING: Duration = Duration::from_millis(900);

/// How large icons can be
pub const SIZES: [(u32, &str); 6] = [
    (32, tr_later!("Extra Small")),
    (48, tr_later!("Small")),
    // Translators: A size of icons
    (64, tr_later!("Medium")),
    (96, tr_later!("Large")),
    (128, tr_later!("Extra Large")),
    (192, tr_later!("Huge")),
];

/// How large all is that is selected, folders with everything in them
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Measured {
    pub size: u64,
    pub files: u64,
    pub is_done: bool,
}

/// Count what is in files and folders. `tell` says whether to go on.
pub fn measure(paths: &[PathBuf], mut tell: impl FnMut(&Measured) -> bool) -> Measured {
    let mut found = Measured::default();
    let mut left = paths.to_vec();
    let mut told = Instant::now();
    while let Some(path) = left.pop() {
        // What links lead to is somewhere else.
        let Ok(info) = path.symlink_metadata() else {
            continue;
        };
        if info.is_dir() {
            let inside = std::fs::read_dir(&path).into_iter().flatten().flatten();
            left.extend(inside.map(|e| e.path()));
        } else {
            found.size += info.len();
            found.files += 1;
        }
        if told.elapsed() > Duration::from_millis(300) {
            told = Instant::now();
            if !tell(&found) {
                return found;
            }
        }
    }
    found.is_done = true;
    found
}

/// The panel, while it is open
#[derive(Default)]
pub struct Panel {
    measured: Option<Measured>,
    /// Ends the counting if nobody wants to know it any more.
    stop: Arc<AtomicBool>,
    /// What it is about
    paths: Vec<PathBuf>,
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Something is held over a folder.
pub struct Hover {
    id: String,
    since: Instant,
}

impl View {
    /// What the panel is about: what is selected, or else the folder
    fn about(&self) -> Vec<PathBuf> {
        match self.selected.is_empty() {
            true => vec![self.here().to_owned()],
            false => self.selected.clone(),
        }
    }

    /// Show it, or what it is about now.
    pub(crate) fn update_panel(&mut self, page: &mut Page, told: &mut Vec<Told>) {
        let Some(panel) = &self.panel else {
            return;
        };
        if panel.paths != self.about() {
            told.push(self.renew_panel());
            self.redraw_panel(page);
        }
    }

    /// Have it be about what is selected now. That has to be measured then.
    pub(crate) fn renew_panel(&mut self) -> Told {
        let paths = self.about();
        let stop = Arc::new(AtomicBool::new(false));
        self.panel = Some(Panel {
            measured: None,
            stop: stop.clone(),
            paths: paths.clone(),
        });
        Told::Measure(paths, stop)
    }

    pub(crate) fn redraw_panel(&self, page: &mut Page) {
        page.remove("view", &format!("{}-info", self.prefix));
        page.patch_with("view", &format!("{}-mid", self.prefix), |page| {
            self.draw_panel(page);
        });
    }

    pub(crate) fn show_panel(&mut self, is_on: bool, page: &mut Page, told: &mut Vec<Told>) {
        if is_on == self.panel.is_some() {
            return;
        }
        if is_on {
            self.panel = Some(Panel::default());
            self.update_panel(page, told);
        } else {
            self.panel = None;
            page.remove("view", &format!("{}-info", self.prefix));
        }
    }

    pub fn measured(&mut self, paths: &[PathBuf], measured: Measured, page: &mut Page) {
        if let Some(panel) = &mut self.panel
            && panel.paths == paths
        {
            let facts = |measured: Option<&Measured>| size_and_count(measured, paths);
            let is_other = facts(panel.measured.as_ref()) != facts(Some(&measured));
            panel.measured = Some(measured);
            if is_other {
                let text = facts(panel.measured.as_ref());
                let id = format!("{}-info-size", self.prefix);
                page.patch("text", &id, &[val("content", text)]);
            }
        }
    }

    pub(crate) fn draw_panel(&self, page: &mut Page) {
        let Some(panel) = &self.panel else {
            return;
        };
        let id = |part: &str| format!("{}-info{part}", self.prefix);
        // With little space, it is there instead of the files.
        let place = match self.settings.is_browser && self.is_narrow() {
            true => "absolute left-0 top-0 w-full h-full bg-surface",
            false => "w-64 h-full border-s border-line-faint",
        };
        let class = format!("{place} p-3 gap-3 flex-col shrink-0 overflow-clip pb-safe-offset-3");
        page.view(&id(""), &class, |page| {
            let [path] = &panel.paths[..] else {
                let class = "w-full h-40 shrink-0 items-center justify-center";
                page.view(&id("-top"), class, |page| {
                    page.named(&id("-icon"), "fd:edit-copy", 64, "");
                });
                let text = trn!("{count} file", "{count} files", panel.paths.len());
                page.text(&id("-name"), &text, "text-sm font-semibold text-fg");
                let size = size_and_count(panel.measured.as_ref(), &panel.paths);
                return page.text(&id("-size"), &size, "text-xs text-fg-muted");
            };
            let entry = match place::is_local(path) {
                true => Entry::of(path),
                // Without a source, all that is known is what it has said before.
                false => match self.entry_of(path) {
                    Some(entry) => Some(Entry::clone(entry)),
                    None => Some(Entry::folder(path)),
                },
            };
            let Some(entry) = entry else {
                return;
            };
            page.view(&id("-top"), "w-full h-44 shrink-0", |page| {
                if !entry.is_folder {
                    return page.preview(&id("-file"), &entry, "w-full h-full", &[]);
                }
                let class = "w-full h-full items-center justify-center";
                page.view(&id("-middle"), class, |page| {
                    let names = page.icons.of(&entry);
                    page.named(&id("-icon"), &names, 96, "");
                });
            });
            let name = shorten(&crate::view::name_of(path), 60);
            page.text(
                &id("-name"),
                &name,
                "text-sm font-semibold text-fg break-words",
            );
            self.draw_facts(&entry, panel, page);
        });
    }

    fn draw_facts(&self, entry: &Entry, panel: &Panel, page: &mut Page) {
        let id = |part: &str| format!("{}-info-{part}", self.prefix);
        let info = entry.path.metadata().ok();
        let now = jiff::Zoned::now();
        let created = info.as_ref().and_then(|i| i.created().ok());
        let folder = entry.path.parent().map(short_path).unwrap_or_default();
        let leads_to = entry.path.read_link().ok().map(|p| short_path(&p));
        let size = size_and_count(panel.measured.as_ref(), std::slice::from_ref(&entry.path));
        let facts = [
            ("kind", tr!("Kind"), describe_kind(entry.kind)),
            ("size", tr!("Size"), size),
            (
                "modified",
                // Translators: When a file was changed last
                trc!("date", "Modified"),
                describe_time(entry.modified, &now),
            ),
            (
                "created",
                trc!("date", "Created"),
                describe_time(created, &now),
            ),
            // Translators: the folder that a file is in
            ("where", tr!("Where"), folder),
            // Translators: the file that an alias leads to
            (
                "link",
                trc!("file", "Original"),
                leads_to.unwrap_or_default(),
            ),
        ];
        page.view(&id("facts"), "w-full flex-col gap-1", |page| {
            for (name, label, value) in facts.iter().filter(|(.., v)| !v.is_empty()) {
                page.view(
                    &id(&format!("{name}-row")),
                    "w-full flex-row gap-2",
                    |page| {
                        page.view(&id(&format!("{name}-side")), "w-16 shrink-0", |page| {
                            let id = id(&format!("{name}-label"));
                            page.text(&id, label, "text-xs text-fg-muted");
                        });
                        page.view(&id(&format!("{name}-box")), "flex-1 min-w-0", |page| {
                            page.text(&id(name), value, "text-xs text-fg break-words");
                        });
                    },
                );
            }
        });
        let Some(info) = info.filter(|_| self.settings.is_editable && !entry.is_folder) else {
            return;
        };
        page.view(&id("rights"), "w-full flex-col gap-2 pt-1", |page| {
            for (name, label, is_on) in system::rights(&info) {
                let label = tr_now!(label);
                let mut props = vec![val("label", label), val("checked", is_on.to_string())];
                flag_if(&mut props, "disabled", !system::may_change_rights(&info));
                page.put("checkbox", &id(name), &props);
            }
        });
    }

    /// Someone has changed what may be done with a file.
    pub(crate) fn set_right(&mut self, name: &str, is_on: bool, page: &mut Page) {
        let Some([path]) = self.panel.as_ref().map(|p| &p.paths[..]) else {
            return;
        };
        let changed = path.metadata().and_then(|info| {
            std::fs::set_permissions(path, system::with_right(&info, name, is_on))
        });
        if let Err(e) = changed {
            let error = crate::ops::describe(&e);
            let text = tr!("Can’t change this file: {error}", error);
            self.say(Some(crate::view::Status::Error(text)), page);
        }
        self.redraw_panel(page);
    }

    // -- How large icons are ----------------------------------------------------

    /// The next size in a direction. 0 is the usual one.
    pub(crate) fn resize(&mut self, by: i32) {
        let at = SIZES.iter().position(|(s, _)| *s >= self.size).unwrap_or(2) as i32;
        let to = at + by;
        let to = to.clamp(0, SIZES.len() as i32 - 1) as usize;
        self.set_size(if by == 0 { usual_size() } else { SIZES[to].0 });
    }

    // -- Folders that open while something is held over them --------------------

    /// Something is over a place that would take it. Folders open after a while.
    pub fn hover(
        &mut self,
        place: Option<&(PathBuf, String)>,
        folders: &mut Folders,
        page: &mut Page,
    ) -> Vec<Told> {
        // The rest of a list stands for the folder that is shown already.
        let place = place.filter(|(path, id)| !id.ends_with("-pane") && *path != self.path);
        // Next to the places at the side, there is nothing to open.
        let place = place.filter(|(path, _)| !path.as_os_str().is_empty());
        // Nor on a device before it is connected, which only happens if someone really wants something of it.
        let place = place.filter(|(path, _)| device_in(path).is_none());
        let Some((path, id)) = place else {
            self.hover = None;
            return Vec::new();
        };
        match &self.hover {
            Some(hover) if hover.id == *id => {
                if hover.since.elapsed() < SPRING {
                    return Vec::new();
                }
            }
            _ => {
                let since = Instant::now();
                self.hover = Some(Hover {
                    id: id.clone(),
                    since,
                });
                return Vec::new();
            }
        }
        self.hover = None;
        if self.settings.is_desktop {
            return Vec::new();
        }
        let from = self.path.clone();
        let is_place = id.contains("-place");
        let told = match self.mode {
            Mode::Tree if !is_place => {
                let mut rows = self.panes[0].rows.iter();
                let row = rows.position(|r| self.leads_to(&r.entry).as_ref() == Some(path));
                if let Some(row) = row {
                    self.toggle(0, row, Some(true), folders, page);
                }
                return Vec::new();
            }
            _ => self.change("", folders, page, |v| v.navigate(path.clone())),
        };
        self.came_from.get_or_insert(from);
        told
    }

    /// What was dragged has gone somewhere else, or nowhere. Everything is as it was before.
    pub fn unhover(&mut self, is_back: bool, folders: &mut Folders, page: &mut Page) -> Vec<Told> {
        self.hover = None;
        match self.came_from.take().filter(|_| is_back) {
            Some(path) => self.change("", folders, page, |v| v.navigate(path)),
            None => Vec::new(),
        }
    }

    // -- Places -----------------------------------------------------------------

    /// The menu for one of the places, or for the sidebar itself
    pub(crate) fn place_menu(&mut self, index: Option<usize>, props: &[Prop], seat: &str) -> Told {
        let place = [("x", "client-x"), ("y", "client-y")];
        let place = place.map(|(n, from)| val(n, get(props, from).unwrap_or("0")));
        let act = Act::PlaceMenu(place.into(), index);
        Told::Act(act, seat.to_owned())
    }

    /// With `can_restore`, some folders are missing that are there at first.
    pub fn draw_place_menu(
        &self,
        at: &[Prop],
        index: Option<usize>,
        can_restore: bool,
        page: &mut Page,
    ) {
        let id = |name: &str| format!("{}-do-{name}", self.prefix);
        let place = index.and_then(|i| Some((i, self.places.get(i)?)));
        let place = place.filter(|(_, p)| p.about != About::Heading);
        page.put_with("popup", &format!("{}-menu", self.prefix), at, |page| {
            if let Some((index, place)) = place {
                let mut open = vec![val("label", tr!("Open"))];
                flag_if(&mut open, "disabled", !place.opens());
                page.put("menu-item", &id(&format!("at{index}")), &open);
                if matches!(place.about, About::Device { .. }) {
                    for (what, is_possible) in page.icons.devices.uses(&place.path) {
                        if what.name == "settings" {
                            page.put("menu-item", &id("line"), &[val("type", "separator")]);
                        }
                        let mut props = vec![val("label", tr_now!(what.label))];
                        flag_if(&mut props, "disabled", !is_possible);
                        page.put(
                            "menu-item",
                            &id(&format!("use-{}-{index}", what.name)),
                            &props,
                        );
                    }
                    return;
                }
                let mut props = vec![val("label", tr!("Remove from Sidebar"))];
                flag_if(&mut props, "disabled", !place.can_go);
                page.put("menu-item", &id(&format!("unfavor{index}")), &props);
                page.put("menu-item", &id("line"), &[val("type", "separator")]);
            }
            let mut props = vec![val("label", tr!("Restore Default Folders"))];
            flag_if(&mut props, "disabled", !can_restore);
            page.put("menu-item", &id("restore-places"), &props);
        });
    }

    /// Those that sources want to have at the side, and linked devices
    fn others_at_side(&self, sources: &Sources, devices: &Devices) -> Vec<Place> {
        let mounts = sources.at_side().into_iter();
        let mounts = mounts.filter(|_| !self.settings.only_local);
        let mounts = mounts.filter(|m| self.settings.allows(&m.place));
        let mounts = mounts.filter(|m| !devices.has(&m.place));
        let mounts = mounts.map(|mount| Place {
            label: mount.name,
            path: mount.place,
            kind: match mount.icon.is_empty() {
                true => byo_kit::types::folder_for("remote"),
                false => mount.icon,
            },
            can_go: false,
            about: About::Folder,
        });
        // An app on another computer sees nothing of the devices of this one.
        let devices = match self.settings.only_local || self.settings.within.is_some() {
            true => Vec::new(),
            false => devices.at_side(),
        };
        // They are places like the other ones that aren't on this computer. Without any, nothing is different from before.
        let heading = (!devices.is_empty()).then(|| Place::heading(tr!("Locations")));
        heading.into_iter().chain(mounts).chain(devices).collect()
    }

    pub fn add_places(&mut self, sources: &Sources, devices: &Devices) {
        let others = self.others_at_side(sources, devices);
        self.places.extend(others);
    }

    /// Sources or devices have changed.
    pub fn update_places(&mut self, page: &mut Page) {
        let new = self.others_at_side(&page.icons.sources, &page.icons.devices);
        if !self.places.iter().filter(|p| p.is_elsewhere()).eq(&new) {
            self.renew_places(page);
        }
    }

    /// There are others now.
    pub fn renew_places(&mut self, page: &mut Page) {
        self.places = self.settings.own_places();
        self.add_places(&page.icons.sources, &page.icons.devices);
        if self.settings.is_browser {
            page.remove("view", &format!("{}-places", self.prefix));
            let nav = format!("{}-nav", self.prefix);
            page.patch_with("navigation-view", &nav, |page| {
                page.slot("sidebar", |page| self.draw_places(page));
            });
        }
    }

    /// What people have changed about how files are shown, for those who want to keep that
    pub fn options(&self) -> Vec<Prop> {
        let columns: Vec<&str> = self.shown.iter().map(|s| s.name()).collect();
        let mut props = vec![
            val("view", self.mode.name()),
            val("sort", self.sort.0.name()),
            val("descending", self.sort.1.to_string()),
            val("columns", columns.join(" ")),
            val("widths", self.widths.clone()),
            val("icon-size", self.size.to_string()),
            val("info", self.panel.is_some().to_string()),
            val("stacks", self.grouping.name()),
        ];
        props.retain(
            |p| !matches!(p, Prop::Value { key, value } if key == "widths" && value.is_empty()),
        );
        props
    }

    pub(crate) fn note_items(&self, name: &str, page: &mut Page) {
        let id = |name: String| format!("{}-do-{name}", self.prefix);
        let item = |page: &mut Page, id: String, label: &str, kind: &str, is_on: bool| {
            let mut props = vec![val("label", tr_now!(label)), val("type", kind)];
            props.extend(is_on.then(|| flag("checked")));
            page.put("menu-item", &id, &props);
        };
        match name {
            "size" => {
                for (size, label) in SIZES {
                    let is_on = size == self.size;
                    item(page, id(format!("size{size}")), label, "radio", is_on);
                }
            }
            "stacks" => {
                let has_book = self.desk.is_some();
                for (grouping, name, label) in GROUPINGS {
                    let is_on = grouping == self.grouping;
                    let rows = self.panes.iter().flat_map(|p| &p.rows);
                    let files = rows.flat_map(|r| match &r.stack {
                        Some(stack) => &stack.files[..],
                        None => std::slice::from_ref(&r.entry),
                    });
                    // What nobody knows about any file is of no use.
                    let is_known = grouping.is_known(files.map(|f| &**f), has_book);
                    if is_on || is_known {
                        item(page, id(format!("stack-{name}")), label, "radio", is_on);
                    }
                }
            }
            _ => {
                for (sort, label) in crate::edit::SORTS.into_iter().skip(1) {
                    let is_on = self.shown.contains(&sort);
                    item(
                        page,
                        id(format!("column-{}", sort.name())),
                        label,
                        "checkbox",
                        is_on,
                    );
                }
            }
        }
    }
}

fn size_and_count(measured: Option<&Measured>, paths: &[PathBuf]) -> String {
    let Some(measured) = measured else {
        return "…".to_owned();
    };
    let size = formats::bytes(measured.size);
    let files = measured.files;
    match paths {
        [path] if !path.is_dir() && files <= 1 => size,
        _ if measured.is_done => trn!("{size}, {count} file", "{size}, {count} files", files, size),
        // Translators: more files are still being counted
        _ => trn!(
            "{size}, {count} file…",
            "{size}, {count} files…",
            files,
            size
        ),
    }
}

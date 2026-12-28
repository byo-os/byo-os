//! What the window looks like.

use std::path::Path;

use byo::Prop;
use byo_kit::alert::Alert;
use byo_kit::form;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, cut, flag_if};
use byo_kit::split::{self, Panes};
use byo_kit::titles;

use super::{APP, App, Ask, Kind, Row, Running, Sheet};
use crate::guard::What;
use crate::model::{Disk, Format, Health, Lock, Part as Piece, Place, Scheme, Volume, label_of};
use crate::plan::Plan;
use crate::words;
use crate::work::Trouble;

/// Narrower windows have either the list or one disk.
pub const NARROW: f64 = 660.0;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub static MENUS: [(&str, &[Item]); 3] = [
    (
        "File",
        &[
            ("open-image", "Open Disk Image…", "Ctrl+O"),
            ("save-image", "New Image From Selection…", "Ctrl+N"),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "Disk",
        &[
            ("mount", "Mount", "Ctrl+M"),
            ("unlock", "Unlock…", ""),
            ("eject", "Eject", "Ctrl+E"),
            LINE,
            ("check", "First Aid", ""),
            ("rename", "Rename…", ""),
            LINE,
            ("partition", "Partition", ""),
            ("erase", "Erase…", "Ctrl+Shift+E"),
            ("restore", "Restore From Image…", ""),
        ],
    ),
    (
        "View",
        &[
            ("refresh", "Refresh", "Ctrl+R"),
            LINE,
            ("toolbar", "Customize Toolbar…", ""),
        ],
    ),
];

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Disk Utility"),
        val("app-id", APP),
        val("width", "900"),
        val("height", "600"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "360"),
        val("min-height", "380"),
    ];
    let class =
        "relative w-full h-full flex-row skin-window-content rounded-concentric overflow-clip";
    let body = [
        val("class", class),
        val("events", "keydown,resize"),
        flag("focusable"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let side = |page: &mut Page| {
                split::phone_bar(page, "w", "Disk Utility");
                page.view("side-space", "w-full desktop:h-safe-top shrink-0", |_| ());
                let around = [
                    val("class", "w-full flex-1 min-h-0 flex-col"),
                    val("events", "pointerdown"),
                ];
                page.put_with("view", "list-box", &around, |page| {
                    let list = [val("count", "0"), val("class", "w-full flex-1 min-h-0")];
                    page.put("source-list", "list", &list);
                });
            };
            split::split(page, APP, 240, side, |page| {
                page.view("right", "w-full flex-1 min-h-0 flex-col", |page| {
                    let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0";
                    let bar = [val("name", APP), val("window", "w"), val("class", class)];
                    page.put("toolbar", "bar-top", &bar);
                    let class = "flex-col gap-4 px-6 pt-1 pb-safe-or-6";
                    page.scroll("stage", "w-full flex-1 min-h-0", class, |_| ());
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

/// Only if they are others now
fn patch(app: &mut App, kind: &str, id: &'static str, props: Vec<Prop>, page: &mut Page) {
    if app.drawn.fixed.get(id) != Some(&props) {
        page.patch(kind, id, &props);
        app.drawn.fixed.insert(id, props);
    }
}

pub fn all(app: &mut App, page: &mut Page) {
    let is_narrow = app.is_narrow();
    // Without disks, the page says why there are none.
    let has_page = app.is_looking || app.is_empty();
    let panes = Panes::of(!is_narrow || !has_page, !is_narrow || has_page);
    split::show(page, panes);
    let path = app.volume().and_then(|v| v.mounts.first());
    let path = titles::path(path.map(Path::new));
    patch(app, "app-window", "w", vec![path], page);
    side(app, page);
    // While it slides away, it stays as it was.
    if panes != Panes::Sidebar {
        let parts = split::with_toggle(bar(app), panes);
        app.drawn.bar.update_in("toolbar", "bar-top", parts, page);
        let parts = stage(app);
        app.drawn.stage.update("stage", parts, page);
    }
    if let Some(sheet) = &app.sheet {
        let parts = fields(app, sheet);
        app.drawn.sheet.update("sheet-body", parts, page);
    }
    let parts = menus(app);
    app.drawn.menus.update_in("menu", "bar", parts, page);
}

fn icon_of(disk: &Disk) -> &'static str {
    match disk.place {
        Place::Internal => "sf:internaldrive fd:drive-harddisk",
        Place::External => "sf:externaldrive fd:drive-removable-media",
        Place::Image => "sf:opticaldiscdrive fd:media-optical",
        Place::Virtual => "sf:square.stack.3d.up fd:drive-multidisk",
    }
}

const VOLUME: &str = "sf:cylinder fd:drive-harddisk";

/// Names can have anything in them.
fn name(text: &str) -> String {
    let shown = |c: char| if c.is_control() { '\u{fffd}' } else { c };
    cut(&text.chars().map(shown).collect::<String>(), 120)
}

fn text(id: &str, text: &str, class: &str) -> Part {
    Part::new("text", id, |id, page| page.text(id, text, class))
}

// -- The sidebar ---------------------------------------------------------------

fn side(app: &mut App, page: &mut Page) {
    let rows = app.rows();
    let at = rows.iter().position(|r| app.is_chosen(r));
    let props = vec![
        val("count", rows.len().to_string()),
        val("selected", at.map_or(String::new(), |i| i.to_string())),
    ];
    let items = rows.iter().enumerate().map(|(i, row)| {
        let mut props = vec![val("index", i.to_string())];
        match row {
            Row::Heading(place) => {
                props.push(val("label", place.label()));
                props.push(flag("heading"));
            }
            Row::Disk(disk) => {
                props.push(val("label", name(disk.title())));
                props.push(val("icon", icon_of(disk)));
                if disk.can_eject && !disk.is_system {
                    props.push(val("action", "Eject"));
                    props.push(val("action-icon", "sf:eject fd:media-eject"));
                }
            }
            Row::Volume(_, volume) => {
                let level = if volume.container.is_some() { "2" } else { "1" };
                props.push(val("label", name(volume.title())));
                props.push(val("icon", VOLUME));
                props.push(val("level", level));
            }
        }
        Part::new("source-item", format!("side-{i}"), |id, page| {
            page.put("source-item", id, &props);
        })
    });
    let items = items.collect();
    patch(app, "source-list", "list", props, page);
    app.drawn
        .items
        .update_in("source-list", "list", items, page);
}

// -- The toolbar and menus -----------------------------------------------------

fn bar(app: &App) -> Vec<Part> {
    let button = |name: &str, icon: &str, label: &str| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", !app.can_act(name));
        flag_if(
            &mut props,
            "selected",
            name == "partition" && app.plan.is_some(),
        );
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let mut all = Vec::new();
    if app.is_narrow() && !app.is_empty() {
        all.push(button("back", "sf:chevron.left fd:go-previous", "Back"));
    }
    // The first one is where it is, the others show parts of it or the same again.
    let volume = app.volume().filter(|_| app.trouble.is_none());
    let path = volume.and_then(|v| v.mounts.first()).map(Path::new);
    let title = volume.map_or(String::new(), |v| name(v.title()));
    all.push(titles::item("w", path, &title, ""));
    let locked = app.volume().is_some_and(|v| v.lock == Lock::Locked);
    all.push(match (locked, app.is_mounted()) {
        (true, _) => button("unlock", "sf:lock.open fd:changes-allow", "Unlock"),
        (_, true) => button("mount", "sf:eject fd:media-eject", "Unmount"),
        _ => button("mount", "sf:arrow.down.to.line fd:media-mount", "Mount"),
    });
    all.push(button(
        "check",
        "sf:stethoscope fd:tools-check-spelling",
        "First Aid",
    ));
    all.push(button("partition", "sf:chart.pie fd:gparted", "Partition"));
    all.push(button("erase", "sf:eraser fd:edit-clear-all", "Erase"));
    all.push(button(
        "restore",
        "sf:arrow.counterclockwise fd:document-revert",
        "Restore",
    ));
    all
}

fn menus(app: &App) -> Vec<Part> {
    let label = |name: &str, usual: &'static str| match name {
        "mount" if app.is_mounted() => "Unmount",
        _ => usual,
    };
    let menus = MENUS.iter().map(|(title, items)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with("menu-item", id, &[val("label", *title)], |page| {
                for (i, (name, usual, keys)) in items.iter().enumerate() {
                    if *name == "-" {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("line-{title}-{i}"), &line);
                        continue;
                    }
                    let mut props = vec![val("label", label(name, usual))];
                    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                    flag_if(&mut props, "disabled", !app.can_act(name));
                    page.put("menu-item", &format!("menu-{name}"), &props);
                }
            });
        })
    });
    menus.collect()
}

// -- What is next to the sidebar -----------------------------------------------

fn stage(app: &App) -> Vec<Part> {
    let mut all: Vec<_> = banner(app).into_iter().collect();
    let Some(disk) = app.disk().filter(|_| app.trouble.is_none()) else {
        all.push(nothing(app));
        return all;
    };
    all.extend(app.working_on(&disk.id).map(|(id, r)| progress(id, r)));
    if let Some(plan) = &app.plan {
        all.push(head(disk, None));
        all.extend(planning(plan, app.part));
        return all;
    }
    let volume = app.volume();
    all.push(head(disk, volume));
    if disk.health == Health::Failing {
        let note = "This disk is failing. Copy your files to another disk, then replace this disk.";
        all.push(text("failing", note, "text-sm text-danger w-full shrink-0"));
    }
    match volume {
        Some(volume) => {
            all.extend(fullness(volume));
            all.push(facts(&about_volume(disk, volume)));
        }
        None => {
            all.extend(shares(disk, None));
            all.push(facts(&about_disk(disk)));
        }
    }
    all
}

/// What went wrong last, or went well, until someone has read it
fn banner(app: &App) -> Option<Part> {
    let (what, icon) = match (&*app.problem, &*app.note) {
        ("", "") => return None,
        ("", note) => (note, "sf:checkmark.circle fd:emblem-default"),
        (problem, _) => (problem, "sf:exclamationmark.triangle fd:dialog-warning"),
    };
    Some(Part::new("view", "banner", |id, page| {
        let class = "w-full shrink-0 flex-row items-center gap-2 px-3 py-2 rounded-card bg-raised border border-line";
        page.view(id, class, |page| {
            let icon = [
                val("name", icon),
                val("size", "18"),
                val("class", "shrink-0"),
            ];
            page.put("icon", "banner-icon", &icon);
            let what: String = what
                .chars()
                .map(|c| if c == '\n' { ' ' } else { c })
                .collect();
            page.text(
                "banner-text",
                &cut(&what, 600),
                "flex-1 min-w-0 text-sm text-fg",
            );
            let props = [val("label", "OK"), val("size", "sm")];
            page.put("button", "do-hide-banner", &props);
        });
    }))
}

fn nothing(app: &App) -> Part {
    let (title, note) = match &app.trouble {
        Some(Trouble::Failed(why)) => ("The disks couldn’t be read", cut(why, 400)),
        _ if !app.is_known => ("", "Loading…".to_owned()),
        _ => ("", "No Disks".to_owned()),
    };
    Part::new("view", "nothing", |id, page| {
        let class = "w-full flex-1 flex-col items-center justify-center gap-3 p-4";
        page.view(id, class, |page| {
            if app.trouble == Some(Trouble::Missing) {
                return app.installer.shown().draw("", page);
            }
            if !title.is_empty() {
                let class = "text-lg font-semibold text-fg text-center";
                page.text("nothing-title", title, class);
            }
            let class = "text-sm text-fg-muted text-center max-w-md";
            page.text("nothing-note", &note, class);
            if !title.is_empty() {
                let props = [val("label", "Try Again"), val("variant", "primary")];
                page.put("button", "do-again", &props);
            }
        });
    })
}

fn progress(id: u64, running: &Running) -> Part {
    Part::new("view", "progress", |view, page| {
        page.view(
            view,
            "w-full shrink-0 flex-row items-center gap-3",
            |page| {
                page.view("progress-box", "flex-1 min-w-0", |page| {
                    let mut props = vec![
                        val("label", &*running.title),
                        val("detail", running.status()),
                        val("class", "w-full"),
                    ];
                    if running.total > 0 {
                        // In thousandths, so that it doesn't change all the time.
                        let share = running.done as f64 / running.total as f64;
                        props.push(val("value", format!("{share:.3}")));
                    }
                    page.put("progress-bar", "progress-bar", &props);
                });
                if running.can_stop {
                    let mut props = vec![val("label", "Cancel")];
                    flag_if(&mut props, "disabled", running.is_stopping);
                    page.put("button", &format!("stop-{id}"), &props);
                }
            },
        );
    })
}

fn head(disk: &Disk, volume: Option<&Volume>) -> Part {
    let (title, icon) = match volume {
        Some(volume) => (volume.title(), VOLUME),
        None => (disk.title(), icon_of(disk)),
    };
    let mut about = Vec::new();
    match volume {
        Some(volume) => {
            about.push(words::size(volume.size));
            about.extend(format_shown(volume));
            about.push(format!("on {}", name(disk.title())));
        }
        None => {
            about.push(words::size(disk.size));
            about.extend((!disk.bus.is_empty()).then(|| disk.bus.clone()));
            about.push(disk.device.clone());
        }
    }
    let is_system = volume.map_or(disk.is_system, |v| v.is_system);
    let used_by = volume.map_or("", |v| &*v.taken);
    Part::new("view", "head", |id, page| {
        page.view(id, "w-full shrink-0 flex-row items-center gap-4", |page| {
            let icon = [
                val("name", icon),
                val("size", "48"),
                val("class", "shrink-0"),
            ];
            page.put("icon", "head-icon", &icon);
            page.view("head-text", "flex-1 min-w-0 flex-col gap-0.5", |page| {
                let class = "text-lg font-semibold text-fg truncate w-full";
                page.text("head-name", &name(title), class);
                let class = "text-sm text-fg-muted w-full";
                page.text("head-about", &about.join(" · "), class);
                let note = match (is_system, used_by) {
                    (true, _) => "In use by the system. It can’t be erased.".to_owned(),
                    (_, "") => return,
                    (_, by) => format!("In use by {by}."),
                };
                page.text("head-note", &note, "text-xs text-fg-muted w-full");
            });
        });
    })
}

fn format_shown(volume: &Volume) -> Option<String> {
    let label = match volume.lock {
        Lock::Locked => "Encrypted".to_owned(),
        Lock::Unlocked if volume.format.is_empty() => "Encrypted".to_owned(),
        Lock::Unlocked => format!("{}, encrypted", label_of(&volume.format)),
        Lock::None => label_of(&volume.format).to_owned(),
    };
    (!label.is_empty()).then_some(label)
}

/// A bar with all that is on a disk. With `chosen`, someone can choose a part of it.
fn shares(disk: &Disk, chosen: Option<Option<usize>>) -> Option<Part> {
    let parts = disk.parts();
    if parts.is_empty() {
        let note = match disk.scheme {
            Some(_) => "There is no space for partitions on this disk.",
            None => "This disk is empty or has an unknown format. Erase the disk to use it.",
        };
        return Some(text(
            "parts-note",
            note,
            "text-sm text-fg-muted w-full shrink-0",
        ));
    }
    let option = |(i, part): (usize, &Piece)| {
        // Even the smallest can be seen.
        let amount = part.size().max(disk.size / 40);
        let size = words::size(part.size());
        match part {
            Piece::Volume(volume) => {
                format!("p{i}={amount} auto {}, {size}", name(volume.title()))
            }
            Piece::Free { .. } => format!("p{i}={amount} gray Free space, {size}"),
        }
    };
    let options: Vec<_> = parts.iter().enumerate().map(option).collect();
    let mut props = vec![
        val("options", options.join("\n")),
        val("size", "lg"),
        flag("legend"),
        val("class", "w-full shrink-0"),
    ];
    if let Some(chosen) = chosen {
        props.push(flag("selectable"));
        let chosen = chosen.map_or(String::new(), |i| format!("p{i}"));
        props.push(val("value", chosen));
    }
    Some(Part::new("share-bar", "parts", |id, page| {
        page.put("share-bar", id, &props);
    }))
}

fn fullness(volume: &Volume) -> Option<Part> {
    let used = volume.used?;
    let free = volume.size.saturating_sub(used);
    let options = format!(
        "used={used} blue Used, {}\nfree={free} gray Available, {}",
        words::size(used),
        words::size(free)
    );
    let props = [
        val("options", options),
        val("size", "lg"),
        flag("legend"),
        val("class", "w-full shrink-0"),
    ];
    Some(Part::new("share-bar", "fullness", |id, page| {
        page.put("share-bar", id, &props);
    }))
}

type Fact<'a> = (&'a str, String);

fn facts(all: &[Fact]) -> Part {
    Part::new("form-group", "facts", |id, page| {
        form::card(id, "", page, |page| {
            for (i, (label, value)) in all.iter().enumerate() {
                let id = format!("fact-{i}");
                form::row(&id, label, "", page, |page| {
                    let class = "text-sm text-fg-muted text-right";
                    page.text(&format!("{id}-value"), &cut(value, 200), class);
                });
            }
        });
    })
}

fn about_disk(disk: &Disk) -> Vec<Fact<'_>> {
    let kind = match disk.is_solid {
        Some(true) => "Solid-state drive",
        Some(false) => "Hard disk drive",
        None => "",
    };
    let health = match disk.health {
        Health::Unknown => "Not available",
        Health::Good => "Verified",
        Health::Failing => "Failing",
    };
    let count = disk.partitions().len();
    let mut all = vec![
        ("Capacity", words::size(disk.size)),
        ("Partition map", words::scheme(disk).to_owned()),
        ("Partitions", count.to_string()),
        ("Type", kind.to_owned()),
        ("Connection", disk.bus.clone()),
        ("SMART status", health.to_owned()),
    ];
    // Images have none.
    if disk.place == Place::Image {
        all.retain(|(label, _)| *label != "SMART status");
        all.push(("File", name(&disk.image)));
    }
    let more = disk.facts.iter();
    all.extend(more.map(|(label, value)| (label.as_str(), value.clone())));
    all.push(("Device", disk.device.clone()));
    all.push(("Serial number", name(&disk.serial)));
    all.retain(|(_, value)| !value.is_empty());
    all
}

fn about_volume(disk: &Disk, volume: &Volume) -> Vec<Fact<'static>> {
    let mounts: Vec<_> = volume.mounts.iter().map(|m| name(m)).collect();
    let mount = match (volume.can_mount, mounts.is_empty()) {
        (true, true) => "Not mounted".to_owned(),
        _ => mounts.join(", "),
    };
    let size = |bytes: Option<u64>| bytes.map(words::size).unwrap_or_default();
    let free = volume.used.map(|used| volume.size.saturating_sub(used));
    let mut all = vec![
        ("Mount point", mount),
        ("Format", format_shown(volume).unwrap_or_default()),
        ("Type", volume.kind.clone()),
        ("Capacity", words::size(volume.size)),
        ("Used", size(volume.used)),
        ("Available", size(free)),
        ("Disk", name(disk.title())),
        ("Device", volume.device.clone()),
        ("UUID", volume.content_uuid.clone()),
    ];
    all.retain(|(_, value)| !value.is_empty());
    all
}

// -- Partitioning --------------------------------------------------------------

fn button(id: &str, label: &str, variant: &str, can: bool, page: &mut Page) {
    let mut props = vec![val("label", label), val("variant", variant)];
    flag_if(&mut props, "disabled", !can);
    page.put("button", id, &props);
}

fn planning(plan: &Plan, chosen: Option<usize>) -> Vec<Part> {
    let disk = plan.preview();
    let mut all: Vec<_> = shares(disk, Some(chosen)).into_iter().collect();
    let parts = disk.parts();
    match chosen.and_then(|i| parts.get(i)) {
        None => {
            let note = "Select a partition or free space to change it.";
            all.push(text(
                "part-note",
                note,
                "text-sm text-fg-muted w-full shrink-0",
            ));
        }
        Some(part) => all.push(chosen_part(plan, part)),
    }
    if !plan.changes.is_empty() {
        all.push(Part::new("form-group", "plan", |id, page| {
            let note = "Nothing is changed until you choose Apply.";
            form::card_with_note(id, "Planned changes", note, page, |page| {
                for (i, change) in plan.changes.iter().enumerate() {
                    form::plain_row(&format!("change-{i}"), page, |page| {
                        let line = format!("{}. {}", i + 1, words::planned(change));
                        page.text(&format!("change-{i}-text"), &line, "text-sm text-fg w-full");
                    });
                }
            });
        }));
    }
    let has_changes = !plan.changes.is_empty();
    all.push(Part::new("view", "plan-buttons", |id, page| {
        page.view(id, "w-full shrink-0 flex-row gap-2", |page| {
            button(
                "do-plan-undo",
                "Undo Last Change",
                "default",
                has_changes,
                page,
            );
            page.view("plan-gap", "flex-1", |_| ());
            button("do-plan-cancel", "Cancel", "default", true, page);
            button("do-plan-apply", "Apply", "primary", has_changes, page);
        });
    }));
    all
}

fn chosen_part(plan: &Plan, part: &Piece) -> Part {
    let size = words::size(part.size());
    Part::new("form-group", "part", |id, page| {
        form::card(id, "", page, |page| match part {
            Piece::Free { .. } => {
                form::row("part-free", "Free space", &size, page, |page| {
                    let can = !plan.preview().has_extended;
                    button("do-part-add", "Add Partition…", "default", can, page);
                });
            }
            Piece::Volume(volume) => {
                let sizes = plan.sizes(&volume.id);
                let deleted = plan.clone().delete(&volume.id);
                let mut note = size.clone();
                if let Some(format) = format_shown(volume) {
                    note = format!("{note}, {format}");
                }
                // Why not is only interesting if nothing else can be seen.
                if let Err(why) = deleted.as_ref().and(sizes.as_ref()) {
                    note = format!("{note}. {why}");
                }
                form::row("part-volume", &name(volume.title()), &note, page, |page| {
                    page.view("part-buttons", "flex-row gap-2", |page| {
                        button("do-part-resize", "Resize…", "default", sizes.is_ok(), page);
                        button("do-part-delete", "Delete", "default", deleted.is_ok(), page);
                    });
                });
            }
        });
    })
}

// -- Sheets and questions ------------------------------------------------------

pub fn sheet(kind: &Kind, page: &mut Page) {
    let (title, height) = match kind {
        Kind::Erase { volume: None, .. } => ("Erase Disk", "300"),
        Kind::Erase { .. } => ("Erase Volume", "260"),
        Kind::Add { .. } => ("Add Partition", "290"),
    };
    let window = [
        val("title", title),
        val("app-id", APP),
        val("parent", "w"),
        flag("sheet"),
        flag("modal"),
        val("width", "460"),
        val("height", height),
    ];
    let class = byo_kit::page::SHEET;
    let body = [
        val("class", class),
        val("events", "keydown"),
        flag("focusable"),
    ];
    page.put_with("app-window", "sheet", &window, |page| {
        page.put("view", "sheet-body", &body);
    });
}

/// Which file systems someone can choose
pub fn formats(app: &App, kind: &Kind, scheme: Scheme) -> Vec<&'static Format> {
    let is_inside = match kind {
        Kind::Erase { disk, volume } => volume
            .as_ref()
            .and_then(|v| disk.volume(v))
            .is_some_and(|v| v.container.is_some()),
        Kind::Add { .. } => false,
    };
    let fits = |f: &&'static Format| {
        (scheme == Scheme::Gpt || f.is_for_mbr) && (!is_inside || f.name == "apfs")
    };
    app.can.formats.iter().copied().filter(fits).collect()
}

fn fields(app: &App, sheet: &Sheet) -> Vec<Part> {
    let title = match &sheet.kind {
        Kind::Erase { disk, volume } => {
            let volume = volume.as_ref().and_then(|v| disk.volume(v));
            format!(
                "Erase “{}”",
                name(volume.map_or(disk.title(), Volume::title))
            )
        }
        Kind::Add { .. } => "Add Partition".to_owned(),
    };
    let field = |id: &str, value: &str, placeholder: &str, page: &mut Page| {
        let props = [
            val("value", value),
            val("placeholder", placeholder),
            val("spelling", "off"),
            val("events", "input"),
            val("class", "w-56"),
        ];
        page.put("text-field", id, &props);
    };
    let mut all = vec![text("sheet-title", &title, byo_kit::page::SHEET_TITLE)];
    let formats = formats(app, &sheet.kind, sheet.scheme);
    all.push(Part::new("form-group", "sheet-form", |id, page| {
        form::card(id, "", page, |page| {
            form::row("sheet-name", "Name", "", page, |page| {
                field("sheet-name", &sheet.drawn_name, "Untitled", page);
            });
            form::row("sheet-format", "Format", "", page, |page| {
                let options = formats.iter().map(|f| format!("{}={}", f.name, f.label));
                let options = options.collect::<Vec<_>>().join("\n");
                form::select_as_wide("sheet-format", &options, sheet.format.name, "w-56", page);
            });
            match &sheet.kind {
                Kind::Erase { volume: None, .. } => {
                    form::row("sheet-scheme", "Partition map", "", page, |page| {
                        let options = Scheme::ALL.map(|s| format!("{}={}", s.name(), s.label()));
                        let options = options.join("\n");
                        let now = sheet.scheme.name();
                        form::select_as_wide("sheet-scheme", &options, now, "w-56", page);
                    });
                }
                Kind::Add { most, .. } => {
                    let note = format!("Up to {}", words::size(*most));
                    form::row("sheet-size", "Size", &note, page, |page| {
                        field("sheet-size", &sheet.drawn_size, "20 GB", page);
                    });
                }
                Kind::Erase { .. } => {}
            }
        });
    }));
    let class = "text-xs text-danger w-full flex-1";
    all.push(text("sheet-problem", &sheet.problem, class));
    // Another question comes after this one.
    let yes = match &sheet.kind {
        Kind::Erase { .. } => "Continue",
        Kind::Add { .. } => "Add",
    };
    all.push(Part::new("view", "sheet-buttons", |id, page| {
        page.view(
            id,
            "w-full shrink-0 flex-row justify-end gap-buttons",
            |page| {
                button("sheet-cancel", "Cancel", "default", true, page);
                button("sheet-yes", yes, "primary", true, page);
            },
        );
    }));
    all
}

/// Ask something. `problem` is what was wrong with the last answer.
pub fn ask(ask: &Ask, problem: &str, page: &mut Page) {
    let with_problem = |text: &str| match problem {
        "" => text.to_owned(),
        problem => format!("{problem} {text}").trim().to_owned(),
    };
    let alert = match ask {
        Ask::Confirm(op) => {
            let Some((title, text, button)) = words::question(op) else {
                return;
            };
            let alert = Alert::new(&title).text(&text);
            // Only looking harms nothing.
            match op.act.what() {
                What::Check => alert.button("yes", button),
                _ => alert.danger("yes", button).with("only-people", "true"),
            }
        }
        Ask::Unlock(volume) => Alert::new(&format!("Unlock “{}”", name(volume.title())))
            .text(&with_problem("Enter the password of this volume."))
            .field("", "Password")
            .with("purpose", "password")
            .button("yes", "Unlock"),
        Ask::Rename(volume) => Alert::new(&format!("Rename “{}”", name(volume.title())))
            .text(&with_problem(""))
            .field(&volume.name, "Name")
            .button("yes", "Rename"),
        Ask::Resize {
            title,
            size,
            least,
            most,
            ..
        } => {
            let (least, most) = (words::size(*least), words::size(*most));
            let range = format!("Enter a size from {least} to {most}.");
            Alert::new(&format!("Resize “{}”", name(title)))
                .text(&with_problem(&range))
                .field(&words::size(*size), "20 GB")
                .button("yes", "Resize")
        }
    };
    alert
        .cancel()
        .with("app-id", APP)
        .parent("w")
        .put("ask", page);
}

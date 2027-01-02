//! What the window looks like.

use std::path::Path;

use byo::Prop;
use byo_kit::alert::Alert;
use byo_kit::dialog::{Actions, Dialog};
use byo_kit::empty::{Empty, MIDDLE};
use byo_kit::form;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, cut, flag_if};
use byo_kit::split::{self, Panes, Route};
use byo_kit::titles;
use byo_kit::{formats, help};
use byo_kit::{tr, tr_later, trc, trc_later};

use super::{APP, App, Ask, Kind, Row, Running, Sheet};
use crate::guard::What;
use crate::model::{
    Disk, Format, Health, Lock, Part as Piece, Place, Scheme, Taken, Volume, label_of,
};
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
        trc_later!("menu", "File"),
        &[
            ("open-image", tr_later!("Open Disk Image…"), "Ctrl+O"),
            (
                "save-image",
                tr_later!("New Image From Selection…"),
                "Ctrl+N",
            ),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Disk"),
        &[
            // Translators: The verb: makes what is on a disk available
            ("mount", tr_later!("Mount"), "Ctrl+M"),
            ("unlock", tr_later!("Unlock…"), ""),
            ("eject", tr_later!("Eject"), "Ctrl+E"),
            LINE,
            // Translators: Checks and repairs a disk, as in Disk Utility of macOS
            ("check", tr_later!("First Aid"), ""),
            ("rename", tr_later!("Rename…"), ""),
            LINE,
            // Translators: The verb: divides a disk into partitions
            ("partition", tr_later!("Partition"), ""),
            ("erase", tr_later!("Erase…"), "Ctrl+Shift+E"),
            ("restore", tr_later!("Restore From Image…"), ""),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("refresh", tr_later!("Refresh"), "Ctrl+R"),
            LINE,
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
        ],
    ),
];

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr!("Disk Utility")),
        val("app-id", APP),
        val("width", "900"),
        val("height", "600"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "360"),
        val("min-height", "380"),
    ];
    let body = byo_kit::page::window("row", "keydown,resize");
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let side = |page: &mut Page| {
                split::phone_bar(page, "w", tr!("Disk Utility"));
                page.view("side-space", split::ABOVE_ALL, |_| ());
                let around = [
                    val("class", "w-full flex-1 min-h-0 flex-col"),
                    val("events", "pointerdown"),
                ];
                page.put_with("view", "list-box", &around, |page| {
                    let list = [val("count", "0"), val("class", "w-full flex-1 min-h-0")];
                    page.put("source-list", "list", &list);
                });
            };
            split::split_at(page, APP, 240, Route::At("/"), side, |page| {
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
    split::go(page, &app.route());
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
                    props.push(val("action", tr!("Eject")));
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
        all.push(button(
            "back",
            "sf:chevron.left fd:go-previous",
            tr!("Back"),
        ));
    }
    // The first one is where it is, the others show parts of it or the same again.
    let volume = app.volume().filter(|_| app.trouble.is_none());
    let path = volume.and_then(|v| v.mounts.first()).map(Path::new);
    let title = volume.map_or(String::new(), |v| name(v.title()));
    all.push(titles::item("w", path, &title, ""));
    let locked = app.volume().is_some_and(|v| v.lock == Lock::Locked);
    all.push(match (locked, app.is_mounted()) {
        (true, _) => button("unlock", "sf:lock.open fd:changes-allow", tr!("Unlock")),
        (_, true) => button("mount", "sf:eject fd:media-eject", tr!("Unmount")),
        _ => button(
            "mount",
            "sf:arrow.down.to.line fd:media-mount",
            // Translators: The verb: makes what is on a disk available
            tr!("Mount"),
        ),
    });
    all.push(button(
        "check",
        "sf:stethoscope fd:tools-check-spelling",
        // Translators: Checks and repairs a disk, as in Disk Utility of macOS
        tr!("First Aid"),
    ));
    all.push(button(
        "partition",
        "sf:chart.pie fd:gparted",
        // Translators: The verb: divides a disk into partitions
        tr!("Partition"),
    ));
    all.push(button("erase", "sf:eraser fd:edit-clear-all", tr!("Erase")));
    all.push(button(
        "restore",
        "sf:arrow.counterclockwise fd:document-revert",
        // Translators: Writes a disk image to a disk, which replaces everything on it
        tr!("Restore"),
    ));
    all
}

fn menus(app: &App) -> Vec<Part> {
    let label = |name: &str, usual: &'static str| match name {
        "mount" if app.is_mounted() => tr!("Unmount"),
        _ => usual,
    };
    byo_kit::menus::draw(byo_kit::here!(), &MENUS, |item| {
        let name = item.name;
        item.label = label(name, item.label);
        item.disable(!app.can_act(name));
    })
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
        all.extend(planning(plan, app.part, app.opener.is_some()));
        return all;
    }
    let volume = app.volume();
    all.push(head(disk, volume));
    if disk.health == Health::Failing {
        let note =
            tr!("This disk is failing. Copy your files to another disk, then replace this disk.");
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
    let empty = match &app.trouble {
        Some(Trouble::Missing) => {
            return Part::new("view", "nothing", |id, page| {
                page.view(id, MIDDLE, |page| app.installer.shown().draw("", page));
            });
        }
        Some(Trouble::Failed(why)) => Empty::new(tr!("The disks couldn’t be read"))
            .note(cut(why, 400))
            .button("do-again", tr!("Try Again"), "primary"),
        _ if !app.is_known => Empty::busy(tr!("Loading…")),
        _ => Empty::new(tr!("No Disks")),
    };
    empty.part("nothing")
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
                    let mut props = vec![val("label", tr!("Cancel"))];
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
            about.push(formats::bytes(volume.size));
            about.extend(format_shown(volume));
            about.push(
                // Translators: which disk a volume is on
                tr!("on {disk}", disk = name(disk.title())),
            );
        }
        None => {
            about.push(formats::bytes(disk.size));
            about.extend((!disk.bus.is_empty()).then(|| disk.bus.clone()));
            about.push(disk.device.clone());
        }
    }
    let is_system = volume.map_or(disk.is_system, |v| v.is_system);
    let taken = volume.map_or(Taken::No, |v| v.taken);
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
                let note = match (is_system, taken) {
                    (true, _) => tr!("In use by the system. It can’t be erased.").to_owned(),
                    (_, Taken::No) => return,
                    (_, taken) => tr!(
                        "In use by {by, select, swap {the system as swap space} pool {a ZFS pool} group {a volume group} raid {a RAID} btrfs {a Btrfs file system on several disks} other {another device}}.",
                        by = taken.key()
                    ),
                };
                page.text("head-note", &note, "text-xs text-fg-muted w-full");
            });
        });
    })
}

fn format_shown(volume: &Volume) -> Option<String> {
    let label = match volume.lock {
        Lock::Locked => tr!("Encrypted").to_owned(),
        Lock::Unlocked if volume.format.is_empty() => tr!("Encrypted").to_owned(),
        Lock::Unlocked => tr!("{format}, encrypted", format = label_of(&volume.format)),
        Lock::None => label_of(&volume.format).to_owned(),
    };
    (!label.is_empty()).then_some(label)
}

/// A bar with all that is on a disk. With `chosen`, someone can choose a part of it.
fn shares(disk: &Disk, chosen: Option<Option<usize>>) -> Option<Part> {
    let parts = disk.parts();
    if parts.is_empty() {
        let note = match disk.scheme {
            Some(_) => tr!("There is no space for partitions on this disk."),
            None => tr!("This disk is empty or has an unknown format. Erase the disk to use it."),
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
        let size = formats::bytes(part.size());
        match part {
            Piece::Volume(volume) => {
                format!("p{i}={amount} auto {}, {size}", name(volume.title()))
            }
            Piece::Free { .. } => format!("p{i}={amount} gray {}, {size}", tr!("Free space")),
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
        "used={used} blue {}, {}\nfree={free} gray {}, {}",
        // Translators: Space on a disk that isn’t free
        tr!("Used"),
        formats::bytes(used),
        tr!("Available"),
        formats::bytes(free)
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
                    let class = "text-sm text-fg-muted text-end";
                    page.text(&format!("{id}-value"), &cut(value, 200), class);
                });
            }
        });
    })
}

fn about_disk(disk: &Disk) -> Vec<Fact<'_>> {
    let kind = match disk.is_solid {
        Some(true) => tr!("Solid-state drive"),
        Some(false) => tr!("Hard disk drive"),
        None => "",
    };
    let health = match disk.health {
        Health::Unknown => tr!("Not available"),
        // Translators: The disk says that it is in good health
        Health::Good => trc!("disk", "Verified"),
        // Translators: The state of a disk that will soon stop working
        Health::Failing => tr!("Failing"),
    };
    let count = disk.partitions().len();
    let mut all = vec![
        (tr!("Capacity"), formats::bytes(disk.size)),
        (tr!("Partition map"), words::scheme(disk).to_owned()),
        (tr!("Partitions"), count.to_string()),
        // Translators: The kind of disk; not the verb
        (tr!("Type"), kind.to_owned()),
        (tr!("Connection"), disk.bus.clone()),
    ];
    all.push(match disk.place {
        Place::Image => (tr!("File"), name(&disk.image)),
        _ => (tr!("SMART status"), health.to_owned()),
    });
    let more = disk.facts.iter();
    all.extend(more.map(|(label, value)| (label.as_str(), value.clone())));
    all.push((tr!("Device"), disk.device.clone()));
    all.push((tr!("Serial number"), name(&disk.serial)));
    all.retain(|(_, value)| !value.is_empty());
    all
}

fn about_volume(disk: &Disk, volume: &Volume) -> Vec<Fact<'static>> {
    let mounts: Vec<_> = volume.mounts.iter().map(|m| name(m)).collect();
    let mount = match (volume.can_mount, mounts.is_empty()) {
        (true, true) => tr!("Not mounted").to_owned(),
        _ => mounts.join(", "),
    };
    let size = |bytes: Option<u64>| bytes.map(formats::bytes).unwrap_or_default();
    let free = volume.used.map(|used| volume.size.saturating_sub(used));
    let mut all = vec![
        (tr!("Mount point"), mount),
        (
            trc!("file system", "Format"),
            format_shown(volume).unwrap_or_default(),
        ),
        (tr!("Type"), volume.kind.clone()),
        (tr!("Capacity"), formats::bytes(volume.size)),
        (tr!("Used"), size(volume.used)),
        (tr!("Available"), size(free)),
        (tr!("Disk"), name(disk.title())),
        (tr!("Device"), volume.device.clone()),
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

fn planning(plan: &Plan, chosen: Option<usize>, has_help: bool) -> Vec<Part> {
    let disk = plan.preview();
    let mut all: Vec<_> = shares(disk, Some(chosen)).into_iter().collect();
    let parts = disk.parts();
    match chosen.and_then(|i| parts.get(i)) {
        None => {
            let note = tr!("Select a partition or free space to change it.");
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
            let note = tr!("Nothing is changed until you choose Apply.");
            form::card_with_note(id, tr!("Planned changes"), note, page, |page| {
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
        page.view(id, "w-full shrink-0 flex-row items-center gap-2", |page| {
            if has_help {
                help::button("plan-help", "help:disk-utility#change-partitions", page);
            }
            button(
                "do-plan-undo",
                tr!("Undo Last Change"),
                "default",
                has_changes,
                page,
            );
            page.view("plan-gap", "flex-1", |_| ());
            button("do-plan-cancel", tr!("Cancel"), "default", true, page);
            button("do-plan-apply", tr!("Apply"), "primary", has_changes, page);
        });
    }));
    all
}

fn chosen_part(plan: &Plan, part: &Piece) -> Part {
    let size = formats::bytes(part.size());
    Part::new("form-group", "part", |id, page| {
        form::card(id, "", page, |page| match part {
            Piece::Free { .. } => {
                form::row("part-free", tr!("Free space"), &size, page, |page| {
                    let can = !plan.preview().has_extended;
                    button("do-part-add", tr!("Add Partition…"), "default", can, page);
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
                        button(
                            "do-part-resize",
                            tr!("Resize…"),
                            "default",
                            sizes.is_ok(),
                            page,
                        );
                        button(
                            "do-part-delete",
                            tr!("Delete"),
                            "default",
                            deleted.is_ok(),
                            page,
                        );
                    });
                });
            }
        });
    })
}

// -- Sheets and questions ------------------------------------------------------

pub fn sheet(kind: &Kind, page: &mut Page) {
    let title = match kind {
        Kind::Erase { volume: None, .. } => tr!("Erase Disk"),
        Kind::Erase { .. } => tr!("Erase Volume"),
        Kind::Add { .. } => tr!("Add Partition"),
    };
    byo_kit::page::Sheet::new(APP, title, 460).window(page, |_| ());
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
            tr!(
                "Erase “{name}”",
                name = name(volume.map_or(disk.title(), Volume::title))
            )
        }
        Kind::Add { .. } => tr!("Add Partition").to_owned(),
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
    let mut all = Vec::new();
    let formats = formats(app, &sheet.kind, sheet.scheme);
    all.push(Part::new("form-group", "sheet-form", |id, page| {
        form::card(id, "", page, |page| {
            form::row("sheet-name", tr!("Name"), "", page, |page| {
                // Translators: The name of a volume without one
                field(
                    "sheet-name",
                    &sheet.drawn_name,
                    trc!("disk", "Untitled"),
                    page,
                );
            });
            form::row(
                "sheet-format",
                trc!("file system", "Format"),
                "",
                page,
                |page| {
                    let options = formats.iter().map(|f| format!("{}={}", f.name, f.label));
                    let options = options.collect::<Vec<_>>().join("\n");
                    form::select_as_wide("sheet-format", &options, sheet.format.name, "w-56", page);
                },
            );
            match &sheet.kind {
                Kind::Erase { volume: None, .. } => {
                    form::row("sheet-scheme", tr!("Partition map"), "", page, |page| {
                        let options = Scheme::ALL.map(|s| format!("{}={}", s.name(), s.label()));
                        let options = options.join("\n");
                        let now = sheet.scheme.name();
                        form::select_as_wide("sheet-scheme", &options, now, "w-56", page);
                    });
                }
                Kind::Add { most, .. } => {
                    let note = tr!("Up to {size}", size = formats::bytes(*most));
                    form::row("sheet-size", tr!("Size"), &note, page, |page| {
                        field("sheet-size", &sheet.drawn_size, "20 GB", page);
                    });
                }
                Kind::Erase { .. } => {}
            }
        });
    }));
    if !sheet.problem.is_empty() {
        let class = "text-xs text-danger w-full shrink-0";
        all.push(text("sheet-problem", &sheet.problem, class));
    }
    // Another question comes after this one.
    let yes = match &sheet.kind {
        Kind::Erase { .. } => tr!("Continue"),
        Kind::Add { .. } => tr!("Add"),
    };
    let page = match &sheet.kind {
        Kind::Erase { .. } => "help:disk-utility#erase-a-usb-drive",
        Kind::Add { .. } => "help:disk-utility#change-partitions",
    };
    let actions = Actions::new()
        .when(app.opener.is_some(), |all| all.help("sheet-help", page))
        .cancel("sheet-cancel", tr!("Cancel"))
        .confirm("sheet-yes", yes);
    vec![Dialog::new("sheet-dialog", &title, actions).part(all)]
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
        Ask::Unlock(volume) => Alert::new(&tr!("Unlock “{name}”", name = name(volume.title())))
            .text(&with_problem(tr!("Enter the password of this volume.")))
            .field("", tr!("Password"))
            .with("purpose", "password")
            .button("yes", tr!("Unlock")),
        Ask::Rename(volume) => Alert::new(&tr!("Rename “{name}”", name = name(volume.title())))
            .text(&with_problem(""))
            .field(&volume.name, tr!("Name"))
            .button("yes", tr!("Rename")),
        Ask::Resize {
            title,
            size,
            least,
            most,
            ..
        } => {
            let (least, most) = (formats::bytes(*least), formats::bytes(*most));
            let range = tr!("Enter a size from {least} to {most}.", least, most);
            Alert::new(&tr!("Resize “{name}”", name = name(title)))
                .text(&with_problem(&range))
                .field(&formats::bytes(*size), "20 GB")
                .button("yes", tr!("Resize"))
        }
    };
    alert
        .cancel()
        .with("app-id", APP)
        .parent("w")
        .put("ask", page);
}

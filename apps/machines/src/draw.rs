//! What the window looks like.

use byo::Prop;
use byo_kit::alert::Alert;
use byo_kit::dialog::{Actions, Dialog};
use byo_kit::empty::{Empty, MIDDLE};
use byo_kit::out::{clean, flag, val};
use byo_kit::page::{Page, Part, flag_if, shorten};
use byo_kit::split::{self, Panes, Route};
use byo_kit::titles;
use byo_kit::{context as popup, form, help};
use byo_kit::{formats, tr, tr_later, trc, trc_later, trn};

use super::{APP, App, Ask, Draft, Entry, Kind, Phase, Sheet};
use crate::disk::{Info, Snapshot};
use crate::machine::{Arch, Machine, Port, System};
use crate::qemu::SHARE;
use crate::system::{self, Speed};

/// Narrower windows have either the list or one machine.
pub const NARROW: f64 = 700.0;

const ROW: u32 = 60;

/// For the panel that opens files
/// Filters for file dialogs: images of discs, and of disks
pub fn discs() -> String {
    format!("{}:*.iso *.img;{}:*", tr!("Disc images"), tr!("All files"))
}

pub fn disks() -> String {
    let (disks, all) = (tr!("Disk images"), tr!("All files"));
    format!("{disks}:*.qcow2 *.img *.raw *.vdi *.vhd *.vhdx *.vmdk;{all}:*")
}

/// What someone has to type in the machine to see the shared folder
pub const MOUNT: &str = "sudo mount -t 9p -o trans=virtio,version=9p2000.L shared /mnt";

const NEW: &str = "sf:plus fd:list-add";
const MACHINE: &str = "sf:pc fd:computer";

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub static MENUS: [(&str, &[Item]); 3] = [
    (
        trc_later!("menu", "File"),
        &[
            ("new", tr_later!("New Machine…"), "Ctrl+N"),
            LINE,
            ("show-files", tr_later!("Show in Files"), ""),
            ("trash", tr_later!("Move to Trash…"), "Ctrl+Backspace"),
            LINE,
            ("settings", tr_later!("Settings…"), "Ctrl+,"),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Machine"),
        &[
            ("toggle", tr_later!("Start"), "Ctrl+R"),
            ("stop", tr_later!("Shut Down"), ""),
            ("reset", tr_later!("Restart…"), ""),
            ("force", tr_later!("Force Stop…"), ""),
            LINE,
            ("cd", tr_later!("Choose Disc Image…"), ""),
            ("eject", tr_later!("Eject Disc Image"), "Ctrl+E"),
            LINE,
            ("snapshot", tr_later!("Take Snapshot…"), ""),
            LINE,
            ("keys", tr_later!("Send Ctrl+Alt+Delete"), ""),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("details", tr_later!("Show Machine Settings"), "Ctrl+I"),
            ("full", tr_later!("Full Screen"), "F11"),
            LINE,
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
        ],
    ),
];

/// The `buffer` with the screen of a machine
pub fn pixels(key: &str) -> String {
    format!("pixels-{key}")
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr!("Virtual Machines")),
        val("app-id", APP),
        val("zoom", "fill"),
        val("width", "1080"),
        val("height", "720"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "360"),
        val("min-height", "400"),
    ];
    let body = byo_kit::page::window("row", "keydown,resize,dragover,dragleave,drop");
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let side = |page: &mut Page| {
                split::phone_bar(page, "w", tr!("Virtual Machines"));
                page.view("side-top", split::ABOVE_LIST, |_| ());
                let list = [
                    val("count", "0"),
                    val("item-height", ROW.to_string()),
                    val("class", "w-full flex-1 min-h-0 px-sidebar"),
                ];
                let around = [
                    val("class", "w-full flex-1 min-h-0 flex-col"),
                    val("events", "pointerdown"),
                ];
                page.put_with("view", "list-box", &around, |page| {
                    page.put("list-view", "list", &list);
                });
            };
            split::split_at(page, APP, 260, Route::At("/"), side, |page| {
                page.view("right", "w-full flex-1 min-h-0 flex-col", |page| {
                    let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0";
                    let bar = [val("name", APP), val("window", "w"), val("class", class)];
                    page.put("toolbar", "bar-top", &bar);
                    let class = "w-full flex-1 min-h-0 flex-col gap-3 px-6 pt-1 pb-safe-or-4";
                    page.view("stage", class, |_| ());
                });
            });
            // The screen goes here if it has all of the display.
            page.view("cover", "hidden", |_| ());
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
    let has_one = app.entry().is_some();
    let is_narrow = app.is_narrow();
    let panes = Panes::of(!is_narrow || !has_one, !is_narrow || has_one);
    split::show(page, panes);
    split::go(page, &app.route());
    let path = titles::path(app.entry().map(|e| e.folder.as_path()));
    patch(app, "app-window", "w", vec![path], page);
    if is_at_side(app) {
        app.drawn.stage.update("stage", Vec::new(), page);
    }
    // With only a space in it, there is none below that.
    let above = match is_at_side(app) {
        true => split::ABOVE_LIST.to_owned(),
        false => format!("{} pb-0", split::ABOVE_LIST),
    };
    patch(app, "view", "side-top", vec![val("class", above)], page);
    let parts = side(app);
    app.drawn.side.update("side-top", parts, page);
    list(app, page);
    let is_covered = app.is_full && app.visible().is_some();
    if !is_covered {
        // The screen is in one of the two places, so it leaves the old one first.
        app.drawn.cover.update("cover", Vec::new(), page);
        patch(app, "view", "cover", vec![val("class", "hidden")], page);
    }
    // While it slides away, it stays as it was.
    if panes != Panes::Sidebar {
        let parts = split::with_toggle(bar(app), panes);
        app.drawn.bar.update_in("toolbar", "bar-top", parts, page);
        let parts = stage(app, is_covered);
        app.drawn.stage.update("stage", parts, page);
    }
    if is_covered {
        let class = "absolute inset-0 flex-col bg-black";
        patch(app, "view", "cover", vec![val("class", class)], page);
        let parts = vec![screen(app, "w-full flex-1 min-h-0")];
        app.drawn.cover.update("cover", parts, page);
    }
    if app.sheet == Some(Sheet::New)
        && let Some(draft) = &app.draft
    {
        let parts = match app.creating {
            Some(percent) => creating(draft, percent),
            None => new(app, draft),
        };
        app.drawn.sheet.update("sheet-body", parts, page);
    }
    let parts = menus(app);
    app.drawn.menus.update_in("menu", "bar", parts, page);
}

fn text(id: &str, text: &str, class: &str) -> Part {
    Part::new("text", id, |id, page| page.text(id, text, class))
}

/// The label of what starts a machine, or stops it for a moment
fn toggle(app: &App) -> (&'static str, &'static str) {
    match app.run().map(|r| r.phase) {
        None => (tr!("Start"), "sf:play.fill fd:media-playback-start"),
        Some(Phase::Paused) => (tr!("Resume"), "sf:play.fill fd:media-playback-start"),
        Some(_) => (tr!("Pause"), "sf:pause.fill fd:media-playback-pause"),
    }
}

fn bar(app: &App) -> Vec<Part> {
    let button = |name: &str, icon: &str, label: &str| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", !app.can(name));
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let mut all = Vec::new();
    if app.is_narrow() && app.entry().is_some() {
        all.push(button(
            "back",
            "sf:chevron.left fd:go-previous",
            tr!("Back"),
        ));
    }
    let (path, name) = match app.entry() {
        Some(entry) => (Some(entry.folder.as_path()), entry.name()),
        None => (None, String::new()),
    };
    all.push(titles::item("w", path, &name, ""));
    let (label, icon) = toggle(app);
    let shown = match app.shows_details {
        true => ("sf:display fd:video-display", tr!("Show Screen")),
        false => (
            "sf:slider.horizontal.3 fd:configure",
            tr!("Machine Settings"),
        ),
    };
    all.extend([
        button("new", NEW, tr!("New Machine")),
        button("toggle", icon, label),
        button("stop", "sf:power fd:system-shutdown", tr!("Shut Down")),
        button("details", shown.0, shown.1),
        button(
            "full",
            "sf:arrow.up.left.and.arrow.down.right fd:view-fullscreen",
            tr!("Full Screen"),
        ),
    ]);
    all
}

/// What can't be in two places at once: narrow windows have it at the side while nothing else is shown.
fn is_at_side(app: &App) -> bool {
    app.is_narrow() && app.entry().is_none()
}

fn side(app: &App) -> Vec<Part> {
    // With nothing else above it, the list starts where the content next to it does.
    let class = match is_at_side(app) {
        true => "w-full h-3 desktop:h-safe-top-or-3 shrink-0 vertical-ui:hidden",
        false => split::ABOVE_ALL,
    };
    let mut all = vec![Part::new("view", "side-space", |id, page| {
        page.view(id, class, |_| ());
    })];
    if is_at_side(app) {
        all.extend(problem(app));
        if app.entries.is_empty() {
            all.push(nothing(app));
        }
        let mut props = vec![val("label", tr!("New Machine…")), val("class", "w-full")];
        flag_if(&mut props, "disabled", !app.can("new"));
        all.push(Part::new("button", "do-new-side", |id, page| {
            page.put("button", id, &props);
        }));
    }
    all
}

/// What went wrong last, until someone has read it
fn problem(app: &App) -> Option<Part> {
    (!app.problem.is_empty()).then(|| {
        Part::new("view", "problem", |id, page| {
            let class = "w-full shrink-0 flex-row items-center gap-2 px-3 py-2 rounded-card bg-raised border border-line";
            page.view(id, class, |page| {
                let icon = [
                    val("name", "sf:exclamationmark.triangle fd:dialog-warning"),
                    val("size", "18"),
                    val("class", "shrink-0"),
                ];
                page.put("icon", "problem-icon", &icon);
                let what = clean(&app.problem, 400);
                page.text("problem-text", &what, "flex-1 min-w-0 text-sm text-fg");
                let props = [val("label", tr!("OK")), val("size", "sm")];
                page.put("button", "do-hide-problem", &props);
            });
        })
    })
}

fn list(app: &mut App, page: &mut Page) {
    let chosen = app.chosen.as_ref();
    let at = app.entries.iter().position(|e| Some(&e.folder) == chosen);
    let props = vec![
        val("count", app.entries.len().to_string()),
        val("selected", at.map_or(String::new(), |i| i.to_string())),
    ];
    let items = app.entries.iter().enumerate().map(|(i, e)| item(i, e));
    let items = items.collect();
    patch(app, "list-view", "list", props, page);
    app.drawn.items.update_in("list-view", "list", items, page);
}

fn item(index: usize, entry: &Entry) -> Part {
    let id = format!("item-{}", entry.key);
    Part::new("list-item", id, |id, page| {
        let class = "w-full h-full flex-row items-center gap-2.5 px-2";
        let props = [val("index", index.to_string()), val("class", class)];
        page.put_with("list-item", id, &props, |page| {
            let class = "w-16 h-10 shrink-0 flex-col items-center justify-center rounded-md bg-control overflow-clip";
            let mut props = vec![val("class", class)];
            let small = entry.small.as_ref().filter(|_| entry.runs());
            props.extend(small.map(|image| image.prop("background-image")));
            page.put_with("view", &format!("{id}-picture"), &props, |page| {
                if small.is_none() {
                    let system = entry.machine.as_ref().map(|m| m.system);
                    let name = system.map_or(MACHINE, System::icon);
                    let icon = [val("name", name), val("size", "24")];
                    page.put("icon", &format!("{id}-icon"), &icon);
                }
            });
            page.view(&format!("{id}-what"), "flex-1 min-w-0 flex-col", |page| {
                let class = "text-sm text-fg truncate w-full";
                page.text(&format!("{id}-name"), &entry.name(), class);
                let class = match entry.machine.is_err() {
                    true => "text-xs text-danger truncate w-full",
                    false => "text-xs text-fg-muted truncate w-full",
                };
                page.text(&format!("{id}-status"), entry.status(), class);
            });
        });
    })
}

/// What is there if no machine is
fn nothing(app: &App) -> Part {
    let has_qemu = app.found.as_ref().is_some_and(|f| !f.archs().is_empty());
    if app.found.is_none() || !app.is_known {
        return Empty::busy(tr!("Looking for machines…")).part("empty");
    }
    if !has_qemu || app.tool().is_none() {
        return Part::new("view", "empty", |id, page| {
            page.view(id, MIDDLE, |page| app.installer.shown().draw("", page));
        });
    }
    if !app.entries.is_empty() {
        return Empty::new(tr!("No Machine Selected")).part("empty");
    }
    let mut nothing = Empty::new(tr!("No Machines"))
        .icon(MACHINE)
        .note(tr!("Create a machine, or drop a disc or disk image here."));
    if !app.is_narrow() {
        nothing = nothing.button("do-new-first", tr!("New Machine…"), "primary");
    }
    nothing.part("empty")
}

fn stage(app: &App, is_covered: bool) -> Vec<Part> {
    let mut all: Vec<_> = problem(app)
        .filter(|_| !is_at_side(app))
        .into_iter()
        .collect();
    let Some(entry) = app.entry() else {
        all.push(nothing(app));
        return all;
    };
    if app.visible().is_some() {
        if !is_covered {
            all.push(screen(app, "flex-1 min-h-0 -mx-6"));
            all.push(hint(app));
        }
        return all;
    }
    let is_starting = entry
        .run
        .as_ref()
        .is_some_and(|r| r.phase == Phase::Starting);
    all.push(match &entry.machine {
        Err(why) => broken(why),
        Ok(_) if is_starting => {
            let class = "text-sm text-fg-muted text-center w-full flex-1";
            text("starting", tr!("Starting…"), class)
        }
        Ok(machine) => details(app, entry, machine),
    });
    all
}

fn broken(why: &str) -> Part {
    Part::new("view", "broken", |id, page| {
        let class = "w-full flex-1 flex-col items-center justify-center gap-3 p-4";
        page.view(id, class, |page| {
            let class = "text-lg font-semibold text-fg text-center";
            page.text("broken-title", tr!("This machine can’t be opened"), class);
            let class = "text-sm text-fg-muted text-center max-w-md";
            page.text("broken-why", &clean(why, 400), class);
            let props = [val("label", tr!("Show in Files"))];
            page.put("button", "do-show-files", &props);
        });
    })
}

// -- The screen ---------------------------------------------------------------

/// The screen of the machine, in the middle of all the space that there is
fn screen(app: &App, place: &str) -> Part {
    const EVENTS: &str = "pointerdown,pointerup,pointermove,scroll,keydown,keyup,focus,blur";
    let entry = app.visible().map(|at| &app.entries[at]);
    Part::new("view", "area", |id, page| {
        let class = format!("{place} flex-col items-center justify-center overflow-clip");
        let props = [val("class", class), val("events", "resize")];
        page.put_with("view", id, &props, |page| {
            let (Some((width, height)), Some(entry)) = (app.picture_size(), entry) else {
                return;
            };
            let mut props = vec![
                val("class", "shrink-0"),
                val("width", width.to_string()),
                val("height", height.to_string()),
                val("background-image", format!("$buf({})", pixels(&entry.key))),
                val("events", EVENTS),
                flag("focusable"),
            ];
            if let Some(run) = &entry.run {
                let is_locked = run.guest.is_relative && app.typing.is_some();
                flag_if(&mut props, "pointer-lock", is_locked);
                match &*run.guest.cursor {
                    _ if is_locked => props.push(val("cursor", "none")),
                    "" => {}
                    cursor => props.push(val("cursor", cursor)),
                }
            }
            page.put("view", "screen", &props);
        });
    })
}

/// There is always one, as the screen would change its size otherwise.
fn hint(app: &App) -> Part {
    let keys = if cfg!(target_os = "macos") {
        "⌃⌥"
    } else {
        "Ctrl+Alt"
    };
    let is_paused = app.run().is_some_and(|r| r.phase == Phase::Paused);
    let hint = match (is_paused, app.typing.is_some()) {
        (true, _) => tr!("Paused").to_owned(),
        (_, true) => tr!("Press {keys} to release the keyboard", keys),
        _ => tr!("Select the screen to use the machine").to_owned(),
    };
    text(
        "hint",
        &hint,
        "text-xs text-fg-muted text-center w-full h-4 shrink-0",
    )
}

// -- What can be changed ------------------------------------------------------

/// Gigabytes, as people know them
pub fn size(bytes: u64) -> String {
    let gigabytes = bytes as f64 / f64::from(1 << 30);
    match gigabytes {
        size if size < 0.1 => tr!("{size} MB", size = bytes >> 20),
        size if size >= 10.0 => tr!("{size} GB", size = formats::number(size, 0)),
        size => tr!("{size} GB", size = formats::number(size, 1)),
    }
}

/// The name of a file, whose end says more than its start
fn file_name(path: &std::path::Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    shorten(&clean(&name, 300), 48)
}

fn number(id: &str, value: String, [min, step, max]: [String; 3], unit: &str, page: &mut Page) {
    let mut props = vec![
        val("min", min),
        val("max", max),
        val("step", step),
        val("value", value),
    ];
    props.extend((!unit.is_empty()).then(|| val("unit", unit)));
    page.put("stepper", id, &props);
}

fn cpus(id: &str, machine: &Machine, page: &mut Page) {
    let most = system::cpus().max(machine.cpus).to_string();
    let limits = ["1".to_owned(), "1".to_owned(), most];
    number(id, machine.cpus.to_string(), limits, "", page);
}

fn gigabytes() -> String {
    // Translators: gigabytes, after a number
    format!(" {}", tr!("GB"))
}

fn memory(id: &str, machine: &Machine, page: &mut Page) {
    let now = f64::from(machine.memory) / 1024.0;
    let most = (f64::from(system::memory()) / 1024.0).floor().max(now);
    let limits = ["0.5".to_owned(), "0.5".to_owned(), most.to_string()];
    number(id, now.to_string(), limits, &gigabytes(), page);
}

fn systems(id: &str, value: System, page: &mut Page) {
    let options = System::ALL.map(|s| format!("{}={}", s.name(), s.label()));
    form::select_as_wide(id, &options.join("\n"), value.name(), "w-40", page);
}

fn buttons_of(id: &str, buttons: &[(&str, &str, bool)], page: &mut Page) {
    page.view(id, "shrink-0 flex-row gap-2", |page| {
        for (id, label, can) in buttons {
            let mut props = vec![val("label", *label), val("size", "sm")];
            flag_if(&mut props, "disabled", !can);
            page.put("button", id, &props);
        }
    });
}

/// Why it is slow, if it is
fn slow(app: &App, arch: Arch) -> Option<String> {
    match &app.program(arch)?.speed {
        Speed::Fast(_) => None,
        Speed::Different => Some(
            tr!("This machine has a different kind of processor than this computer, so it will be slow.")
                .to_owned(),
        ),
        Speed::Slow(why) => Some(tr!("This machine will be slow. {reason}", reason = why)),
    }
}

/// What scrolls goes over the paddings around it, so that its bar is at the edge.
const SCROLLED: &str = "flex-1 min-h-0 -mx-6 -mb-4";

fn details(app: &App, entry: &Entry, machine: &Machine) -> Part {
    Part::new("scroll-view", "details-scroll", |_, page| {
        page.scroll("details", SCROLLED, "flex-col px-6 pb-4", |page| {
            let class = "text-lg font-semibold text-fg w-full shrink-0 pb-2";
            page.text("details-name", &entry.name(), class);
            let mut notes: Vec<_> = slow(app, machine.arch).into_iter().collect();
            if app.program(machine.arch).is_none() {
                let arch = machine.arch.label();
                notes.push(tr!("Install QEMU for {arch} to run this machine.", arch));
            }
            if entry.runs() {
                notes.push(tr!("Changes take effect the next time it starts.").to_owned());
            }
            if !notes.is_empty() {
                let class = "text-sm text-fg-muted w-full shrink-0 pb-3";
                page.text("details-note", &notes.join(" "), class);
            }
            general(machine, page);
            hardware(machine, page);
            storage(app, entry, machine, page);
            snapshots(app, entry, page);
            network(machine, page);
            sharing(app, machine, page);
            if app.opener.is_some() {
                help::line("details-help", "help:machines#change-the-settings", page);
            }
        });
    })
}

fn general(machine: &Machine, page: &mut Page) {
    form::card("general", tr!("General"), page, |page| {
        form::row("name", tr!("Name"), "", page, |page| {
            let props = [
                val("value", &*machine.name),
                val("spelling", "off"),
                val("events", "change"),
                val("class", "w-56"),
            ];
            page.put("text-field", "set-name", &props);
        });
        let note = tr!("Chooses devices that the system has drivers for");
        form::row("system", tr!("System"), note, page, |page| {
            systems("set-system", machine.system, page);
        });
    });
}

fn hardware(machine: &Machine, page: &mut Page) {
    form::card("hardware", tr!("Hardware"), page, |page| {
        form::row("arch", tr!("Architecture"), "", page, |page| {
            let class = "text-sm text-fg-muted";
            page.text("arch-value", machine.arch.label(), class);
        });
        form::row("cpus", tr!("Processors"), "", page, |page| {
            cpus("set-cpus", machine, page);
        });
        form::row("memory", tr!("Memory"), "", page, |page| {
            memory("set-memory", machine, page);
        });
        if machine.arch == Arch::X86 {
            let note =
                tr!("Installed systems usually only start with the one they were installed with.");
            form::row("firmware", tr!("Firmware"), note, page, |page| {
                let value = if machine.is_uefi { "uefi" } else { "bios" };
                let options = "uefi=UEFI\nbios=BIOS";
                form::select_as_wide("set-firmware", options, value, "w-40", page);
            });
        }
        let note = tr!("Sharper on high-resolution displays, but slower");
        form::row("sharp", tr!("Full resolution"), note, page, |page| {
            form::switch("set-sharp", machine.is_sharp, page);
        });
        form::row("sound", tr!("Sound"), "", page, |page| {
            form::switch("set-sound", machine.has_sound, page);
        });
    });
}

fn storage(app: &App, entry: &Entry, machine: &Machine, page: &mut Page) {
    form::card("storage", tr!("Storage"), page, |page| {
        let note = match &entry.disk {
            None => String::new(),
            Some(Err(why)) => clean(why, 300),
            Some(Ok(disk)) => tr!(
                "{size}, {used} used",
                size = size(disk.size),
                used = size(disk.used)
            ),
        };
        form::row("disk", tr!("Disk"), &note, page, |page| {
            let can = app.can("grow") && matches!(entry.disk, Some(Ok(_)));
            buttons_of("disk-buttons", &[("do-grow", tr!("Enlarge…"), can)], page);
        });
        let note = match &machine.cd {
            Some(path) => file_name(path),
            None => tr!("None").to_owned(),
        };
        form::row("cd", tr!("Disc image"), &note, page, |page| {
            let buttons = [
                ("do-eject", tr!("Eject"), app.can("eject")),
                ("do-cd", tr!("Choose…"), true),
            ];
            buttons_of("cd-buttons", &buttons, page);
        });
        form::row(
            "cd-first",
            tr!("Start from the disc image"),
            "",
            page,
            |page| {
                form::switch("set-cd-first", machine.cd_first, page);
            },
        );
    });
}

fn date(seconds: i64) -> String {
    let time = jiff::Timestamp::from_second(seconds).unwrap_or_default();
    let time = time.to_zoned(jiff::tz::TimeZone::system());
    formats::time(&time, "%-d %b %Y, %H:%M")
}

fn snapshots(app: &App, entry: &Entry, page: &mut Page) {
    let none = Info::default();
    let info = entry.disk.as_ref().and_then(|d| d.as_ref().ok());
    let info = info.unwrap_or(&none);
    let note = tr!("Snapshots contain the disk, but not what is open in memory.");
    // Translators: Saved states of a virtual machine; not photos
    form::card_with_note("snapshots", tr!("Snapshots"), note, page, |page| {
        for (i, Snapshot { name, time, .. }) in info.snapshots.iter().enumerate() {
            let name = clean(name, 60);
            form::row(
                &format!("snapshot-{i}"),
                &name,
                &date(*time),
                page,
                |page| {
                    let (restore, forget) = (format!("do-restore-{i}"), format!("do-forget-{i}"));
                    let buttons = [
                        (&*restore, tr!("Restore…"), !entry.runs() && !entry.is_busy),
                        (&*forget, tr!("Delete…"), !entry.is_busy),
                    ];
                    buttons_of(&format!("snapshot-{i}-buttons"), &buttons, page);
                },
            );
        }
        form::plain_row("snapshot-new", page, |page| {
            let buttons = [("do-snapshot", tr!("Take Snapshot…"), app.can("snapshot"))];
            buttons_of("snapshot-new-buttons", &buttons, page);
        });
    });
}

fn network(machine: &Machine, page: &mut Page) {
    form::card("network", tr!("Network"), page, |page| {
        form::row("network", tr!("Network"), "", page, |page| {
            form::switch("set-network", machine.has_network, page);
        });
        let note = tr!(
            "The port on this computer, then the one in the machine. Only this computer can use them."
        );
        form::row("ports", tr!("Forwarded ports"), note, page, |page| {
            let ports: Vec<_> = machine.ports.iter().map(Port::to_string).collect();
            let mut props = vec![
                val("values", ports.join("\n")),
                val("placeholder", "2222:22"),
                val("format", "port-forward"),
                // So that they can be typed like in a sentence
                val("separators", ",; "),
                val("spelling", "off"),
                val("events", "change"),
                val("class", "w-56"),
            ];
            flag_if(&mut props, "disabled", !machine.has_network);
            page.put("token-field", "set-ports", &props);
        });
    });
}

fn sharing(app: &App, machine: &Machine, page: &mut Page) {
    // Translators: What a virtual machine shares with this computer: the clipboard and a folder
    form::card("sharing", trc!("machine", "Sharing"), page, |page| {
        let has_agent = app.program(machine.arch).is_none_or(|p| p.has_agent);
        let note = match has_agent {
            true => tr!("Requires “spice-vdagent” in the machine"),
            false => tr!("This version of QEMU doesn’t support it."),
        };
        form::row("clipboard", tr!("Share clipboard"), note, page, |page| {
            form::switch("set-clipboard", machine.has_clipboard, page);
        });
        if machine.system != System::Linux {
            return;
        }
        let note = match &machine.folder {
            Some(path) => shorten(&clean(&path.to_string_lossy(), 500), 60),
            None => tr!("None").to_owned(),
        };
        form::row("folder", tr!("Shared folder"), &note, page, |page| {
            let buttons = [
                ("do-no-folder", tr!("Remove"), machine.folder.is_some()),
                ("do-folder", tr!("Choose…"), true),
            ];
            buttons_of("folder-buttons", &buttons, page);
        });
        if machine.folder.is_some() {
            form::row("write", tr!("Allow changes"), "", page, |page| {
                form::switch("set-write", machine.can_write, page);
            });
            let note = tr!(
                "Run this in the machine to open it in “/mnt”: {command}",
                command = MOUNT
            );
            debug_assert!(MOUNT.contains(SHARE));
            form::row("mount", tr!("Command"), &note, page, |page| {
                buttons_of(
                    "mount-buttons",
                    &[("do-copy-mount", tr!("Copy"), true)],
                    page,
                );
            });
        }
    });
}

// -- Sheets -------------------------------------------------------------------

const NOTE: &str = "text-sm text-fg-muted w-full shrink-0";

/// The one for a new machine
pub fn sheet(page: &mut Page) {
    byo_kit::page::Sheet::new(APP, tr!("New Machine"), 540).window(page, |_| ());
}

fn new(app: &App, draft: &Draft) -> Vec<Part> {
    let machine = &draft.machine;
    let kind = match draft.kind {
        Kind::Disc => "disc",
        Kind::Disk => "disk",
        Kind::Empty => "empty",
    };
    let mut all = vec![Part::new("segmented", "new-kind", |id, page| {
        let props = [
            val(
                "options",
                format!(
                    "disc={}\ndisk={}\nempty={}",
                    tr!("Disc Image"),
                    tr!("Disk Image"),
                    tr!("Empty Disk")
                ),
            ),
            val("value", kind),
            val("class", "w-full shrink-0"),
        ];
        page.put("segmented", id, &props);
    })];
    let note = match draft.kind {
        Kind::Disc => tr!("Installs a system from an ISO file."),
        Kind::Disk => tr!("Copies a disk that already has a system. The original stays as it is."),
        Kind::Empty => tr!("Creates a machine without a system."),
    };
    all.push(text("new-note", note, NOTE));
    let archs = app.found.as_ref().map(|f| f.archs()).unwrap_or_default();
    all.push(Part::new("scroll-view", "new-scroll", |_, page| {
        page.scroll_fit("new", "flex-1 min-h-0", "flex-col", |page| {
            form::card("new-card", "", page, |page| {
                if draft.kind != Kind::Empty {
                    let file = draft.file.as_deref();
                    let note = file.map_or(tr!("None").to_owned(), file_name);
                    form::row("new-file", trc!("disc", "Image"), &note, page, |page| {
                        page.put("button", "sheet-file", &[val("label", tr!("Choose…"))]);
                    });
                }
                form::row("new-name", tr!("Name"), "", page, |page| {
                    let props = [
                        val("value", &*machine.name),
                        val("spelling", "off"),
                        val("events", "input"),
                        val("class", "w-56"),
                    ];
                    page.put("text-field", "new-name", &props);
                });
                form::row("new-system", tr!("System"), "", page, |page| {
                    systems("new-system", machine.system, page);
                });
                if archs.len() > 1 {
                    form::row("new-arch", tr!("Architecture"), "", page, |page| {
                        let options = archs.iter();
                        let options = options.map(|a| format!("{}={}", a.name(), a.label()));
                        let options = options.collect::<Vec<_>>().join("\n");
                        let value = machine.arch.name();
                        form::select_as_wide("new-arch", &options, value, "w-56", page);
                    });
                }
                form::row("new-cpus", tr!("Processors"), "", page, |page| {
                    cpus("new-cpus", machine, page);
                });
                form::row("new-memory", tr!("Memory"), "", page, |page| {
                    memory("new-memory", machine, page);
                });
                if draft.kind != Kind::Disk {
                    let note = tr!("Only takes up space on this computer once it’s used");
                    form::row("new-disk", tr!("Disk size"), note, page, |page| {
                        let limits = ["1", "10", "2000"].map(str::to_owned);
                        number(
                            "new-disk",
                            draft.disk.to_string(),
                            limits,
                            &gigabytes(),
                            page,
                        );
                    });
                }
            });
        });
    }));
    let mut notes: Vec<_> = slow(app, machine.arch).into_iter().collect();
    if machine.system == System::Windows {
        let note = tr!("Windows 11 requires a TPM, which these machines don’t have.");
        notes.push(note.to_owned());
    }
    if !notes.is_empty() {
        all.push(text("new-warning", &notes.join(" "), NOTE));
    }
    let actions = Actions::new()
        .when(app.opener.is_some(), |all| {
            all.help("sheet-help", "help:machines#create-a-machine")
        })
        .cancel("sheet-cancel", tr!("Cancel"))
        .confirm("sheet-create", tr!("Create"))
        .disabled_if(!app.is_draft_complete());
    let dialog = Dialog::new("sheet-dialog", tr!("New Virtual Machine"), actions);
    vec![dialog.fills().part(all)]
}

fn creating(draft: &Draft, percent: f64) -> Vec<Part> {
    let name = clean(&draft.machine.name, 80);
    let bar = Part::new("progress-bar", "creating-bar", |id, page| {
        let mut props = vec![val("class", "w-full shrink-0")];
        if draft.kind == Kind::Disk {
            props.extend([val("value", format!("{percent:.0}")), val("max", "100")]);
        }
        page.put("progress-bar", id, &props);
    });
    let title = tr!("Creating “{name}”…", name);
    let actions = Actions::new().cancel("sheet-cancel", tr!("Cancel"));
    vec![Dialog::new("sheet-dialog", &title, actions).part(vec![bar])]
}

/// A question about a machine
pub fn ask(ask: &Ask, entry: &Entry, page: &mut Page) {
    let name = entry.name();
    let short = |name: &str| clean(name, 60);
    let alert = match ask {
        Ask::Snapshot => Alert::new(tr!("Take Snapshot"))
            .text(tr!("You can restore the disk to this state later. It’s best to shut down the machine first."))
            .field("", tr!("Name"))
            .button("yes", tr!("Take Snapshot")),
        Ask::Restore(_, snapshot) => {
            Alert::new(&tr!("Restore “{name}”?", name = short(snapshot)))
                .text(&tr!(
                    "Everything on the disk of “{name}” will be as it was then. Later changes will be lost.", name
                ))
                .danger("yes", tr!("Restore"))
        }
        Ask::Forget(_, snapshot) => {
            Alert::new(&tr!("Delete the snapshot “{name}”?", name = short(snapshot)))
                .text(&tr!("“{name}” itself stays as it is. You can’t undo this.", name))
                .danger("yes", tr!("Delete"))
        }
        Ask::Grow => {
            let info = entry.disk.as_ref().and_then(|d| d.as_ref().ok());
            let now = info.map_or(String::new(), |i| (i.size >> 30).to_string());
            Alert::new(tr!("Enlarge Disk"))
                .text(tr!("Enter the new size in GB. It can’t be reduced later. The system in the machine has to enlarge its partitions itself."))
                .field(&now, tr!("Size in GB"))
                .button("yes", tr!("Enlarge"))
        }
        Ask::Force => Alert::new(&tr!("Force “{name}” to stop?", name))
            .text(tr!("This is like unplugging it. Unsaved work will be lost."))
            .danger("yes", tr!("Force Stop")),
        Ask::Reset => Alert::new(&tr!("Restart “{name}” without shutting it down?", name))
            .text(tr!("Unsaved work will be lost."))
            .danger("yes", trc!("computer", "Restart")),
        Ask::Trash => Alert::new(&tr!("Move “{name}” to the trash?", name))
            .text(tr!("This includes its disk and all snapshots."))
            .danger("yes", tr!("Move to Trash")),
    };
    alert
        .cancel()
        .with("app-id", APP)
        .parent("w")
        .put("ask", page);
}

pub fn ask_close(names: &[String], page: &mut Page) {
    let title = match names {
        [name] => tr!("Keep “{name}” running?", name),
        names => trn!(
            "Keep {count} machine running?",
            "Keep {count} machines running?",
            names.len()
        ),
    };
    Alert::new(&title)
        .text(tr!(
            "Machines that keep running will be here when you open Virtual Machines again."
        ))
        .check(tr!("Don’t ask again"))
        .button("keep", tr!("Keep Running"))
        .button("stop", tr!("Shut Down"))
        .cancel()
        .with("app-id", APP)
        .parent("w")
        .put("ask", page);
}

// -- Menus --------------------------------------------------------------------

/// The menu of a machine in the list
pub fn context(app: &App, event: &[Prop], page: &mut Page) {
    let (label, _) = toggle(app);
    let item = |name: &'static str, label: &'static str| (name, label, app.can(name));
    let items = [
        item("toggle", label),
        item("stop", tr!("Shut Down")),
        ("-", "", true),
        item("snapshot", tr!("Take Snapshot…")),
        item("show-files", tr!("Show in Files")),
        ("-", "", true),
        item("trash", tr!("Move to Trash…")),
    ];
    popup::open("popup", event, &items, page);
}

fn menus(app: &App) -> Vec<Part> {
    let label = |name: &str, usual: &'static str| match name {
        "toggle" => toggle(app).0,
        "details" if app.shows_details => tr!("Show Screen"),
        "full" if app.is_full => tr!("Exit Full Screen"),
        _ => usual,
    };
    byo_kit::menus::draw(byo_kit::here!(), &MENUS, |item| {
        let name = item.name;
        item.label = label(name, item.label);
        item.disable(!app.can(name));
    })
}

//! What the window looks like.

use byo::Prop;
use byo_kit::alert::Alert;
use byo_kit::out::{clean, flag, val};
use byo_kit::page::{Page, Part, flag_if, shorten};
use byo_kit::split::{self, Panes};
use byo_kit::titles;
use byo_kit::{context as popup, form};

use super::{APP, App, Ask, Draft, Entry, Kind, Phase, Sheet};
use crate::disk::{Info, Snapshot};
use crate::machine::{Arch, Machine, Port, System};
use crate::qemu::SHARE;
use crate::system::{self, Speed};

/// Narrower windows have either the list or one machine.
pub const NARROW: f64 = 700.0;

const ROW: u32 = 60;

/// For the panel that opens files
pub const DISCS: &str = "Disc images:*.iso *.img;All files:*";
pub const DISKS: &str = "Disk images:*.qcow2 *.img *.raw *.vdi *.vhd *.vhdx *.vmdk;All files:*";

/// What someone has to type in the machine to see the shared folder
pub const MOUNT: &str = "sudo mount -t 9p -o trans=virtio,version=9p2000.L shared /mnt";

const NEW: &str = "sf:plus fd:list-add";
const MACHINE: &str = "sf:pc fd:computer";

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub static MENUS: [(&str, &[Item]); 3] = [
    (
        "File",
        &[
            ("new", "New Machine…", "Ctrl+N"),
            LINE,
            ("show-files", "Show in Files", ""),
            ("trash", "Move to Trash…", "Ctrl+Backspace"),
            LINE,
            ("settings", "Settings…", "Ctrl+,"),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "Machine",
        &[
            ("toggle", "Start", "Ctrl+R"),
            ("stop", "Shut Down", ""),
            ("reset", "Restart…", ""),
            ("force", "Force Stop…", ""),
            LINE,
            ("cd", "Choose Disc Image…", ""),
            ("eject", "Eject Disc Image", "Ctrl+E"),
            LINE,
            ("snapshot", "Take Snapshot…", ""),
            LINE,
            ("keys", "Send Ctrl+Alt+Delete", ""),
        ],
    ),
    (
        "View",
        &[
            ("details", "Show Machine Settings", "Ctrl+I"),
            ("full", "Full Screen", "F11"),
            LINE,
            ("toolbar", "Customize Toolbar…", ""),
        ],
    ),
];

/// The `buffer` with the screen of a machine
pub fn pixels(key: &str) -> String {
    format!("pixels-{key}")
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Virtual Machines"),
        val("app-id", APP),
        val("zoom", "fill"),
        val("width", "1080"),
        val("height", "720"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "360"),
        val("min-height", "400"),
    ];
    let class =
        "relative w-full h-full flex-row skin-window-content rounded-concentric overflow-clip";
    let body = [
        val("class", class),
        val("events", "keydown,resize,dragover,dragleave,drop"),
        flag("focusable"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let side = |page: &mut Page| {
                split::phone_bar(page, "w", "Virtual Machines");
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
            split::split(page, APP, 260, side, |page| {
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
    let path = titles::path(app.entry().map(|e| e.folder.as_path()));
    patch(app, "app-window", "w", vec![path], page);
    if is_at_side(app) {
        app.drawn.stage.update("stage", Vec::new(), page);
    }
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
        None => ("Start", "sf:play.fill fd:media-playback-start"),
        Some(Phase::Paused) => ("Resume", "sf:play.fill fd:media-playback-start"),
        Some(_) => ("Pause", "sf:pause.fill fd:media-playback-pause"),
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
        all.push(button("back", "sf:chevron.left fd:go-previous", "Back"));
    }
    let (path, name) = match app.entry() {
        Some(entry) => (Some(entry.folder.as_path()), entry.name()),
        None => (None, String::new()),
    };
    all.push(titles::item("w", path, &name, ""));
    let (label, icon) = toggle(app);
    let shown = match app.shows_details {
        true => ("sf:display fd:video-display", "Show Screen"),
        false => ("sf:slider.horizontal.3 fd:configure", "Machine Settings"),
    };
    all.extend([
        button("new", NEW, "New Machine"),
        button("toggle", icon, label),
        button("stop", "sf:power fd:system-shutdown", "Shut Down"),
        button("details", shown.0, shown.1),
        button(
            "full",
            "sf:arrow.up.left.and.arrow.down.right fd:view-fullscreen",
            "Full Screen",
        ),
    ]);
    all
}

const EMPTY: &str = "Create a machine, or drop a disc or disk image here.";

/// What can't be in two places at once: narrow windows have it at the side while nothing else is shown.
fn is_at_side(app: &App) -> bool {
    app.is_narrow() && app.entry().is_none()
}

fn side(app: &App) -> Vec<Part> {
    // With nothing else above it, the list starts where the content next to it does.
    let class = match is_at_side(app) {
        true => "w-full h-3 desktop:h-safe-top-or-3 shrink-0",
        false => "w-full desktop:h-safe-top shrink-0 -mb-2",
    };
    let mut all = vec![Part::new("view", "side-space", |id, page| {
        page.view(id, class, |_| ());
    })];
    if is_at_side(app) {
        all.extend(problem(app));
        if app.entries.is_empty() {
            all.push(nothing(app));
        }
        let mut props = vec![val("label", "New Machine…"), val("class", "w-full")];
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
                let props = [val("label", "OK"), val("size", "sm")];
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
    Part::new("view", "empty", |id, page| {
        let class = "w-full flex-1 flex-col items-center justify-center gap-3 p-4";
        page.view(id, class, |page| {
            let note = "text-sm text-fg-muted text-center max-w-md";
            if app.found.is_none() || !app.is_known {
                return page.text("empty-note", "Looking for machines…", note);
            }
            if !has_qemu || app.tool().is_none() {
                return app.installer.shown().draw("", page);
            }
            if !app.entries.is_empty() {
                return page.text("empty-note", "No Machine Selected", note);
            }
            let icon = [
                val("name", MACHINE),
                val("size", "56"),
                val("class", "opacity-60"),
            ];
            page.put("icon", "empty-icon", &icon);
            page.text("empty-note", EMPTY, note);
            if !app.is_narrow() {
                let props = [val("label", "New Machine…"), val("variant", "primary")];
                page.put("button", "do-new-first", &props);
            }
        });
    })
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
            text("starting", "Starting…", class)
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
            page.text("broken-title", "This machine can’t be opened", class);
            let class = "text-sm text-fg-muted text-center max-w-md";
            page.text("broken-why", &clean(why, 400), class);
            let props = [val("label", "Show in Files")];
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
        (true, _) => "Paused".to_owned(),
        (_, true) => format!("Press {keys} to release the keyboard"),
        _ => "Select the screen to use the machine".to_owned(),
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
        size if size < 0.1 => format!("{} MB", bytes >> 20),
        size if size >= 10.0 || size.fract() < 0.05 => format!("{size:.0} GB"),
        size => format!("{size:.1} GB"),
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

fn memory(id: &str, machine: &Machine, page: &mut Page) {
    let now = f64::from(machine.memory) / 1024.0;
    let most = (f64::from(system::memory()) / 1024.0).floor().max(now);
    let limits = ["0.5".to_owned(), "0.5".to_owned(), most.to_string()];
    number(id, now.to_string(), limits, " GB", page);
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
            "This machine has a different kind of processor than this computer, so it will be slow."
                .to_owned(),
        ),
        Speed::Slow(why) => Some(format!("This machine will be slow. {why}")),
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
                notes.push(format!("Install QEMU for {arch} to run this machine."));
            }
            if entry.runs() {
                notes.push("Changes take effect the next time it starts.".to_owned());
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
        });
    })
}

fn general(machine: &Machine, page: &mut Page) {
    form::card("general", "General", page, |page| {
        form::row("name", "Name", "", page, |page| {
            let props = [
                val("value", &*machine.name),
                val("spelling", "off"),
                val("events", "change"),
                val("class", "w-56"),
            ];
            page.put("text-field", "set-name", &props);
        });
        let note = "Chooses devices that the system has drivers for";
        form::row("system", "System", note, page, |page| {
            systems("set-system", machine.system, page);
        });
    });
}

fn hardware(machine: &Machine, page: &mut Page) {
    form::card("hardware", "Hardware", page, |page| {
        form::row("arch", "Architecture", "", page, |page| {
            let class = "text-sm text-fg-muted";
            page.text("arch-value", machine.arch.label(), class);
        });
        form::row("cpus", "Processors", "", page, |page| {
            cpus("set-cpus", machine, page);
        });
        form::row("memory", "Memory", "", page, |page| {
            memory("set-memory", machine, page);
        });
        if machine.arch == Arch::X86 {
            let note =
                "Installed systems usually only start with the one they were installed with.";
            form::row("firmware", "Firmware", note, page, |page| {
                let value = if machine.is_uefi { "uefi" } else { "bios" };
                let options = "uefi=UEFI\nbios=BIOS";
                form::select_as_wide("set-firmware", options, value, "w-40", page);
            });
        }
        let note = "Sharper on high-resolution displays, but slower";
        form::row("sharp", "Full resolution", note, page, |page| {
            form::switch("set-sharp", machine.is_sharp, page);
        });
        form::row("sound", "Sound", "", page, |page| {
            form::switch("set-sound", machine.has_sound, page);
        });
    });
}

fn storage(app: &App, entry: &Entry, machine: &Machine, page: &mut Page) {
    form::card("storage", "Storage", page, |page| {
        let note = match &entry.disk {
            None => String::new(),
            Some(Err(why)) => clean(why, 300),
            Some(Ok(disk)) => format!("{}, {} used", size(disk.size), size(disk.used)),
        };
        form::row("disk", "Disk", &note, page, |page| {
            let can = app.can("grow") && matches!(entry.disk, Some(Ok(_)));
            buttons_of("disk-buttons", &[("do-grow", "Enlarge…", can)], page);
        });
        let note = match &machine.cd {
            Some(path) => file_name(path),
            None => "None".to_owned(),
        };
        form::row("cd", "Disc image", &note, page, |page| {
            let buttons = [
                ("do-eject", "Eject", app.can("eject")),
                ("do-cd", "Choose…", true),
            ];
            buttons_of("cd-buttons", &buttons, page);
        });
        form::row("cd-first", "Start from the disc image", "", page, |page| {
            form::switch("set-cd-first", machine.cd_first, page);
        });
    });
}

fn date(seconds: i64) -> String {
    let time = jiff::Timestamp::from_second(seconds).unwrap_or_default();
    let time = time.to_zoned(jiff::tz::TimeZone::system());
    time.strftime("%-d %b %Y, %H:%M").to_string()
}

fn snapshots(app: &App, entry: &Entry, page: &mut Page) {
    let none = Info::default();
    let info = entry.disk.as_ref().and_then(|d| d.as_ref().ok());
    let info = info.unwrap_or(&none);
    let note = "Snapshots contain the disk, but not what is open in memory.";
    form::card_with_note("snapshots", "Snapshots", note, page, |page| {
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
                        (&*restore, "Restore…", !entry.runs() && !entry.is_busy),
                        (&*forget, "Delete…", !entry.is_busy),
                    ];
                    buttons_of(&format!("snapshot-{i}-buttons"), &buttons, page);
                },
            );
        }
        form::plain_row("snapshot-new", page, |page| {
            let buttons = [("do-snapshot", "Take Snapshot…", app.can("snapshot"))];
            buttons_of("snapshot-new-buttons", &buttons, page);
        });
    });
}

fn network(machine: &Machine, page: &mut Page) {
    form::card("network", "Network", page, |page| {
        form::row("network", "Network", "", page, |page| {
            form::switch("set-network", machine.has_network, page);
        });
        let note = "The port on this computer, then the one in the machine. Only this computer can use them.";
        form::row("ports", "Forwarded ports", note, page, |page| {
            let ports: Vec<_> = machine.ports.iter().map(Port::to_string).collect();
            let mut props = vec![
                val("value", ports.join(", ")),
                val("placeholder", "2222:22"),
                val("spelling", "off"),
                val("events", "change"),
                val("class", "w-56"),
            ];
            flag_if(&mut props, "disabled", !machine.has_network);
            page.put("text-field", "set-ports", &props);
        });
    });
}

fn sharing(app: &App, machine: &Machine, page: &mut Page) {
    form::card("sharing", "Sharing", page, |page| {
        let has_agent = app.program(machine.arch).is_none_or(|p| p.has_agent);
        let note = match has_agent {
            true => "Requires “spice-vdagent” in the machine",
            false => "This version of QEMU doesn’t support it.",
        };
        form::row("clipboard", "Share clipboard", note, page, |page| {
            form::switch("set-clipboard", machine.has_clipboard, page);
        });
        if machine.system != System::Linux {
            return;
        }
        let note = match &machine.folder {
            Some(path) => shorten(&clean(&path.to_string_lossy(), 500), 60),
            None => "None".to_owned(),
        };
        form::row("folder", "Shared folder", &note, page, |page| {
            let buttons = [
                ("do-no-folder", "Remove", machine.folder.is_some()),
                ("do-folder", "Choose…", true),
            ];
            buttons_of("folder-buttons", &buttons, page);
        });
        if machine.folder.is_some() {
            form::row("write", "Allow changes", "", page, |page| {
                form::switch("set-write", machine.can_write, page);
            });
            let note = format!("Run this in the machine to open it in “/mnt”: {MOUNT}");
            debug_assert!(MOUNT.contains(SHARE));
            form::row("mount", "Command", &note, page, |page| {
                buttons_of("mount-buttons", &[("do-copy-mount", "Copy", true)], page);
            });
        }
    });
}

// -- Sheets -------------------------------------------------------------------

const TITLE: &str = byo_kit::page::SHEET_TITLE;
const NOTE: &str = "text-sm text-fg-muted w-full shrink-0";

/// The one for a new machine
pub fn sheet(page: &mut Page) {
    let window = [
        val("title", "New Machine"),
        val("app-id", APP),
        val("parent", "w"),
        flag("sheet"),
        flag("modal"),
        val("width", "540"),
        val("height", "580"),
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

/// Names, labels, whether they are the usual answer, and whether they can be pressed
fn buttons(all: &[(&str, &str, bool, bool)]) -> Part {
    Part::new("view", "sheet-buttons", |id, page| {
        page.view(
            id,
            "w-full shrink-0 flex-row justify-end gap-buttons",
            |page| {
                for (name, label, is_first, can) in all {
                    let variant = if *is_first { "primary" } else { "default" };
                    let mut props = vec![val("label", *label), val("variant", variant)];
                    flag_if(&mut props, "disabled", !can);
                    page.put("button", &format!("sheet-{name}"), &props);
                }
            },
        );
    })
}

fn new(app: &App, draft: &Draft) -> Vec<Part> {
    let machine = &draft.machine;
    let kind = match draft.kind {
        Kind::Disc => "disc",
        Kind::Disk => "disk",
        Kind::Empty => "empty",
    };
    let mut all = vec![
        text("sheet-title", "New Virtual Machine", TITLE),
        Part::new("segmented", "new-kind", |id, page| {
            let props = [
                val(
                    "options",
                    "disc=Disc Image\ndisk=Disk Image\nempty=Empty Disk",
                ),
                val("value", kind),
                val("class", "w-full shrink-0"),
            ];
            page.put("segmented", id, &props);
        }),
    ];
    let note = match draft.kind {
        Kind::Disc => "Installs a system from an ISO file.",
        Kind::Disk => "Copies a disk that already has a system. The original stays as it is.",
        Kind::Empty => "Creates a machine without a system.",
    };
    all.push(text("new-note", note, NOTE));
    let archs = app.found.as_ref().map(|f| f.archs()).unwrap_or_default();
    all.push(Part::new("scroll-view", "new-scroll", |_, page| {
        page.scroll("new", "flex-1 min-h-0", "flex-col", |page| {
            form::card("new-card", "", page, |page| {
                if draft.kind != Kind::Empty {
                    let file = draft.file.as_deref();
                    let note = file.map_or("None".to_owned(), file_name);
                    form::row("new-file", "Image", &note, page, |page| {
                        page.put("button", "sheet-file", &[val("label", "Choose…")]);
                    });
                }
                form::row("new-name", "Name", "", page, |page| {
                    let props = [
                        val("value", &*machine.name),
                        val("spelling", "off"),
                        val("events", "input"),
                        val("class", "w-56"),
                    ];
                    page.put("text-field", "new-name", &props);
                });
                form::row("new-system", "System", "", page, |page| {
                    systems("new-system", machine.system, page);
                });
                if archs.len() > 1 {
                    form::row("new-arch", "Architecture", "", page, |page| {
                        let options = archs.iter();
                        let options = options.map(|a| format!("{}={}", a.name(), a.label()));
                        let options = options.collect::<Vec<_>>().join("\n");
                        let value = machine.arch.name();
                        form::select_as_wide("new-arch", &options, value, "w-56", page);
                    });
                }
                form::row("new-cpus", "Processors", "", page, |page| {
                    cpus("new-cpus", machine, page);
                });
                form::row("new-memory", "Memory", "", page, |page| {
                    memory("new-memory", machine, page);
                });
                if draft.kind != Kind::Disk {
                    let note = "Only takes up space on this computer once it’s used";
                    form::row("new-disk", "Disk size", note, page, |page| {
                        let limits = ["1", "10", "2000"].map(str::to_owned);
                        number("new-disk", draft.disk.to_string(), limits, " GB", page);
                    });
                }
            });
        });
    }));
    let mut notes: Vec<_> = slow(app, machine.arch).into_iter().collect();
    if machine.system == System::Windows {
        let note = "Windows 11 requires a TPM, which these machines don’t have.";
        notes.push(note.to_owned());
    }
    if !notes.is_empty() {
        all.push(text("new-warning", &notes.join(" "), NOTE));
    }
    all.push(buttons(&[
        ("cancel", "Cancel", false, true),
        ("create", "Create", true, app.is_draft_complete()),
    ]));
    all
}

fn creating(draft: &Draft, percent: f64) -> Vec<Part> {
    let name = clean(&draft.machine.name, 80);
    vec![
        text("sheet-title", &format!("Creating “{name}”…"), TITLE),
        Part::new("progress-bar", "creating-bar", |id, page| {
            let mut props = vec![val("class", "w-full shrink-0")];
            if draft.kind == Kind::Disk {
                props.extend([val("value", format!("{percent:.0}")), val("max", "100")]);
            }
            page.put("progress-bar", id, &props);
        }),
        Part::new("view", "creating-space", |id, page| {
            page.view(id, "w-full flex-1", |_| ());
        }),
        buttons(&[("cancel", "Cancel", false, true)]),
    ]
}

/// A question about a machine
pub fn ask(ask: &Ask, entry: &Entry, page: &mut Page) {
    let name = entry.name();
    let short = |name: &str| clean(name, 60);
    let alert = match ask {
        Ask::Snapshot => Alert::new("Take Snapshot")
            .text("You can restore the disk to this state later. It’s best to shut down the machine first.")
            .field("", "Name")
            .button("yes", "Take Snapshot"),
        Ask::Restore(_, snapshot) => {
            Alert::new(&format!("Restore “{}”?", short(snapshot)))
                .text(&format!(
                    "Everything on the disk of “{name}” will be as it was then. Later changes will be lost."
                ))
                .danger("yes", "Restore")
        }
        Ask::Forget(_, snapshot) => {
            Alert::new(&format!("Delete the snapshot “{}”?", short(snapshot)))
                .text(&format!("“{name}” itself stays as it is. You can’t undo this."))
                .danger("yes", "Delete")
        }
        Ask::Grow => {
            let info = entry.disk.as_ref().and_then(|d| d.as_ref().ok());
            let now = info.map_or(String::new(), |i| (i.size >> 30).to_string());
            Alert::new("Enlarge Disk")
                .text("Enter the new size in GB. It can’t be reduced later. The system in the machine has to enlarge its partitions itself.")
                .field(&now, "Size in GB")
                .button("yes", "Enlarge")
        }
        Ask::Force => Alert::new(&format!("Force “{name}” to stop?"))
            .text("This is like unplugging it. Unsaved work will be lost.")
            .danger("yes", "Force Stop"),
        Ask::Reset => Alert::new(&format!("Restart “{name}” without shutting it down?"))
            .text("Unsaved work will be lost.")
            .danger("yes", "Restart"),
        Ask::Trash => Alert::new(&format!("Move “{name}” to the trash?"))
            .text("This includes its disk and all snapshots.")
            .danger("yes", "Move to Trash"),
    };
    alert
        .cancel()
        .with("app-id", APP)
        .parent("w")
        .put("ask", page);
}

pub fn ask_close(names: &[String], page: &mut Page) {
    let title = match names {
        [name] => format!("Keep “{name}” running?"),
        names => format!("Keep {} machines running?", names.len()),
    };
    Alert::new(&title)
        .text("Machines that keep running will be here when you open Virtual Machines again.")
        .check("Don’t ask again")
        .button("keep", "Keep Running")
        .button("stop", "Shut Down")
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
        item("stop", "Shut Down"),
        ("-", "", true),
        item("snapshot", "Take Snapshot…"),
        item("show-files", "Show in Files"),
        ("-", "", true),
        item("trash", "Move to Trash…"),
    ];
    popup::open("popup", event, &items, page);
}

fn menus(app: &App) -> Vec<Part> {
    let label = |name: &str, usual: &'static str| match name {
        "toggle" => toggle(app).0,
        "details" if app.shows_details => "Show Screen",
        "full" if app.is_full => "Exit Full Screen",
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
                    flag_if(&mut props, "disabled", !app.can(name));
                    page.put("menu-item", &format!("menu-{name}"), &props);
                }
            });
        })
    });
    menus.collect()
}

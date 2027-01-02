//! What the windows look like.

use byo::Prop;
use byo_kit::alert::Alert;
use byo_kit::dialog::{Actions, Dialog};
use byo_kit::empty::Empty;
use byo_kit::form;
use byo_kit::lists;
use byo_kit::out::{clean, flag, val};
use byo_kit::page::{Page, Part, Sheet, cut, flag_if};
use byo_kit::{tr, tr_later, tr_now, trc_later};

use crate::computers::{Computer, Kind};
use crate::fit::Mode;
use crate::ssh::Prompt;
use crate::viewer::{Phase, Viewer};
use crate::{APP, App, Draft};

const ICON: &str = "org.byo.RemoteDesktop sf:display fd:preferences-desktop-remote-desktop";

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");

pub static MENUS: [(&str, &[Item]); 2] = [
    (
        trc_later!("menu", "File"),
        &[
            ("add", tr_later!("Add Computer…"), "Ctrl+N"),
            LINE,
            ("settings", tr_later!("Settings…"), "Ctrl+,"),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Computer"),
        &[
            ("open", tr_later!("Connect"), "Ctrl+O"),
            ("session", tr_later!("Open Separate Session"), ""),
            LINE,
            ("mirror", tr_later!("Show My Screen There"), ""),
            ("extend", tr_later!("Use as Second Display"), ""),
            LINE,
            ("edit", tr_later!("Edit…"), "Ctrl+I"),
            ("duplicate", tr_later!("Duplicate"), "Ctrl+D"),
            ("remove", tr_later!("Remove…"), "Ctrl+Backspace"),
        ],
    ),
];

/// Those of a screen have no keys, as all of them go to the other computer.
static SCREEN_MENUS: [(&str, &[Item]); 2] = [
    (
        trc_later!("menu", "Connection"),
        &[
            ("connect", tr_later!("Reconnect"), ""),
            ("close", tr_later!("Disconnect"), ""),
            LINE,
            ("control", tr_later!("Request Control"), ""),
            LINE,
            ("end-session", tr_later!("End Session…"), ""),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("match", tr_later!("Match Window Size"), ""),
            ("fit", tr_later!("Zoom to Fit"), ""),
            ("actual", tr_later!("Actual Size"), ""),
            LINE,
            // Translators: Shows the other computer without controlling it
            ("view-only", tr_later!("View Only"), ""),
            LINE,
            ("full", tr_later!("Enter Full Screen"), ""),
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
        ],
    ),
];

// -- The list ----------------------------------------------------------------

pub const CARD: (u32, u32) = (216, 184);

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr!("Remote Desktop")),
        val("app-id", APP),
        val("width", "740"),
        val("height", "500"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "360"),
        val("min-height", "300"),
    ];
    let body = byo_kit::page::window("col", "keydown");
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0";
            let bar = [val("name", APP), val("window", "w"), val("class", class)];
            page.put("toolbar", "bar", &bar);
            page.view("problems", "w-full flex-col shrink-0 px-4", |_| ());
            let around = [
                val("class", "relative w-full flex-1 min-h-0 flex-col"),
                val("events", "pointerdown"),
            ];
            page.put_with("view", "around", &around, |page| {
                let grid = [
                    val("count", "0"),
                    val("item-width", CARD.0.to_string()),
                    val("item-height", CARD.1.to_string()),
                    val("class", "w-full flex-1 min-h-0 px-3"),
                    // Nobody double-clicks on a phone.
                    val("tap", "open"),
                ];
                page.put("grid-view", "grid", &grid);
            });
        });
    });
    page.put("menu", "menu-bar", &[val("window", "w")]);
}

pub fn all(app: &mut App, page: &mut Page) {
    // A linked device is there by itself, so there is nothing to change.
    let all = app.listed();
    let device = app.device();
    let is_saved = app.computer().is_some() && device.is_none();
    let can_open = is_saved || device.as_ref().is_some_and(|d| d.has_screen);
    app.drawn
        .bar
        .update_in("toolbar", "bar", bar(can_open, is_saved), page);
    let problems = problem(app);
    app.drawn.problems.update("problems", problems, page);

    let count = all.len();
    let chosen = app.chosen.as_deref();
    let at = all.iter().position(|c| Some(&*c.id) == chosen);
    let props = vec![
        val("count", count.to_string()),
        val("selected", at.map_or(String::new(), |i| i.to_string())),
    ];
    if app.drawn.grid != props {
        page.patch("grid-view", "grid", &props);
        app.drawn.grid = props;
    }
    let (first, end) = app.range;
    let items = (first.min(count)..end.min(count)).map(|i| {
        let computer = &all[i];
        let note = match app.devices.of_card(&computer.id) {
            _ if app.is_open_now(&computer.id) => tr!("Connected").to_owned(),
            Some(device) => device.status().to_owned(),
            None if computer.name.is_empty() => computer.kind.label().to_owned(),
            None => format!("{} · {}", computer.kind.label(), computer.address),
        };
        let image = app
            .images
            .get(&computer.id)
            .map(|i| i.prop("background-image"));
        card(i, computer, image, at == Some(i), &note)
    });
    let items = items.collect();
    app.drawn.items.update_in("grid-view", "grid", items, page);
    let nothing = if count == 0 { vec![empty()] } else { vec![] };
    app.drawn.empty.update("around", nothing, page);

    let label = |_: &str, usual: &'static str| usual;
    let is_possible = |name: &str| match name {
        "open" => can_open,
        "edit" | "duplicate" | "remove" => is_saved,
        name => app.can_with(device.as_ref(), name),
    };
    let check = |name: &str| match name {
        "mirror" => Some(("checkbox", device.as_ref().is_some_and(|d| d.is_mirror))),
        "extend" => Some(("checkbox", device.as_ref().is_some_and(|d| d.is_extra))),
        _ => None,
    };
    let menus = menus(&MENUS, "menu-", label, is_possible, check);
    app.drawn.menus.update_in("menu", "menu-bar", menus, page);
}

fn space() -> Part {
    Part::new("toolbar-space", "space", |id, page| {
        page.put("toolbar-space", id, &[flag("flexible")]);
    })
}

fn bar(can_open: bool, is_saved: bool) -> Vec<Part> {
    let button = |name: &str, icon: &str, label: &str, can: bool| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", !can);
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props)
        })
    };
    let title = Part::new("toolbar-item", "title", |id, page| {
        let props = [val("label", tr!("Title")), flag("always")];
        page.put_with("toolbar-item", id, &props, |page| {
            let class = "text-sm font-semibold text-fg whitespace-nowrap px-1";
            page.text("title-text", tr!("Remote Desktop"), class);
        });
    });
    vec![
        title,
        space(),
        button(
            "open",
            "sf:play.fill fd:media-playback-start",
            tr!("Connect"),
            can_open,
        ),
        button("edit", "sf:pencil fd:document-edit", tr!("Edit…"), is_saved),
        button(
            "remove",
            "sf:trash fd:edit-delete",
            tr!("Remove…"),
            is_saved,
        ),
        button("add", "sf:plus fd:list-add", tr!("Add Computer…"), true),
    ]
}

/// What went wrong last, until someone has read it
fn problem(app: &App) -> Vec<Part> {
    if app.problem.is_empty() {
        return Vec::new();
    }
    let part = Part::new("view", "problem", |id, page| {
        let class = "w-full shrink-0 flex-row items-center gap-2 px-3 py-2 mb-2 rounded-card bg-raised border border-line";
        page.view(id, class, |page| {
            let icon = [
                val("name", "sf:exclamationmark.triangle fd:dialog-warning"),
                val("size", "18"),
                val("class", "shrink-0"),
            ];
            page.put("icon", "problem-icon", &icon);
            page.text(
                "problem-text",
                &app.problem,
                "flex-1 min-w-0 text-sm text-fg",
            );
            let props = [val("label", tr!("OK")), val("size", "sm")];
            page.put("button", "do-hide-problem", &props);
        });
    });
    vec![part]
}

fn empty() -> Part {
    let empty = Empty::new(tr!("No Computers"))
        .icon(ICON)
        .note(tr!("Add a computer to view and control its screen."))
        .button("empty-add", tr!("Add Computer…"), "primary");
    // It is on top of the list.
    Part::new("view", "empty", |id, page| {
        page.view(id, "absolute inset-0 pointer-events-none", |page| {
            empty.draw("empty-in", page);
        });
    })
}

fn card(
    index: usize,
    computer: &Computer,
    image: Option<Prop>,
    is_chosen: bool,
    note: &str,
) -> Part {
    let id = format!("item-{}", computer.id);
    Part::new("list-item", id, |id, page| {
        let class = "w-full h-full flex-col items-center gap-1 p-2";
        let props = [val("index", index.to_string()), val("class", class)];
        page.put_with("list-item", id, &props, |page| {
            let class = "w-[192px] h-[120px] shrink-0 flex-row items-center justify-center rounded-md overflow-clip \
                         bg-black border border-line pointer-events-none";
            page.view(&format!("{id}-frame"), class, |page| match image {
                Some(image) => {
                    let props = [val("class", "w-full h-full"), image];
                    page.put("view", &format!("{id}-screen"), &props);
                }
                None => {
                    let icon = [val("name", ICON), val("size", "48")];
                    page.put("icon", &format!("{id}-icon"), &icon);
                }
            });
            let class = format!("text-sm truncate max-w-full {}", lists::label(is_chosen));
            page.text(&format!("{id}-name"), &cut(computer.title(), 60), &class);
            let class = format!("text-xs truncate max-w-full {}", lists::detail(is_chosen));
            page.text(&format!("{id}-note"), &cut(note, 60), &class);
        });
    })
}

/// The menus of a window. `check` says of those that can be on what type they have, and whether they are.
fn menus(
    all: &[(&'static str, &[Item])],
    start: &str,
    label: impl Fn(&str, &'static str) -> &'static str,
    is_possible: impl Fn(&str) -> bool,
    check: impl Fn(&str) -> Option<(&'static str, bool)>,
) -> Vec<Part> {
    let menus = all.iter().map(|(title, items)| {
        Part::new("menu-item", format!("{start}of-{title}"), |id, page| {
            page.put_with("menu-item", id, &[val("label", *title)], |page| {
                for (i, (name, usual, keys)) in items.iter().enumerate() {
                    if *name == "-" {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("{start}line-{title}-{i}"), &line);
                        continue;
                    }
                    let mut props = vec![val("label", label(name, usual))];
                    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                    flag_if(&mut props, "disabled", !is_possible(name));
                    if let Some((kind, is_on)) = check(name) {
                        props.push(val("type", kind));
                        flag_if(&mut props, "checked", is_on);
                    }
                    page.put("menu-item", &format!("{start}{name}"), &props);
                }
            });
        })
    });
    menus.collect()
}

// -- Adding a computer --------------------------------------------------------

/// Its title, and the button that ends it
fn words(draft: &Draft) -> (&'static str, &'static str) {
    match draft.computer.id.is_empty() {
        true => (tr!("Add Computer"), tr!("Add")),
        false => (tr!("Edit Computer"), tr!("Save")),
    }
}

pub fn sheet(draft: &Draft, page: &mut Page) {
    Sheet::new(APP, words(draft).0, 480).window(page, |_| ());
}

pub fn draft(draft: &Draft) -> Vec<Part> {
    let computer = &draft.computer;
    let kind = computer.kind;
    let field = |id: &str, value: &str, hint: &str, page: &mut Page| {
        let props = [
            val("value", value),
            val("placeholder", hint),
            val("spelling", "off"),
            val("events", "input"),
            val("class", "w-60 shrink-0"),
        ];
        page.put("text-field", id, &props);
    };
    let rows = Part::new("form-group", "sheet-rows", |id, page| {
        form::card(id, "", page, |page| {
            let options = Kind::ALL.map(|(_, name, label)| format!("{name}={}", tr_now!(label)));
            let note = match kind {
                Kind::Session => {
                    tr!(
                        "A desktop of your own on a computer with BYO/OS. Its apps keep running while you’re disconnected."
                    )
                }
                Kind::Share => {
                    tr!(
                        "The screen that people see on a computer with BYO/OS. Someone there has to allow it."
                    )
                }
                Kind::Vnc => tr!("The screen of a Mac or another computer with a VNC server"),
            };
            form::row("in-kind", tr!("Type"), note, page, |page| {
                form::select_as_wide(
                    "in-kind",
                    &options.join("\n"),
                    kind.name(),
                    "w-44 shrink-0",
                    page,
                );
            });
            form::row("in-address", tr!("Address"), "", page, |page| {
                let lines = |of: fn(&(String, String)) -> &String| {
                    let all = draft.known.iter().map(|k| clean(of(k), 80));
                    all.collect::<Vec<_>>().join("\n")
                };
                let props = [
                    val("value", &*draft.address),
                    val("placeholder", "user@computer.local"),
                    val("options", lines(|k| &k.0)),
                    val("details", lines(|k| &k.1)),
                    val("spelling", "off"),
                    val("events", "input,change"),
                    val("class", "w-60 shrink-0"),
                ];
                page.put("combo-box", "in-address", &props);
            });
            form::row("in-name", tr!("Name"), "", page, |page| {
                field("in-name", &draft.name, tr!("Same as address"), page);
            });
            let usual = if kind == Kind::Vnc { "5900" } else { "22" };
            let label = if kind == Kind::Vnc {
                tr!("VNC port")
            } else {
                tr!("SSH port")
            };
            form::row("in-port", label, "", page, |page| {
                field("in-port", &draft.port, usual, page);
            });
            if kind == Kind::Vnc {
                let note =
                    tr!("Without SSH, the screen and everything you type are sent unencrypted");
                form::row("in-ssh", tr!("Connect through SSH"), note, page, |page| {
                    form::switch("in-ssh", computer.ssh, page);
                });
            }
            form::row("in-view-only", tr!("View only"), "", page, |page| {
                form::switch("in-view-only", computer.view_only, page);
            });
        });
    });
    let mut all = vec![rows];
    if !draft.problem.is_empty() {
        all.push(Part::new("text", "sheet-problem", |id, page| {
            page.text(id, &draft.problem, "text-sm text-danger w-full shrink-0");
        }));
    }
    let (title, yes) = words(draft);
    let actions = Actions::new()
        .cancel("sheet-cancel", tr!("Cancel"))
        .confirm("sheet-save", yes);
    vec![Dialog::new("sheet-dialog", title, actions).part(all)]
}

pub fn remove(name: &str, page: &mut Page) {
    Alert::new(&tr!("Remove “{name}”?", name = cut(name, 80)))
        .text(tr!("The computer will be removed from the list. A session that is running there isn’t ended."))
        .danger("remove", tr!("Remove"))
        .cancel()
        .with("app-id", APP)
        .parent("w")
        .put("remove", page);
}

// -- Screens ------------------------------------------------------------------

pub fn screen(viewer: &Viewer, page: &mut Page) {
    let n = viewer.n;
    let id = |name: &str| format!("{name}{n}");
    let window = [
        val("title", cut(viewer.computer.title(), 80)),
        val("app-id", APP),
        val("zoom", "fill"),
        val("width", "1100"),
        val("height", "740"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        flag("keep-size"),
        val("min-width", "420"),
        val("min-height", "320"),
    ];
    let class = "relative w-full h-full flex-col skin-window-content dir-auto rounded-concentric overflow-clip";
    let screen = [
        val(
            "class",
            "relative w-full flex-1 min-h-0 bg-black overflow-clip",
        ),
        val(
            "events",
            "keydown, keyup, textinput, pointerdown, pointermove, pointerup, pointercancel, auxclick, scroll, focus, \
             blur, resize",
        ),
        flag("focusable"),
    ];
    page.put_with("app-window", &id("w"), &window, |page| {
        page.view(&id("body"), class, |page| {
            page.view(&id("top"), TOP, |page| {
                let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0";
                let bar = [
                    val("name", "org.byo.RemoteDesktop.screen"),
                    val("window", id("w")),
                    val("class", class),
                ];
                page.put("toolbar", &id("bar"), &bar);
            });
            page.put_with("view", &id("screen"), &screen, |page| {
                page.view(&id("picture"), "absolute pointer-events-none", |_| ());
                let class =
                    "absolute inset-0 flex-col items-center justify-center pointer-events-none";
                page.view(&id("cover"), class, |_| ());
            });
        });
    });
    page.put("menu", &id("menus"), &[val("window", id("w"))]);
}

const TOP: &str = "w-full shrink-0";

/// In the full screen, it is on top of the other one.
const TOP_OVER: &str =
    "absolute left-0 right-0 top-0 skin-window-content dir-auto border-b border-line";

pub fn viewer(viewer: &mut Viewer, page: &mut Page) {
    let n = viewer.n;
    let top = match (viewer.is_full, viewer.has_toolbar()) {
        (false, _) => TOP,
        (true, true) => TOP_OVER,
        (true, false) => "hidden",
    };
    // What is drawn later is in front.
    let order = if viewer.is_full { "10" } else { "0" };
    let props = [val("class", top), val("order", order)];
    page.patch("view", &format!("top{n}"), &props);
    let parts = screen_bar(viewer);
    viewer
        .drawn
        .bar
        .update_in("toolbar", &format!("bar{n}"), parts, page);
    let parts = cover(viewer);
    viewer.drawn.cover.update(&format!("cover{n}"), parts, page);

    let (is_full, is_here) = (viewer.is_full, viewer.is_here());
    let label = |name: &str, usual: &'static str| match name {
        "full" if is_full => tr!("Exit Full Screen"),
        "close" if is_here => tr!("Stop"),
        _ => usual,
    };
    let is_possible = |name: &str| match name {
        "connect" => !is_here && matches!(viewer.phase, Phase::Lost(_) | Phase::Stopped(..)),
        "control" => viewer.can_ask(),
        "end-session" => viewer.is_shown() && viewer.computer.kind == Kind::Session,
        "match" => viewer.can_match(),
        "view-only" => !viewer.is_locked(),
        _ => true,
    };
    let check = |name: &str| match name {
        "match" => Some(("radio", viewer.mode == Mode::Match)),
        "fit" => Some(("radio", viewer.mode == Mode::Fit)),
        "actual" => Some(("radio", viewer.mode == Mode::Actual)),
        "view-only" => Some(("checkbox", viewer.is_view_only())),
        _ => None,
    };
    let mut parts = menus(
        &SCREEN_MENUS,
        &format!("menu{n}-"),
        label,
        is_possible,
        check,
    );
    if viewer.screens.len() > 1 {
        parts.push(screens(viewer));
    }
    viewer
        .drawn
        .menus
        .update_in("menu", &format!("menus{n}"), parts, page);
}

/// Which one to show
fn screens(viewer: &Viewer) -> Part {
    let n = viewer.n;
    Part::new("menu-item", format!("menu{n}-of-Screen"), |id, page| {
        page.put_with("menu-item", id, &[val("label", tr!("Screen"))], |page| {
            for (i, screen) in viewer.screens.iter().enumerate() {
                let name = match screen.name.trim() {
                    "" => tr!("Screen {number}", number = i + 1),
                    name => cut(name, 60),
                };
                let mut props = vec![val("label", name), val("type", "radio")];
                flag_if(&mut props, "checked", screen.id == viewer.screen);
                page.put("menu-item", &format!("menu{n}-screen-{i}"), &props);
            }
        });
    })
}

fn screen_bar(viewer: &Viewer) -> Vec<Part> {
    let n = viewer.n;
    let button = |name: &str, icon: &str, label: &str, rest: &[Prop], page: &mut Page| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        props.extend_from_slice(rest);
        page.put("button", &format!("do{n}-{name}"), &props);
    };
    let title = Part::new("toolbar-item", format!("title{n}"), |id, page| {
        let props = [
            val("name", "title"),
            val("label", tr!("Title")),
            val("min-width", "100"),
            flag("flexible"),
            flag("always"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            let props = [
                val("title", cut(viewer.computer.title(), 80)),
                val("note", viewer.status()),
                val("window", format!("w{n}")),
            ];
            page.put("document-title", &format!("name{n}"), &props);
        });
    });
    let sizes = Part::new("button-group", format!("sizes{n}"), |id, page| {
        let props = [val("name", "sizes"), val("label", tr!("Size"))];
        page.put_with("button-group", id, &props, |page| {
            for (mode, name, icon, label) in [
                (
                    Mode::Match,
                    "match",
                    "sf:rectangle.arrowtriangle.2.outward fd:view-restore",
                    tr!("Match Window Size"),
                ),
                (
                    Mode::Fit,
                    "fit",
                    "sf:arrow.down.right.and.arrow.up.left fd:zoom-fit-best",
                    tr!("Zoom to Fit"),
                ),
                (
                    Mode::Actual,
                    "actual",
                    "sf:1.magnifyingglass fd:zoom-original",
                    tr!("Actual Size"),
                ),
            ] {
                let mut rest = Vec::new();
                flag_if(&mut rest, "selected", viewer.mode == mode);
                flag_if(
                    &mut rest,
                    "disabled",
                    mode == Mode::Match && !viewer.can_match(),
                );
                button(name, icon, label, &rest, page);
            }
        });
    });
    let single = |name: &'static str, icon: &str, label: &str| {
        Part::new("button", format!("do{n}-{name}"), |_, page| {
            button(name, icon, label, &[], page);
        })
    };
    let (icon, label) = match viewer.is_full {
        true => (
            "sf:arrow.down.right.and.arrow.up.left.rectangle fd:view-restore",
            tr!("Exit Full Screen"),
        ),
        false => (
            "sf:arrow.up.left.and.arrow.down.right fd:view-fullscreen",
            tr!("Enter Full Screen"),
        ),
    };
    if viewer.is_here() {
        // There is nothing to choose here, but it has to be easy to end.
        let stop = Part::new("button", format!("do{n}-close"), |_, page| {
            let props = [
                val("name", "close"),
                val("label", tr!("Stop")),
                flag("always"),
            ];
            page.put("button", &format!("do{n}-close"), &props);
        });
        return vec![title, single("full", icon, label), stop];
    }
    vec![
        title,
        sizes,
        single("full", icon, label),
        single(
            "close",
            "sf:xmark.circle fd:network-disconnect",
            tr!("Disconnect"),
        ),
    ]
}

/// What is said while there is nothing to see, on top of what was there last
fn cover(viewer: &Viewer) -> Vec<Part> {
    let n = viewer.n;
    let (title, note, button) = match &viewer.phase {
        Phase::Shown if viewer.older == Some(true) => return vec![older(viewer)],
        Phase::New | Phase::Shown => return Vec::new(),
        Phase::Waiting(what) => (what.as_str(), "", None),
        Phase::Lost(why) if viewer.is_here() => {
            (why.as_str(), tr!("Waiting for it to reconnect…"), None)
        }
        Phase::Lost(why) => (
            why.as_str(),
            tr!("Reconnecting…"),
            Some(tr!("Reconnect Now")),
        ),
        Phase::Stopped(why, button) => (why.as_str(), "", Some(*button)),
    };
    let is_busy = matches!(viewer.phase, Phase::Waiting(_) | Phase::Lost(_));
    let card = Part::new("view", format!("card{n}"), |id, page| {
        let class = "w-[380px] max-w-full flex-col items-center gap-3 p-6 rounded-xl skin-window-content dir-auto shadow-xl \
                     pointer-events-auto";
        page.view(id, class, |page| {
            let class = "text-sm font-semibold text-fg text-center w-full";
            page.text(&format!("card-title{n}"), &cut(title, 600), class);
            if !note.is_empty() {
                page.text(
                    &format!("card-note{n}"),
                    note,
                    "text-sm text-fg-muted text-center",
                );
            }
            if is_busy {
                let props = [val("class", "w-full")];
                page.put("progress-bar", &format!("card-bar{n}"), &props);
            }
            let class = "w-full flex-row justify-center gap-2";
            page.view(&format!("card-buttons{n}"), class, |page| {
                let label = if is_busy { tr!("Cancel") } else { tr!("Close") };
                page.put("button", &format!("card{n}-close"), &[val("label", label)]);
                if let Some(label) = button {
                    let props = [val("label", label), val("variant", "primary")];
                    page.put("button", &format!("card{n}-connect"), &props);
                }
            });
        });
    });
    vec![card]
}

/// Why the screen isn't as sharp and fast as it could be
fn older(viewer: &Viewer) -> Part {
    let n = viewer.n;
    let class = "absolute left-3 right-3 bottom-3 flex-row justify-center";
    Part::new("view", format!("older{n}"), |id, page| {
        page.view(id, class, |page| {
            let class = "max-w-full flex-row items-center gap-3 p-3 rounded-xl skin-window-content dir-auto shadow-xl pointer-events-auto";
            page.view(&format!("older-card{n}"), class, |page| {
                let text = tr!(
                    "“{name}” has a newer version of BYO/OS, so its screen is sent as pictures. For a sharper and \
                     faster screen, update BYO/OS on this computer.",
                    name = cut(viewer.computer.title(), 80)
                );
                let class = "min-w-0 flex-1 max-w-[440px] text-sm text-fg";
                page.text(&format!("older-text{n}"), &text, class);
                page.put("button", &format!("card{n}-hide-note"), &[val("label", tr!("OK"))]);
            });
        });
    })
}

/// What `ssh` or a VNC server wants to know. The answer is `send` for what was typed, and `yes` without that.
pub fn ask(n: u32, name: &str, prompt: &Prompt, page: &mut Page) {
    let name = cut(name, 80);
    let typed = |title: &str, text: &str, button: &str| {
        Alert::new(title)
            .text(text)
            .field("", "")
            .with("purpose", "password")
            .button("send", button)
    };
    let alert = match prompt {
        Prompt::NewKey { kind, fingerprint } => {
            let text = tr!(
                "You haven’t connected to this computer before, so its identity can’t be verified. Compare the \
                 fingerprint with the one that the computer shows.\n{kind}: {fingerprint}",
                kind,
                fingerprint
            );
            Alert::new(&tr!("Connect to “{name}”?", name))
                .text(&text)
                .button("yes", tr!("Connect"))
                .with("default", "cancel")
        }
        Prompt::Password => typed(
            &tr!("Enter the password for “{name}”", name),
            "",
            tr!("Connect"),
        ),
        Prompt::Passphrase(path) => {
            let text = tr!("The key is saved in {path}.", path = cut(path, 200));
            typed(
                tr!("Enter the passphrase for your SSH key"),
                &text,
                tr!("Connect"),
            )
        }
        Prompt::Other(text) => typed(
            &tr!("“{name}” requires more information", name),
            &cut(text, 600),
            tr!("Continue"),
        ),
        Prompt::Confirm(text) | Prompt::Say(text) => {
            Alert::new(&tr!("Continue connecting to “{name}”?", name))
                .text(&cut(text, 600))
                .button("yes", tr!("Continue"))
        }
    };
    alert
        .cancel()
        .with("app-id", APP)
        .parent(&format!("w{n}"))
        .put(&format!("ask{n}"), page);
}

pub fn end(n: u32, name: &str, page: &mut Page) {
    Alert::new(&tr!("End the session on “{name}”?", name = cut(name, 80)))
        .text(tr!("All apps in the session will quit, and unsaved changes will be lost. To keep it running, disconnect instead."))
        .danger("yes", tr!("End Session"))
        .cancel()
        .with("app-id", APP)
        .parent(&format!("w{n}"))
        .put(&format!("ask{n}"), page);
}

//! What the window looks like.

use byo::Prop;
use byo_kit::form;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if, shorten};
use byo_kit::{device, split, types};

use crate::kinds::Kind;
use crate::layout::{Look, Rect};
use crate::painter::Label;
use crate::rows::{Row, Sort};
use crate::scan::State;
use crate::system::Volume;
use crate::tree::{
    CLOUD, ELSEWHERE, HARD, Id, Measure, ROOT, SYMLINK, TWICE, Tree, UNREADABLE, WAITING,
};
use crate::{APP, App, View, words};

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 3] = [
    (
        "File",
        &[
            ("scan", "New Scan", "Ctrl+N"),
            ("folder", "Scan Folder…", "Ctrl+O"),
            ("again", "Scan Again", "Ctrl+R"),
            ("stop", "Stop Scanning", "Ctrl+."),
            LINE,
            ("open", "Open", "Ctrl+Shift+O"),
            ("look", "Quick Look", "Space"),
            ("show", "Show in Files", "Ctrl+Shift+R"),
            LINE,
            ("refresh", "Scan Selected Folder Again", ""),
            ("trash", "Move to Trash", "Ctrl+Backspace"),
            LINE,
            ("settings", "Settings…", "Ctrl+,"),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "Edit",
        &[
            ("undo", "Undo", "Ctrl+Z"),
            ("redo", "Redo", "Ctrl+Shift+Z"),
            ("copy", "Copy Path", "Ctrl+C"),
        ],
    ),
    (
        "View",
        &[
            ("both", "List and Map", "Ctrl+1"),
            ("map", "Map Only", "Ctrl+2"),
            ("list", "List Only", "Ctrl+3"),
            LINE,
            ("in", "Zoom In", "Ctrl++"),
            ("out", "Zoom Out", "Ctrl+-"),
            ("all", "Zoom to Fit", "Ctrl+0"),
            LINE,
            ("enclosing", "Select Enclosing Folder", "Ctrl+Up"),
            LINE,
            ("sidebar", "Toggle Sidebar", ""),
            ("toolbar", "Customize Toolbar…", ""),
        ],
    ),
];

/// What the right button shows
pub const POPUP: [&str; 10] = [
    "open",
    "look",
    "show",
    "-",
    "in",
    "enclosing",
    "-",
    "copy",
    "refresh",
    "trash",
];

/// Wider than any window. The first column of a list gets what the others leave.
const COLUMNS: &str = "name=Name 4000\nsize=Size 76 right\nshare=Share 116\nfiles=Files 64 right";

// What can be there or not. The list and the map are next to each other, or below each other if it is narrow.
const START: &str = "w-full flex-1 min-h-0";
const RESULT: &str = "w-full flex-1 min-h-0";
const LIST: &str = "flex-1 min-h-0 min-w-0 flex-col";
const MAP: &str = "flex-1 min-h-0 min-w-0 p-2 border-line-faint";
const MAP_NEXT: &str = "border-t @2xl:border-t-0 @2xl:border-l";

const ZOOM_OUT: &str = "sf:minus.magnifyingglass fd:zoom-out";
const REFRESH: &str = "sf:arrow.clockwise fd:view-refresh";
const STOP: &str = "sf:xmark fd:process-stop";
const FOLDER: &str = "sf:folder fd:folder";
const DISK: &str = "sf:internaldrive fd:drive-harddisk";
const STICK: &str = "sf:externaldrive fd:drive-removable-media";

pub fn label_of(name: &str) -> &'static str {
    let mut items = MENUS.iter().flat_map(|(_, items)| items.iter());
    items.find(|(n, ..)| *n == name).map_or("", |(_, l, _)| *l)
}

/// Names of files can have anything in them.
pub fn plain(name: &str) -> String {
    let name = name.replace(char::is_control, "\u{fffd}");
    shorten(&name, 60)
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Disk Usage"),
        val("app-id", APP),
        val("width", "1120"),
        val("height", "720"),
        val("min-width", "420"),
        val("min-height", "420"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
    ];
    let body = [
        val(
            "class",
            "w-full h-full flex-col skin-window-content rounded-concentric overflow-clip",
        ),
        val("events", "keydown"),
        flag("focusable"),
    ];
    // The toolbar is below the buttons of the window already.
    let below = [
        val("class", "w-full flex-1 min-h-0 flex-col"),
        val("safe-area", "0 inherit inherit"),
        val("safe-corners", "0 0 inherit inherit"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let class =
                "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0 border-b border-line-faint";
            let bar = [val("name", APP), val("window", "w"), val("class", class)];
            page.put("toolbar", "bar-top", &bar);
            page.put_with("view", "below", &below, |page| {
                let class = "flex-col items-center p-page pb-safe-or-6";
                page.scroll("start", START, class, |page| {
                    page.view("start-all", "w-full max-w-2xl flex-col gap-5", |_| ());
                });
                page.view("result", "hidden", |page| {
                    split::split_below(page, APP, 236, side, results);
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

fn side(page: &mut Page) {
    let props = [
        val("count", "0"),
        val("aria-label", "Kinds"),
        val("class", "w-full flex-1 min-h-0"),
    ];
    page.put("source-list", "kinds", &props);
}

fn results(page: &mut Page) {
    page.view("right", "w-full h-full min-w-0 flex-col", |page| {
        page.view("top", "w-full shrink-0 flex-col", |_| ());
        page.view("parts", "@container w-full flex-1 min-h-0", |page| {
            page.view("parts-in", "w-full h-full flex-col @2xl:flex-row", |page| {
                let around = [
                    val("class", LIST),
                    // The right button, and keys that mean nothing to the list
                    val("events", "pointerdown,keydown"),
                ];
                page.put_with("view", "list-around", &around, |page| {
                    let props = [
                        val("count", "0"),
                        val("item-height", "26"),
                        val("selection", "single"),
                        val("columns", COLUMNS),
                        val("class", "w-full flex-1 min-h-0"),
                    ];
                    page.put("list-view", "list", &props);
                });
                page.view("map-around", &format!("{MAP} {MAP_NEXT}"), |page| {
                    let map = [
                        val("class", "relative w-full h-full overflow-clip"),
                        val(
                            "events",
                            "resize,pointermove,pointerleave,pointerdown,dblclick,keydown",
                        ),
                        val("aria-label", "Map of files"),
                        flag("focusable"),
                    ];
                    page.put_with("view", "map", &map, |page| {
                        for id in ["map-picture", "map-labels", "map-marks"] {
                            page.view(id, "absolute inset-0 pointer-events-none", |_| ());
                        }
                    });
                });
            });
        });
        let class = "w-full shrink-0 px-status py-1.5 pb-safe-or-1.5 skin-status-bar";
        page.view("foot", class, |_| ());
    });
}

/// Show one of the two pages, and what someone wants to see of the results.
pub fn show(is_result: bool, view: View, page: &mut Page) {
    let mut show = |kind: &str, id: &str, class: &str, is_there: bool| {
        let class = if is_there { class } else { "hidden" };
        page.patch(kind, id, &[val("class", class)]);
    };
    show("scroll-view", "start-scroll", START, !is_result);
    show("view", "result", RESULT, is_result);
    show("view", "list-around", LIST, view != View::Map);
    let next = if view == View::Map { "" } else { MAP_NEXT };
    let map = format!("{MAP} {next}");
    show("view", "map-around", &map, view != View::List);
}

// -- Menus and the toolbar --------------------------------------------------------

pub fn menus(app: &App, state: Option<&State>) -> Vec<Part> {
    let menus = MENUS.iter().map(|(title, items)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with("menu-item", id, &byo_kit::bar::title(title), |page| {
                for (i, (name, label, keys)) in items.iter().enumerate() {
                    if *name == "-" {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("line-{title}-{i}"), &line);
                        continue;
                    }
                    let mut props = vec![val("label", app.label(name).unwrap_or(*label))];
                    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                    props.extend(byo_kit::bar::standard(title, name));
                    if let Some(view) = View::parse(name) {
                        props.push(val("type", "radio"));
                        flag_if(&mut props, "checked", view == app.view);
                    }
                    flag_if(&mut props, "disabled", !app.can(state, name));
                    page.put("menu-item", &format!("menu-{name}"), &props);
                }
            });
        })
    });
    menus.collect()
}

pub fn bar(app: &App, state: Option<&State>) -> Vec<Part> {
    let button = |name: &str, icon: &str, more: &[Prop]| {
        let mut props = vec![
            val("name", name),
            val("label", label_of(name)),
            val("icon", icon),
        ];
        flag_if(&mut props, "disabled", !app.can(state, name));
        props.extend_from_slice(more);
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let (title, detail) = match state {
        Some(state) => {
            let tree = &state.tree;
            let sums = tree.sums(app.zoom);
            let detail = format!(
                "{} · {}",
                words::size(sums.size(app.measure())),
                words::files(sums.files)
            );
            (app.title_of(tree, app.zoom), detail)
        }
        None => ("Disk Usage".to_owned(), String::new()),
    };
    let title = Part::new("toolbar-item", "title", |id, page| {
        let props = [val("label", "Title"), flag("flexible"), flag("always")];
        page.put_with("toolbar-item", id, &props, |page| {
            page.view("title-both", "min-w-0 flex-col", |page| {
                let class = "text-sm font-semibold text-fg truncate";
                page.text("title-name", &title, class);
                if !detail.is_empty() {
                    page.text("title-detail", &detail, "text-xs text-fg-muted truncate");
                }
            });
        });
    });
    let Some(state) = state else {
        return vec![title, button("folder", FOLDER, &[])];
    };
    let views = Part::new("button-group", "views", |id, page| {
        let props = [val("name", "views"), val("label", "View")];
        page.put_with("button-group", id, &props, |page| {
            let icons = [
                "sf:rectangle.split.2x1 fd:view-split-left-right",
                "sf:square.grid.2x2 fd:view-grid",
                "sf:list.bullet.indent fd:view-list-tree",
            ];
            for ((view, name), icon) in View::ALL.into_iter().zip(icons) {
                let mut props = vec![val("label", label_of(name)), val("icon", icon)];
                flag_if(&mut props, "selected", view == app.view);
                page.put("button", &format!("do-{name}"), &props);
            }
        });
    });
    let run = match state.is_over {
        true => button("again", REFRESH, &[]),
        false => button("stop", STOP, &[]),
    };
    vec![
        split::toggle("split"),
        button("out", ZOOM_OUT, &[]),
        title,
        run,
        button("scan", DISK, &[flag("hidden")]),
        button("look", "sf:eye fd:view-preview", &[]),
        button("show", FOLDER, &[]),
        button("trash", "sf:trash fd:edit-delete", &[]),
        views,
    ]
}

// -- The first page ---------------------------------------------------------------

pub fn start(volumes: Option<&[Volume]>) -> Vec<Part> {
    let home = byo_kit::folders::home();
    let volumes = Part::new("form-group", "volumes", |id, page| {
        form::card(id, "Volumes", page, |page| match volumes {
            None => form::row("no-volumes", "Loading…", "", page, |_| ()),
            Some([]) => form::row("no-volumes", "No volumes found", "", page, |_| ()),
            Some(all) => {
                for (i, volume) in all.iter().enumerate() {
                    volume_row(i, volume, page);
                }
            }
        });
    });
    let folders = Part::new("form-group", "folders", |id, page| {
        form::card(id, "Folders", page, |page| {
            let most = if device::is_phone() { 26 } else { 60 };
            let note = shorten(&plain(&home.to_string_lossy()), most);
            let icon = "sf:house fd:user-home";
            form::row_with_icon("home", icon, "Home", &note, page, |page| {
                page.put("button", "do-home", &[val("label", "Scan")]);
            });
            form::row_with_icon("other", FOLDER, "Other folder", "", page, |page| {
                page.put("button", "do-folder-2", &[val("label", "Choose…")]);
            });
        });
    });
    vec![volumes, folders]
}

fn volume_row(index: usize, volume: &Volume, page: &mut Page) {
    let id = format!("volume{index}");
    let note = format!(
        "{} available of {}",
        words::size(volume.available),
        words::size(volume.total)
    );
    let icon = if volume.is_removable { STICK } else { DISK };
    form::row_with_icon(&id, icon, &plain(&volume.name), &note, page, |page| {
        // On a phone, the numbers need the space.
        if !device::is_phone() {
            let bar = [
                val("value", volume.used().to_string()),
                val("max", volume.total.to_string()),
                val("class", "w-36"),
            ];
            page.put("progress-bar", &format!("{id}-used"), &bar);
        }
        let button = [val("label", "Scan")];
        page.put("button", &format!("volume-{index}"), &button);
    });
}

// -- The results ------------------------------------------------------------------

/// How far a scan is, or what one should know about it
pub fn top(app: &App, state: &State) -> Vec<Part> {
    let mut all = Vec::new();
    if !state.is_over {
        let sums = state.tree.sums(ROOT);
        let detail = format!(
            "{} · {}",
            words::files(sums.files),
            words::size(sums.allocated)
        );
        let name = app.title_of(&state.tree, ROOT);
        let mut props = vec![
            val("label", format!("Scanning “{name}”")),
            val("detail", detail),
            val("class", "w-full"),
        ];
        if let Some(total) = app.expected(&state.tree) {
            props.push(val("value", sums.allocated.min(total).to_string()));
            props.push(val("max", total.to_string()));
        }
        let class = "w-full px-4 py-3 border-b border-line-faint";
        all.push(Part::new("view", "progress-around", |id, page| {
            page.view(id, class, |page| {
                page.put("progress-bar", "progress", &props)
            });
        }));
        return all;
    }
    let mut note = |id: &str, icon: &str, text: &str| {
        let class = "w-full px-4 py-2 flex-row items-center gap-2 border-b border-line-faint";
        all.push(Part::new("view", id, |id, page| {
            page.view(id, class, |page| {
                let icon = [
                    val("name", icon),
                    val("size", "16"),
                    val("class", "shrink-0"),
                ];
                page.put("icon", &format!("{id}-icon"), &icon);
                let class = "text-sm text-fg flex-1 min-w-0";
                page.text(&format!("{id}-text"), text, class);
            });
        }));
    };
    let warning = "sf:exclamationmark.triangle fd:dialog-warning";
    if state.tree.is(ROOT, UNREADABLE) {
        let name = app.title_of(&state.tree, ROOT);
        note("unread", warning, &format!("“{name}” couldn’t be read."));
    } else if state.tree.has_unreadable(ROOT) {
        let text = "Some folders couldn’t be read, so their sizes are missing.";
        note("unread", warning, text);
    }
    if state.is_partial {
        note(
            "partial",
            warning,
            "The scan was stopped, so sizes are incomplete.",
        );
    }
    if !app.notice.is_empty() {
        note(
            "notice",
            "sf:info.circle fd:dialog-information",
            &app.notice,
        );
    }
    all
}

/// Why something has no size, or no content
fn note(tree: &Tree, id: Id) -> &'static str {
    let notes = [
        (UNREADABLE, "Can’t be read"),
        (ELSEWHERE, "Other volume"),
        (TWICE, "Counted elsewhere"),
        (CLOUD, "In the cloud"),
        (WAITING, "Not scanned"),
        (SYMLINK, "Link"),
    ];
    let found = notes.iter().find(|(flag, _)| tree.is(id, *flag));
    match found {
        Some((_, text)) => text,
        // Another name of the same file has the size.
        None if tree.is(id, HARD) && tree.sums(id).length == 0 => "Counted elsewhere",
        None => "",
    }
}

fn icon_of(tree: &Tree, id: Id) -> String {
    let kind = match tree.is_folder(id) {
        true => types::FOLDER,
        false => types::by_name(&String::from_utf8_lossy(tree.name(id))).unwrap_or(types::UNKNOWN),
    };
    format!("mime:{kind}")
}

/// One in the list
pub fn row(app: &App, state: &State, index: usize) -> Option<Part> {
    let Row { id, depth } = *app.rows.get(index)?;
    let tree = &state.tree;
    let (measure, is_selected) = (app.measure(), app.chosen == Some(id));
    let selected = |class: &str| match is_selected {
        true => format!("{class} {class}-selected"),
        false => class.to_owned(),
    };
    let sums = tree.sums(id);
    let size = sums.size(measure);
    let part = match tree.parent(id) {
        Some(parent) => words::share(size, tree.size(parent, measure)),
        None => 1.0,
    };
    let is_faint = app.only.is_some_and(|kind| !tree.has_kind(id, kind));
    let faint = if is_faint { "opacity-40" } else { "" };
    let detail = selected("skin-list-detail-label");
    let place = [val("index", index.to_string())];
    Some(Part::new(
        "list-item",
        format!("row{index}"),
        |row, page| {
            page.put_with("list-item", row, &place, |page| {
                let cell = |page: &mut Page, name: &str, text: &str| {
                    let class = format!("text-xs whitespace-nowrap {detail} {faint}");
                    page.slot(name, |page| {
                        page.text(&format!("{row}-{name}"), text, &class)
                    });
                };
                page.slot("name", |page| {
                    let class = format!("w-full min-w-0 flex-row items-center gap-1.5 {faint}");
                    page.view(&format!("{row}-m"), &class, |page| {
                        let space = [
                            val("class", "shrink-0"),
                            val("width", indent(depth).to_string()),
                        ];
                        page.put("view", &format!("{row}-d"), &space);
                        let is_open = app.open.contains(&id);
                        let can_open = tree.has_children(id);
                        page.row_button(&format!("turn-{index}"), can_open.then_some(is_open));
                        let icon = [
                            val("name", icon_of(tree, id)),
                            val("size", "16"),
                            val("class", "shrink-0"),
                        ];
                        page.put("icon", &format!("{row}-i"), &icon);
                        let class =
                            format!("text-sm truncate min-w-0 {}", selected("skin-list-label"));
                        page.text(&format!("{row}-n"), &app.title_of(tree, id), &class);
                        let text = note(tree, id);
                        if !text.is_empty() {
                            let class = format!("text-xs whitespace-nowrap {detail}");
                            page.text(&format!("{row}-w"), text, &class);
                        }
                    });
                });
                cell(page, "size", &words::size(size));
                page.slot("share", |page| {
                    let class = format!("w-full flex-row items-center gap-2 {faint}");
                    page.view(&format!("{row}-s"), &class, |page| {
                        let class = "flex-1 h-1.5 rounded-full bg-control overflow-clip";
                        page.view(&format!("{row}-t"), class, |page| {
                            let props = [
                                val("class", "h-full rounded-full bg-accent"),
                                val("width", format!("{:.1}%", part * 100.0)),
                            ];
                            page.put("view", &format!("{row}-b"), &props);
                        });
                        let class =
                            format!("text-xs w-11 shrink-0 text-right whitespace-nowrap {detail}");
                        page.text(&format!("{row}-p"), &words::percent(part), &class);
                    });
                });
                let files = match tree.is_folder(id) {
                    true => words::number(sums.files),
                    false => String::new(),
                };
                cell(page, "files", &files);
            });
        },
    ))
}

/// How far a row is to the right. Those that are far down get less for each level, as their names need
/// space, too.
fn indent(depth: u16) -> u16 {
    const WIDE: u16 = 8;
    depth.min(WIDE) * 14 + depth.saturating_sub(WIDE).min(40) * 4
}

pub fn sort_props(sort: Sort, is_down: bool) -> [Prop; 2] {
    let down = match is_down {
        true => flag("descending"),
        false => Prop::remove("descending"),
    };
    [val("sort", sort.name()), down]
}

/// The kinds of files with their colors, those that take the most space first
pub fn kinds(app: &App, chosen: Option<Kind>) -> Vec<Part> {
    let measure = app.measure();
    let items = app.kinds.iter().enumerate();
    let items = items.map(|(i, (kind, sums))| {
        let detail = format!(
            "{} · {}",
            words::size(sums.size(measure)),
            words::files(sums.files)
        );
        let mut props = vec![
            val("index", i.to_string()),
            val("label", kind.label()),
            val("detail", detail),
        ];
        flag_if(&mut props, "highlighted", chosen == Some(*kind));
        let class = format!("w-3 h-3 shrink-0 rounded-full {}", kind.color().1);
        Part::new(
            "source-item",
            format!("kind-{}", *kind as usize),
            |id, page| {
                page.put_with("source-item", id, &props, |page| {
                    page.slot("start", |page| {
                        page.view(&format!("{id}-color"), &class, |_| ());
                    });
                });
            },
        )
    });
    items.collect()
}

/// The line at the bottom
pub fn foot(app: &App, state: &State) -> Vec<Part> {
    let tree = &state.tree;
    let what = app.hovered.map(|h| (h.node, h.look));
    let what = what.or_else(|| app.chosen.map(|id| (id, Look::File)));
    let what = what.filter(|(id, _)| tree.is_there(*id));
    let (path, size) = match what {
        Some((id, look)) => {
            let path = shorten(&tree.path(id).to_string_lossy(), 110);
            match look {
                Look::Rest => (format!("Small files in {path}"), String::new()),
                _ => (path, words::size(tree.size(id, app.measure()))),
            }
        }
        None => (String::new(), String::new()),
    };
    vec![Part::new("view", "status", |id, page| {
        let class = "w-full flex-row items-center gap-3 skin-status-field";
        page.view(id, class, |page| {
            let class = "flex-1 min-w-0 text-xs text-fg-muted truncate";
            page.text("status-path", &path, class);
            page.text(
                "status-size",
                &size,
                "shrink-0 text-xs text-fg whitespace-nowrap",
            );
        });
    })]
}

// -- The map ----------------------------------------------------------------------

fn place(rect: &Rect) -> [Prop; 4] {
    let show = |n: f32| format!("{n:.1}");
    [
        val("left", show(rect.left)),
        val("top", show(rect.top)),
        val("width", show(rect.width())),
        val("height", show(rect.height())),
    ]
}

pub fn labels(labels: &[Label], only: Option<Kind>) -> Vec<Part> {
    let all = labels.iter().enumerate().map(|(i, label)| {
        let is_other = only.is_some() && only != label.kind;
        // The colors of kinds are the same in light and dark.
        let (class, name, size) = match (label.kind, is_other) {
            (None, _) => (
                "absolute flex-row items-start justify-between gap-2 px-1.5 overflow-clip",
                "text-xs font-semibold text-fg truncate min-w-0",
                "text-xs text-fg-muted whitespace-nowrap shrink-0",
            ),
            (Some(_), false) => (
                "absolute flex-col px-1.5 py-1 overflow-clip",
                "text-xs font-medium text-black/80 truncate max-w-full",
                "text-xs text-black/60 truncate max-w-full",
            ),
            (Some(_), true) => (
                "absolute flex-col px-1.5 py-1 overflow-clip",
                "text-xs text-fg-faint truncate max-w-full",
                "text-xs text-fg-faint truncate max-w-full",
            ),
        };
        let mut props = vec![val("class", class)];
        props.extend(place(&label.rect));
        Part::new("view", format!("label{i}"), |id, page| {
            page.put_with("view", id, &props, |page| {
                page.text(&format!("{id}-name"), &label.name, name);
                if !label.size.is_empty() {
                    page.text(&format!("{id}-size"), &label.size, size);
                }
            });
        })
    });
    all.collect()
}

/// What is around the file below the pointer, and around the one that is chosen
pub fn marks(hovered: Option<Rect>, chosen: Option<Rect>) -> Vec<Part> {
    let mark = |id: &str, rect: Rect, outside: &'static str, inside: &'static str| {
        let mut props = vec![val("class", outside)];
        props.extend(place(&rect));
        Part::new("view", id, |id, page| {
            page.put_with("view", id, &props, |page| {
                page.view(&format!("{id}-in"), inside, |_| ());
            });
        })
    };
    let hovered = hovered.map(|rect| {
        let outside = "absolute border border-white/80";
        mark("mark-hovered", rect, outside, "w-full h-full bg-white/15")
    });
    // It can be seen on any color.
    let chosen = chosen.map(|rect| {
        let outside = "absolute border-2 border-white";
        mark(
            "mark-chosen",
            rect,
            outside,
            "w-full h-full border border-black/70",
        )
    });
    hovered.into_iter().chain(chosen).collect()
}

/// The window for Quick Look
pub fn look(name: &str, path: &str, is_new: bool, page: &mut Page) {
    if is_new {
        let window = [
            val("title", name),
            val("app-id", APP),
            val("parent", "w"),
            val("width", "720"),
            val("height", "540"),
            val("min-width", "240"),
            val("min-height", "180"),
        ];
        page.put_with("app-window", "look", &window, |page| {
            let body = [
                val(
                    "class",
                    "w-full h-full skin-window-content rounded-b-concentric overflow-clip",
                ),
                val("events", "keydown"),
                flag("focusable"),
            ];
            page.put("view", "look-body", &body);
        });
    } else {
        page.patch("app-window", "look", &[val("title", name)]);
    }
    page.patch_with("view", "look-body", |page| {
        let preview = [
            val("path", path),
            val("class", "w-full h-full"),
            flag("autoplay"),
        ];
        page.put("file-preview", "look-file", &preview);
    });
}

/// How a size is meant, for the settings
pub fn measure_of(value: &str) -> Measure {
    match value {
        "file" => Measure::Length,
        _ => Measure::Allocated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phone_has_only_the_numbers() {
        let volumes = [Volume {
            name: "System".to_owned(),
            path: "/".into(),
            total: 100,
            available: 40,
            is_removable: false,
        }];
        let has_bar = || {
            let mut page = Page::new(());
            start(Some(&volumes))
                .into_iter()
                .for_each(|p| p.draw(&mut page));
            String::from_utf8_lossy(&page.commands).contains("progress-bar")
        };
        assert!(has_bar());
        device::set(true);
        assert!(!has_bar());
    }

    #[test]
    fn levels() {
        assert_eq!([0, 1, 8, 9, 1000].map(indent), [0, 14, 112, 116, 272]);
    }

    #[test]
    fn menus_are_complete() {
        for name in POPUP.iter().filter(|n| **n != "-") {
            assert!(!label_of(name).is_empty(), "{name}");
        }
        for (_, name) in View::ALL {
            assert!(!label_of(name).is_empty(), "{name}");
        }
        assert_eq!(plain("a\nb"), "a\u{fffd}b");
    }
}

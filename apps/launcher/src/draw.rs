//! What it looks like.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, cut, flag_if};

use crate::place::Side;
use crate::{Does, Found, Item, Launcher, Object, is, local, text};

/// How much space the dock takes at the bottom of the screen.
pub const HEIGHT: u32 = 84;

const ICON: &str = "w-11 h-11 rounded-lg";

/// What the dock is in. It is as large as the screen, so its size is also that.
fn bar_class(side: Side) -> String {
    let at = match side {
        Side::Bottom => "items-center justify-end pb-2",
        Side::Left => "items-start justify-center pl-2",
        Side::Right => "items-end justify-center pr-2",
    };
    format!("absolute left-0 top-0 w-full h-full flex-col {at} pointer-events-none")
}

fn dock_class(side: Side) -> &'static str {
    match side.is_bottom() {
        true => "flex-row items-end gap-1",
        false => "flex-col items-center gap-1",
    }
}

fn glass_class(side: Side, is_bare: bool) -> String {
    // As large as it is with a background, so that nothing moves
    let look = if is_bare { "p-1.5" } else { "skin-dock" };
    format!("{} pointer-events-auto {look}", dock_class(side))
}

/// Everything that is always there. The dock is in front of windows, and what is above it is
/// for the names of apps.
pub fn frame(page: &mut Page) {
    let side = Side::default();
    let props = [
        val("order", "550000"),
        val("class", bar_class(side)),
        val("events", "resize"),
    ];
    page.put_with("view", "bar", &props, |page| {
        let events = "dragover, pointerdown, pointerenter, pointerleave";
        let glass = [
            val("class", glass_class(side, false)),
            val("events", events),
        ];
        page.put_with("layer", "glass", &glass, |page| {
            page.view("dock", dock_class(side), |_| ());
        });
    });
}

/// Put the dock at another side, or out of the way.
pub fn bar(side: Side, is_bare: bool, moved: &[Prop], page: &mut Page) {
    let mut props = vec![val("class", bar_class(side))];
    props.extend(moved.iter().cloned());
    page.patch("view", "bar", &props);
    page.patch(
        "layer",
        "glass",
        &[val("class", glass_class(side, is_bare))],
    );
    page.patch("view", "dock", &[val("class", dock_class(side))]);
}

/// What brings the dock back if the pointer goes there
pub fn edge(side: Side, page: &mut Page) {
    let at = match side {
        Side::Bottom => "left-0 bottom-0 w-full h-[3px]",
        Side::Left => "left-0 top-0 w-[3px] h-full",
        Side::Right => "right-0 top-0 w-[3px] h-full",
    };
    let props = [
        val("order", "700000"),
        val("class", format!("absolute {at}")),
        val("events", "pointerenter, pointerleave, pointerdown"),
    ];
    page.put("view", "edge", &props);
}

/// The window daemon draws a minimized window in the dock, and this is what is over it, with the
/// icon of its app in a corner.
pub fn cover(number: usize, area: [f64; 4], icon: Option<&str>, moved: &[Prop]) -> Part {
    let [x, y, width, height] = area;
    Part::new("view", format!("cover-{number}"), |id, page| {
        let mut props = vec![
            val("class", "absolute"),
            val("left", format!("{x}")),
            val("top", format!("{y}")),
            val("width", format!("{width}")),
            val("height", format!("{height}")),
            val("events", "click, pointerdown, pointerenter, pointerleave"),
        ];
        props.extend(moved.iter().cloned());
        page.put_with("view", id, &props, |page| {
            if let Some(icon) = icon.filter(|icon| !icon.is_empty()) {
                let class = "absolute right-[-4px] bottom-[-4px] w-5 h-5 pointer-events-none";
                let props = [val("class", class), val("background-image", icon)];
                page.put("view", &format!("{id}-icon"), &props);
            }
        });
    })
}

/// Between two parts of the dock
fn line(id: &str, side: Side, page: &mut Page) {
    let class = match side.is_bottom() {
        true => "w-px h-10 mx-1 mb-3 skin-separator",
        false => "h-px w-10 my-1 skin-separator",
    };
    page.view(id, class, |_| ());
}

fn icon(id: &str, object: Option<&Object>, class: &str, page: &mut Page) {
    let mut props = vec![val("class", class)];
    match object.map(|o| text(o, "icon")).filter(|i| !i.is_empty()) {
        Some(icon) => props.push(val("background-image", icon)),
        None => props[0] = val("class", format!("{class} bg-control")),
    }
    page.put("view", id, &props);
}

pub fn dock(launcher: &mut Launcher, items: &[Item], minis: &[(usize, String)]) -> Vec<Part> {
    let side = launcher.place.side;
    let mut parts = vec![Part::new("view", "all", |id, page| {
        let class = "flex-col items-center p-1 gap-1 skin-dock-item";
        let props = [val("class", class), val("events", "click")];
        page.put_with("view", id, &props, |page| {
            let class = format!(
                "{ICON} bg-control flex-row flex-wrap items-center \
                                 justify-center content-center gap-1 p-2"
            );
            page.view("all-icon", &class, |page| {
                for i in 0..9 {
                    page.view(
                        &format!("all-{i}"),
                        "w-1.5 h-1.5 rounded-full rounded-always bg-fg-muted",
                        |_| (),
                    );
                }
            });
            page.view("all-dot", "w-1 h-1", |_| ());
        });
    })];
    let mut was_kept = true;
    for item in items {
        if was_kept && !item.is_kept {
            was_kept = false;
            parts.push(Part::new("view", "line", |id, page| line(id, side, page)));
        }
        let number = launcher.number(&item.app);
        let app = launcher.app(&item.app).filter(|_| item.is_known);
        let windows = item.windows.iter().filter_map(|w| launcher.tree.get(w));
        let windows: Vec<&Object> = windows.collect();
        let is_active = windows.iter().any(|w| is(w, "active"));
        // Some go on without windows.
        let runs = !windows.is_empty() || app.is_some_and(|a| is(a, "running"));
        let dot = match (runs, is_active) {
            (false, _) => "",
            (_, true) => "bg-accent",
            _ => "bg-fg-muted",
        };
        // Windows may have one if the app isn't known, as those of Wine do.
        let with_icon = |o: &&&Object| !text(o, "icon").is_empty();
        let pictured = app.iter().chain(&windows).find(with_icon).copied();
        let is_hovered = launcher.hovered == Some(number);
        let name = match (app, windows.first()) {
            (Some(app), _) => text(app, "name"),
            (None, Some(window)) if item.app.is_empty() => text(window, "title"),
            _ => &item.app,
        };
        let progress = launcher.progress(app, &item.app);
        let is_starting = app.is_some_and(|a| is(a, "starting"));
        parts.push(Part::new("view", format!("app-{number}"), |id, page| {
            let class = "relative flex-col items-center p-1 gap-1 skin-dock-item";
            let events = "click, auxclick, pointerdown, pointerenter, pointerleave, dragover";
            let props = [val("class", class), val("events", events)];
            page.put_with("view", id, &props, |page| {
                let look = if is_starting {
                    "opacity-40"
                } else {
                    "opacity-100"
                };
                let class = format!("{ICON} transition-opacity duration-500 {look}");
                icon(&format!("{id}-icon"), pictured, &class, page);
                let class = format!("w-1 h-1 rounded-full rounded-always {dot}");
                page.view(&format!("{id}-dot"), &class, |_| ());
                if let Some(share) = progress {
                    let class = "absolute left-[8px] bottom-[14px] w-[36px] h-[6px] rounded-full \
                                 overflow-hidden bg-surface border border-line shadow";
                    page.view(&format!("{id}-far"), class, |page| {
                        let props = [
                            val("class", "h-full rounded-full bg-accent"),
                            val("width", format!("{:.0}%", share * 100.0)),
                        ];
                        page.put("view", &format!("{id}-done"), &props);
                    });
                }
                tip(id, name, is_hovered, side, page);
            });
        }));
    }
    if !launcher.stacks.is_empty() || !minis.is_empty() {
        parts.push(Part::new("view", "stack-line", |id, page| {
            line(id, side, page)
        }));
        for (number, window) in minis {
            let title = launcher.tree.get(window).map_or("", |w| text(w, "title"));
            let is_hovered = launcher.hovered_mini == Some(*number);
            parts.push(Part::new("view", format!("mini-{number}"), |id, page| {
                // Only the space for it
                let width = if side.is_bottom() {
                    "w-[76px]"
                } else {
                    "w-[52px]"
                };
                page.view(id, &format!("relative {width} h-[60px]"), |page| {
                    tip(id, title, is_hovered, side, page);
                });
            }));
        }
        for (i, path) in launcher.stacks.iter().enumerate() {
            let is_hovered = launcher.hovered_stack == Some(i);
            let is_open = launcher.stack == Some(i);
            parts.push(stack(i, path, is_hovered, is_open, side));
        }
    }
    parts
}

/// What everything that opens above the dock looks like
const PANEL: &str = "overflow-clip skin-launcher";

/// The kinds of apps: a name, an icon, and the categories that they have in their files
pub const KINDS: [(&str, &str, &[&str]); 9] = [
    ("All apps", "sf:square.grid.2x2.fill", &[]),
    ("Internet", "sf:globe", &["Network"]),
    ("Office", "sf:doc.text.fill", &["Office"]),
    ("Graphics", "sf:paintbrush.fill", &["Graphics"]),
    (
        "Sound and video",
        "sf:music.note",
        &["AudioVideo", "Audio", "Video"],
    ),
    ("Development", "sf:hammer.fill", &["Development"]),
    ("Games", "sf:gamecontroller.fill", &["Game"]),
    ("Learning", "sf:book.fill", &["Education", "Science"]),
    (
        "Tools",
        "sf:gearshape.fill",
        &["Utility", "System", "Settings"],
    ),
];

/// The menu with all apps, where one can search
pub fn screen(launcher: &Launcher, page: &mut Page) {
    let side = launcher.place.side.space();
    let props = [
        launcher.panel_order(),
        val(
            "class",
            format!(
                "absolute left-0 top-0 w-full h-full flex-col {}",
                match launcher.place.side {
                    Side::Bottom =>
                        format!("items-center justify-end px-2 pt-10 pb-[{}px]", HEIGHT + 6),
                    Side::Left =>
                        format!("items-start justify-center py-10 pl-[{}px] pr-2", side + 6),
                    Side::Right =>
                        format!("items-end justify-center py-10 pr-[{}px] pl-2", side + 6),
                }
            ),
        ),
        val("events", "pointerdown, keydown"),
        // What had the focus has it again afterwards.
        flag("focus-over"),
    ];
    let class = format!("w-[720px] max-w-full h-[540px] max-h-full flex-col {PANEL}");
    page.put_with("view", "screen", &props, |page| {
        let menu = [val("class", class), val("events", "pointerdown")];
        page.put_with("view", "start", &menu, |page| {
            page.view("start-top", "w-full shrink-0 p-3", |page| {
                let props = [
                    val("placeholder", "Search"),
                    val("spelling", "off"),
                    val("events", "input"),
                    val("class", "w-full rounded-concentric"),
                ];
                page.put("text-field", "query", &props);
            });
            page.view("start-body", "w-full flex-1 min-h-0 flex-row", |page| {
                let class = "w-44 shrink-0 h-full flex-col gap-0.5 px-3 overflow-y-scroll \
                             hidden sm:flex";
                page.view("side", class, |_| ());
                page.view("start-main", "flex-1 min-w-0 h-full flex-col", |page| {
                    page.view("results", "hidden", |_| ());
                    page.view("often", "hidden", |_| ());
                    let count = launcher.shown_apps().len();
                    page.put("grid-view", "grid", &grid_props(count, false));
                });
            });
            let class = "w-full shrink-0 flex-row items-center gap-1 px-3 py-2 border-t \
                         border-line-faint";
            page.view("start-foot", class, |page| {
                page.put(
                    "icon",
                    "me-icon",
                    &[val("name", "sf:person.fill"), val("size", "20")],
                );
                page.text("me", &launcher.user, "text-sm text-fg pl-1");
                page.view("foot-space", "flex-1", |_| ());
                if launcher.system().is_some() {
                    for (name, icon) in [("settings", "sf:gearshape.fill"), ("power", "sf:power")] {
                        let props = [
                            val("class", "p-1.5 rounded-lg hover:bg-hover"),
                            val("events", "click"),
                        ];
                        page.put_with("view", &format!("foot-{name}"), &props, |page| {
                            let props = [val("name", icon), val("size", "20")];
                            page.put("icon", &format!("foot-{name}-icon"), &props);
                        });
                    }
                }
            });
        });
    });
}

/// Kinds of apps, and folders
pub fn side(launcher: &Launcher) -> Vec<Part> {
    let mut parts = Vec::new();
    for (i, (name, icon, _)) in KINDS.iter().enumerate() {
        if i > 0 && launcher.of_kind(i).is_empty() {
            continue;
        }
        let is_chosen = launcher.kind == i && launcher.query.trim().is_empty();
        parts.push(Part::new("view", format!("kind-{i}"), |id, page| {
            let icon = |page: &mut Page| {
                let props = [val("name", *icon), val("size", "20")];
                page.put("icon", &format!("{id}-icon"), &props);
            };
            row(id, name, is_chosen, icon, page);
        }));
    }
    parts.push(Part::new("view", "side-line", |id, page| {
        page.view(id, "w-full h-px my-1.5 shrink-0 bg-line-faint", |_| ());
    }));
    for (i, path) in launcher.places.iter().enumerate() {
        let name = file_name(path);
        parts.push(Part::new("view", format!("place-{i}"), |id, page| {
            let icon = |page: &mut Page| {
                let props = [val("path", path.to_string_lossy()), val("size", "20")];
                page.put("file-icon", &format!("{id}-icon"), &props);
            };
            row(id, &name, false, icon, page);
        }));
    }
    parts
}

pub fn file_name(path: &std::path::Path) -> String {
    if path == byo_kit::folders::home() {
        return "Home".into();
    }
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

fn row(id: &str, name: &str, is_chosen: bool, icon: impl FnOnce(&mut Page), page: &mut Page) {
    let look = if is_chosen {
        "bg-highlight"
    } else {
        "hover:bg-hover"
    };
    let class = format!("w-full h-8 shrink-0 flex-row items-center gap-2 px-2 rounded-lg {look}");
    let props = [val("class", class), val("events", "click")];
    page.put_with("view", id, &props, |page| {
        icon(page);
        let class = "text-sm text-fg whitespace-nowrap";
        page.text(&format!("{id}-name"), &cut(name, 18), class);
    });
}

fn grid_props(count: usize, is_hidden: bool) -> Vec<Prop> {
    let class = match is_hidden {
        true => "hidden",
        false => "w-full flex-1 min-h-0",
    };
    vec![
        val("count", count.to_string()),
        val("item-width", "104"),
        val("item-height", "104"),
        val("class", class),
    ]
}

/// Show the grid, or what was found.
pub fn choose(launcher: &Launcher, found: &[Found], page: &mut Page) {
    let has_query = !launcher.query.trim().is_empty();
    let class = match has_query {
        true => "w-full flex-1 min-h-0 flex-col px-3 overflow-y-scroll",
        false => "hidden",
    };
    page.patch("view", "results", &[val("class", class)]);
    let class = match launcher.often().is_empty() || launcher.kind != 0 || has_query {
        true => "hidden",
        false => "w-full shrink-0 flex-row px-3 pb-2 mb-2 border-b border-line-faint",
    };
    page.patch("view", "often", &[val("class", class)]);
    let count = launcher.shown_apps().len();
    page.patch("grid-view", "grid", &grid_props(count, has_query));
    // Text can't be hidden, but what it is in can.
    let shown = if has_query && found.is_empty() {
        "flex"
    } else {
        "hidden"
    };
    page.patch_with("view", "results", |page| {
        let class = format!("w-full p-6 {shown} flex-row justify-center");
        page.view("nothing", &class, |page| {
            page.text("nothing-text", "Nothing was found", "text-sm text-fg-muted");
        });
    });
}

/// The apps that are used the most
pub fn often(launcher: &Launcher) -> Vec<Part> {
    let apps = launcher.often().into_iter();
    let parts = apps.map(|app| {
        let name = format!("often-{}", local(&app.id));
        Part::new("view", name, |id, page| {
            let props = [
                val("class", "w-[104px] h-24 rounded-xl hover:bg-hover"),
                val("events", "click, pointerdown"),
            ];
            page.put_with("view", id, &props, |page| cell(id, app, page));
        })
    });
    parts.collect()
}

/// An icon with the name below it
fn cell(id: &str, app: &Object, page: &mut Page) {
    let class = "w-full h-full flex-col items-center justify-center gap-1.5 pointer-events-none";
    page.view(&format!("{id}-in"), class, |page| {
        icon(&format!("{id}-icon"), Some(app), "w-12 h-12 shrink-0", page);
        let class = "text-xs text-fg text-center whitespace-nowrap";
        page.text(&format!("{id}-name"), &cut(text(app, "name"), 15), class);
    });
}

/// Things to do, with whether they are checked. Those that do nothing are lines.
pub fn menu(
    at: &[Prop],
    seat: Option<&str>,
    all: &[(Option<Does>, String, bool)],
    page: &mut Page,
) {
    let mut props = at.to_vec();
    props.extend(seat.map(|s| val("seat", s)));
    page.put_with("popup", "menu", &props, |page| {
        let mut next = 0;
        for (i, (does, label, is_checked)) in all.iter().enumerate() {
            if does.is_none() {
                let props = [val("type", "separator")];
                page.put("menu-item", &format!("line-{i}"), &props);
                continue;
            }
            let mut props = vec![val("label", label.as_str())];
            flag_if(&mut props, "checked", *is_checked);
            page.put("menu-item", &format!("menu-{next}"), &props);
            next += 1;
        }
    });
}

pub fn grid(launcher: &Launcher) -> Vec<Part> {
    let (first, last) = launcher.range;
    let apps = launcher.shown_apps();
    let shown = apps.iter().enumerate().take(last).skip(first);
    let parts = shown.map(|(i, app)| {
        // By the app, as another one would have a different icon
        let name = format!("cell-{}", local(&app.id));
        Part::new("list-item", name, |id, page| {
            let props = [val("index", i.to_string()), val("class", "px-1")];
            page.put_with("list-item", id, &props, |page| {
                // The list only cares about the first button.
                let props = [val("class", "w-full h-full"), val("events", "pointerdown")];
                let pick = format!("pick-{}", local(&app.id));
                page.put_with("view", &pick, &props, |page| cell(id, app, page));
            });
        })
    });
    parts.collect()
}

/// A folder in the dock
pub fn stack(
    number: usize,
    path: &std::path::Path,
    is_hovered: bool,
    is_open: bool,
    side: Side,
) -> Part {
    let name = match is_trash(path) {
        true => "Trash".to_owned(),
        false => file_name(path),
    };
    Part::new("view", format!("stack-{number}"), |id, page| {
        let class = "relative flex-col items-center p-1 gap-1 skin-dock-item";
        let events = "click, pointerdown, pointerenter, pointerleave, dragover";
        let props = [val("class", class), val("events", events)];
        page.put_with("view", id, &props, |page| {
            match is_trash(path) {
                true => {
                    let props = [
                        val("name", "fd:user-trash sf:trash.fill"),
                        val("size", "44"),
                    ];
                    page.put("icon", &format!("{id}-icon"), &props);
                }
                false => {
                    let props = [val("path", path.to_string_lossy()), val("size", "44")];
                    page.put("file-icon", &format!("{id}-icon"), &props);
                }
            }
            page.view(&format!("{id}-dot"), "w-1 h-1", |_| ());
            tip(id, &name, is_hovered && !is_open, side, page);
        });
    })
}

fn is_trash(path: &std::path::Path) -> bool {
    path == byo_kit::folders::trash_files()
}

/// What is in such a folder, next to the place in the dock where the pointer is. `length` is that of
/// the side of the screen that the dock is at.
pub fn open_stack(
    path: &std::path::Path,
    at: f64,
    length: f64,
    side: Side,
    order: Prop,
    page: &mut Page,
) {
    const WIDTH: f64 = 460.0;
    const TALL: f64 = 380.0;
    let own = if side.is_bottom() { WIDTH } else { TALL };
    let start = (at - own / 2.0).min(length - own - 8.0).max(8.0);
    let far = side.space() + 6;
    let place = match side {
        Side::Bottom => format!("left-[{start:.0}px] bottom-[{far}px]"),
        Side::Left => format!("left-[{far}px] top-[{start:.0}px]"),
        Side::Right => format!("right-[{far}px] top-[{start:.0}px]"),
    };
    let props = [
        order,
        val("class", "absolute left-0 top-0 w-full h-full"),
        val("events", "pointerdown, keydown"),
        flag("focus-over"),
    ];
    page.put_with("view", "stack", &props, |page| {
        let class =
            format!("absolute {place} w-[{WIDTH}px] h-[{TALL}px] max-w-full flex-col {PANEL}");
        let props = [val("class", class), val("events", "pointerdown")];
        page.put_with("view", "stack-panel", &props, |page| {
            let class = "w-full shrink-0 flex-row items-center justify-between pl-4 pr-3 py-2.5";
            page.view("stack-top", class, |page| {
                let name = if is_trash(path) {
                    "Trash".to_owned()
                } else {
                    file_name(path)
                };
                page.text("stack-name", &name, "text-sm font-semibold text-fg");
                let props = [val("label", "Open in Files"), val("size", "sm")];
                page.put("button", "stack-files", &props);
            });
            let mut files = vec![
                val("path", path.to_string_lossy()),
                val("view", "grid"),
                val("icon-size", "48"),
                val("class", "w-full flex-1 min-h-0"),
            ];
            files.extend(["multiple", "editable", "autofocus"].map(flag));
            if !is_trash(path) {
                // What came last is probably what someone is looking for.
                files.extend([val("sort", "modified"), flag("descending")]);
            }
            page.put("file-view", "stack-view", &files);
        });
    });
}

/// The name of something in the dock, next to it
fn tip(id: &str, name: &str, is_shown: bool, side: Side, page: &mut Page) {
    let shown = if is_shown { "flex" } else { "hidden" };
    let at = match side {
        Side::Bottom => "bottom-[62px] left-[-100px] right-[-100px] justify-center",
        Side::Left => "left-[62px] top-[10px] w-[252px] justify-start",
        Side::Right => "right-[62px] top-[10px] w-[252px] justify-end",
    };
    let class = format!("{shown} absolute {at} flex-row pointer-events-none");
    page.view(&format!("{id}-tip"), &class, |page| {
        let class = "px-2.5 py-1 skin-tooltip";
        page.view(&format!("{id}-tip-box"), class, |page| {
            let class = "text-sm text-fg whitespace-nowrap";
            page.text(&format!("{id}-name"), &cut(name, 34), class);
        });
    });
}

pub fn results(launcher: &Launcher, found: &[Found]) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut had_files = false;
    for (i, found) in found.iter().enumerate() {
        let (name, more) = match found {
            Found::App(id) => {
                let app = launcher.tree.get(id);
                let get = |name| app.map(|o| text(o, name)).unwrap_or_default();
                let more = [get("comment"), get("generic-name")];
                let more = more.into_iter().find(|t| !t.is_empty());
                (get("name").to_owned(), more.unwrap_or_default().to_owned())
            }
            Found::Window(id) => {
                let window = launcher.tree.get(id);
                let app = window.and_then(|w| launcher.app_of(w));
                let of = app.map_or("", |a| text(a, "name"));
                let title = window.map_or("", |w| text(w, "title"));
                (title.to_owned(), format!("Open window  {of}"))
            }
            Found::File(path, snippet) => {
                let folder = path.parent().map(place).unwrap_or_default();
                let more = match snippet.is_empty() {
                    true => folder,
                    false => format!("{folder}: {snippet}"),
                };
                (file_name(path), more)
            }
        };
        if matches!(found, Found::File(..)) && !std::mem::replace(&mut had_files, true) {
            parts.push(Part::new("view", "result-files", |id, page| {
                page.view(id, "w-full shrink-0 px-3 pt-3 pb-1", |page| {
                    let class = "text-xs font-semibold text-fg-muted";
                    page.text("result-files-t", "Files", class);
                });
            }));
        }
        parts.push(Part::new("view", format!("result-{i}"), |id, page| {
            let is_current = i == launcher.current;
            let look = if is_current { "skin-list-selected" } else { "" };
            let class = format!(
                "w-full shrink-0 flex-row items-center gap-3 px-3 py-1.5 rounded-xl {look}"
            );
            let props = [
                val("class", class),
                val("events", "click, pointerdown"),
                val("cursor", "pointer"),
            ];
            page.put_with("view", id, &props, |page| {
                let icon_id = format!("{id}-icon");
                match found {
                    Found::App(app) => {
                        icon(&icon_id, launcher.tree.get(app), "w-9 h-9 shrink-0", page);
                    }
                    Found::Window(window) => {
                        let app = launcher.tree.get(window);
                        let app = app.and_then(|w| launcher.app_of(w));
                        icon(&icon_id, app, "w-9 h-9 shrink-0", page);
                    }
                    Found::File(path, _) => {
                        let props = [val("path", path.to_string_lossy()), val("size", "36")];
                        page.put("file-icon", &icon_id, &props);
                    }
                }
                let class = "flex-col flex-1 min-w-0 overflow-clip";
                page.view(&format!("{id}-texts"), class, |page| {
                    let (name_skins, more_skins) = match is_current {
                        true => (
                            "skin-list-label skin-list-label-selected",
                            "skin-list-detail-label skin-list-detail-label-selected",
                        ),
                        false => ("skin-list-label", "skin-list-detail-label"),
                    };
                    let class = format!("text-sm whitespace-nowrap {name_skins}");
                    page.text(&format!("{id}-name"), &cut(&name, 60), &class);
                    let class = format!("text-xs whitespace-nowrap {more_skins}");
                    page.text(&format!("{id}-more"), &cut(&more, 80), &class);
                });
            });
        }));
    }
    parts
}

/// Where something is, as people say it
fn place(folder: &std::path::Path) -> String {
    match folder.strip_prefix(byo_kit::folders::home()) {
        Ok(inside) if inside.as_os_str().is_empty() => "Home".into(),
        Ok(inside) => inside.to_string_lossy().into_owned(),
        Err(_) => folder.to_string_lossy().into_owned(),
    }
}

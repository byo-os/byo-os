//! What the window looks like.

use byo::Prop;
use byo_kit::form;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, cut, flag_if};
use byo_kit::split::{self, Panes};

use crate::backend::Error;
use crate::engines::{Engine, Place, Status};
use crate::model::{
    Container, Details, Mount, Port, Row, State, ago, count, rows, safe, short, shown, size,
};
use crate::{APP, App, Health, Page as Which, Picked, Sheet, Tab, sheets};

/// Narrower windows have either the sidebar or what is next to it.
pub const NARROW: f64 = 700.0;

/// Tables have all of their columns from here on.
const WIDE: f64 = 900.0;

const ROW: u32 = 32;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub static MENUS: [(&str, &[Item]); 5] = [
    (
        "File",
        &[
            ("run", "Run Image…", "Ctrl+N"),
            ("pull", "Pull Image…", "Ctrl+Shift+P"),
            ("compose-open", "Open Compose File…", "Ctrl+O"),
            LINE,
            ("new-volume", "New Volume…", ""),
            ("new-network", "New Network…", ""),
            LINE,
            ("clean", "Clean Up…", ""),
            LINE,
            ("settings", "Settings…", "Ctrl+,"),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "Edit",
        &[
            ("find", "Find…", "Ctrl+F"),
            LINE,
            ("copy-name", "Copy Name", ""),
            ("copy-id", "Copy ID", ""),
            LINE,
            ("delete", "Delete", "Ctrl+Backspace"),
        ],
    ),
    (
        "Container",
        &[
            ("toggle", "Start", "Ctrl+Shift+S"),
            ("restart", "Restart", "Ctrl+Shift+R"),
            ("pause", "Pause", ""),
            ("kill", "Force Stop", ""),
            LINE,
            ("info", "Show Info", "Ctrl+I"),
            ("logs", "Show Logs", "Ctrl+L"),
            ("terminal", "Open Terminal", "Ctrl+T"),
            ("browse", "Open in Browser", "Ctrl+B"),
        ],
    ),
    (
        "Compose",
        &[("up", "Compose Up", ""), ("down", "Compose Down", "")],
    ),
    (
        "View",
        &[
            ("page-containers", "Containers", "Ctrl+1"),
            ("page-images", "Images", "Ctrl+2"),
            ("page-volumes", "Volumes", "Ctrl+3"),
            ("page-networks", "Networks", "Ctrl+4"),
            LINE,
            ("look", "Look for Engines", ""),
            LINE,
            ("toolbar", "Customize Toolbar…", ""),
        ],
    ),
];

/// The places in the sidebar, above the engines
pub const PAGES: [(Which, &str, &str, &str); 4] = [
    (
        Which::Containers,
        "containers",
        "Containers",
        "sf:shippingbox fd:package-x-generic",
    ),
    (
        Which::Images,
        "images",
        "Images",
        "sf:square.stack.3d.up fd:media-optical",
    ),
    (
        Which::Volumes,
        "volumes",
        "Volumes",
        "sf:externaldrive fd:drive-harddisk",
    ),
    (
        Which::Networks,
        "networks",
        "Networks",
        "sf:network fd:network-workgroup",
    ),
];

pub const TABS: [(Tab, &str, &str); 3] = [
    (Tab::Info, "info", "Info"),
    (Tab::Logs, "logs", "Logs"),
    (Tab::Terminal, "terminal", "Terminal"),
];

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Containers"),
        val("app-id", APP),
        val("width", "1060"),
        val("height", "660"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "380"),
        val("min-height", "400"),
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
                split::phone_bar(page, "w", "Containers");
                page.view("side-space", "w-full desktop:h-safe-top shrink-0", |_| ());
                let list = [
                    val("count", "0"),
                    val("focusable", "controls"),
                    val("class", "w-full flex-1 min-h-0"),
                ];
                page.put("source-list", "places", &list);
            };
            split::split(page, APP, 210, side, |page| {
                page.view("right", "w-full flex-1 min-h-0 flex-col", |page| {
                    let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0";
                    let bar = [val("name", APP), val("window", "w"), val("class", class)];
                    page.put("toolbar", "bar-top", &bar);
                    let around = [
                        val("class", STAGE),
                        // For the menu of the second button
                        val("events", "pointerdown"),
                    ];
                    page.put("view", "stage", &around);
                    page.view("terms", "hidden", |_| ());
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

const STAGE: &str = "w-full flex-1 min-h-0 flex-col gap-3 px-4 pt-1 pb-safe-or-4";
/// Above logs and terminals
const STAGE_ABOVE: &str = "w-full shrink-0 flex-col gap-3 px-4 pt-1 pb-3";
const TERMS: &str = "w-full flex-1 min-h-0 flex-col px-4 pb-safe-or-4";

/// Only if they are others now, as this is drawn again every other second.
fn patch(app: &mut App, kind: &str, id: &'static str, props: Vec<Prop>, page: &mut Page) {
    if app.drawn.fixed.get(id) != Some(&props) {
        page.patch(kind, id, &props);
        app.drawn.fixed.insert(id, props);
    }
}

pub fn all(app: &mut App, page: &mut Page) {
    let is_narrow = app.is_narrow();
    let panes = Panes::of(!is_narrow || app.shows_side, !is_narrow || !app.shows_side);
    split::show(page, panes);
    let props = navigation(app);
    patch(app, "navigation-view", "split", props, page);
    let (parts, props) = places(app);
    // The items have to be there before the list says which one is selected.
    app.drawn
        .places
        .update_in("source-list", "places", parts, page);
    patch(app, "source-list", "places", props, page);
    // While it slides away, it stays as it was.
    if panes != Panes::Sidebar {
        let parts = split::with_toggle(bar(app), panes);
        app.drawn.bar.update_in("toolbar", "bar-top", parts, page);
        let has_term = app.seen_term().is_some();
        let class = if has_term { STAGE_ABOVE } else { STAGE };
        patch(app, "view", "stage", vec![val("class", class)], page);
        let class = if has_term { TERMS } else { "hidden" };
        patch(app, "view", "terms", vec![val("class", class)], page);
        let parts = stage(app);
        app.drawn.stage.update("stage", parts, page);
        items(app, page);
    }
    let seen = app.seen_term().map(|t| t.n);
    let terms = app.terms.iter().map(|t| t.draw(Some(t.n) == seen));
    let terms = terms.collect();
    app.drawn.terms.update("terms", terms, page);
    let parts = match &app.sheet {
        Some(Sheet::Run(run)) => sheets::run(run, app.can.restart_policy),
        Some(Sheet::Clean(clean)) => sheets::clean(clean),
        _ => Vec::new(),
    };
    if !parts.is_empty() {
        app.drawn.sheet.update("sheet-body", parts, page);
    }
    let parts = menus(app);
    app.drawn.menus.update_in("menu", "bar", parts, page);
}

pub fn text(id: &str, text: &str, class: &str) -> Part {
    Part::new("text", id, |id, page| page.text(id, text, class))
}

/// How an engine is, in a word
fn status_of(app: &App, engine: &Engine, status: &Status) -> String {
    let is_current = app.current.as_ref() == Some(&engine.id);
    let word = match (is_current, &app.health, status) {
        (true, Health::Runs, _) => "Running",
        (true, Health::Connecting, _) => "Connecting…",
        (true, Health::Is(Error::Gone), _) => "Not running",
        (true, Health::Is(_), _) => "Unavailable",
        (_, _, Status::Runs) => "Running",
        (_, _, Status::Is(Error::Gone)) => "Not running",
        (_, _, Status::Is(_)) => "Unavailable",
        (_, _, Status::Unknown) => match engine.place {
            Place::Never(_) => "Not supported",
            _ => "",
        },
    };
    word.to_owned()
}

fn places(app: &App) -> (Vec<Part>, Vec<Prop>) {
    let mut all = Vec::new();
    let runs = app.health == Health::Runs;
    let counts = [
        app.containers.len(),
        app.images.len(),
        app.volumes.len(),
        app.networks.len(),
    ];
    for (i, ((_, name, label, icon), number)) in PAGES.iter().zip(counts).enumerate() {
        let mut props = vec![
            val("index", i.to_string()),
            val("icon", *icon),
            val("label", *label),
        ];
        props.extend(runs.then(|| val("count", number.to_string())));
        all.push(Part::new(
            "source-item",
            format!("place-{name}"),
            |id, page| {
                page.put("source-item", id, &props);
            },
        ));
    }
    if !app.engines.is_empty() {
        all.push(Part::new("source-item", "place-engines", |id, page| {
            let props = [
                val("index", PAGES.len().to_string()),
                flag("heading"),
                val("label", "Engines"),
            ];
            page.put("source-item", id, &props);
        }));
    }
    let mut selected = PAGES.iter().position(|(which, ..)| *which == app.page);
    for (i, (engine, status)) in app.engines.iter().enumerate() {
        let index = PAGES.len() + 1 + i;
        let is_current = app.current.as_ref() == Some(&engine.id);
        if is_current && app.page == Which::Engine {
            selected = Some(index);
        }
        let mut props = vec![
            val("index", index.to_string()),
            val(
                "icon",
                match is_current {
                    true => "sf:checkmark.circle.fill fd:emblem-default",
                    false => "sf:cube fd:computer",
                },
            ),
            val("label", cut(&shown(&engine.name), 60)),
        ];
        let status = status_of(app, engine, status);
        props.extend((!status.is_empty()).then(|| val("detail", status)));
        all.push(Part::new(
            "source-item",
            format!("place-engine-{i}"),
            |id, page| {
                page.put("source-item", id, &props);
            },
        ));
    }
    let props = vec![
        val("count", all.len().to_string()),
        val(
            "selected",
            selected.map_or(String::new(), |i| i.to_string()),
        ),
    ];
    (all, props)
}

/// What this kind of page is called
fn title_of_page(app: &App) -> String {
    match app.page {
        Which::Engine => app.engine().map_or("Engine".to_owned(), |e| shown(&e.name)),
        page => {
            let found = PAGES.iter().find(|(which, ..)| *which == page);
            found.map_or(String::new(), |(_, _, label, _)| (*label).to_owned())
        }
    }
}

/// Whether the title and the button to go back are up to the `navigation-view`. It doesn't know about pages in pages.
fn is_simple(app: &App) -> bool {
    app.is_narrow() && app.open.is_none()
}

/// On a phone, what there is at the side is at the bottom.
fn navigation(app: &App) -> Vec<Prop> {
    vec![
        val("compact", "tabs"),
        match is_simple(app) {
            true => val("toolbar", "bar-top"),
            false => Prop::remove("toolbar"),
        },
        val("title", cut(&title_of_page(app), 80)),
        val("sidebar-title", "Containers"),
    ]
}

fn bar(app: &App) -> Vec<Part> {
    let mut all = Vec::new();
    let button = |name: &str, icon: &str, label: &str| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", !app.can_do(name));
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    if app.open.is_some() {
        all.push(button("back", "sf:chevron.left fd:go-previous", "Back"));
    }
    if is_simple(app) {
        all.push(Part::new("toolbar-space", "space", |id, page| {
            page.put("toolbar-space", id, &[flag("flexible")]);
        }));
    } else {
        let title = title_of_page(app);
        all.push(Part::new("toolbar-item", "title", |id, page| {
            let props = [val("label", "Title"), flag("flexible"), flag("always")];
            page.put_with("toolbar-item", id, &props, |page| {
                let class = "text-base font-semibold text-fg truncate w-full";
                page.text("title-text", &cut(&title, 80), class);
            });
        }));
    }
    let play = "sf:play.fill fd:media-playback-start";
    let trash = button("delete", "sf:trash fd:edit-delete", "Delete");
    match app.page {
        Which::Containers => {
            all.push(match app.picked().is_up() {
                true => button("toggle", "sf:stop.fill fd:media-playback-stop", "Stop"),
                false => button("toggle", play, "Start"),
            });
            all.push(button(
                "restart",
                "sf:arrow.clockwise fd:view-refresh",
                "Restart",
            ));
            if app.open.is_none() {
                all.push(button(
                    "info",
                    "sf:info.circle fd:dialog-information",
                    "Info",
                ));
                all.push(button(
                    "logs",
                    "sf:text.alignleft fd:text-x-generic",
                    "Logs",
                ));
                all.push(button(
                    "terminal",
                    "sf:terminal fd:utilities-terminal",
                    "Terminal",
                ));
            }
            all.push(button(
                "browse",
                "sf:safari fd:web-browser",
                "Open in Browser",
            ));
            all.push(trash);
            if app.open.is_none() {
                all.push(button("run", "sf:plus fd:list-add", "Run Image"));
            }
        }
        Which::Images => {
            all.push(button("run", play, "Run"));
            all.push(trash);
            all.push(button(
                "pull",
                "sf:arrow.down.circle fd:folder-download",
                "Pull Image",
            ));
        }
        Which::Volumes | Which::Networks => {
            all.push(trash);
            let (name, label) = match app.page {
                Which::Volumes => ("new-volume", "New Volume"),
                _ => ("new-network", "New Network"),
            };
            all.push(button(name, "sf:plus fd:list-add", label));
        }
        Which::Engine => {
            all.push(button("clean", "sf:sparkles fd:edit-clear-all", "Clean Up"));
        }
    }
    if app.open.is_none() && app.page != Which::Engine {
        all.push(Part::new("toolbar-item", "search", |id, page| {
            let props = [val("label", "Search"), flag("field"), val("priority", "-1")];
            page.put_with("toolbar-item", id, &props, |page| {
                let props = [
                    val("value", &*app.query),
                    val("placeholder", "Search"),
                    val("purpose", "search"),
                    val("spelling", "off"),
                    val("events", "input"),
                    val("variant", "bubble"),
                    val("class", "w-44"),
                ];
                page.put("text-field", "find", &props);
            });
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
                let what = cut(&shown(&app.problem), 600);
                page.text("problem-text", &what, "flex-1 min-w-0 text-sm text-fg");
                let props = [val("label", "OK"), val("size", "sm")];
                page.put("button", "do-hide-problem", &props);
            });
        })
    })
}

/// Something in the middle: a title, what it means, and buttons with what they do
fn middle(title: &str, note: &str, buttons: &[(String, String, bool)]) -> Part {
    Part::new("view", "middle", |id, page| {
        let class = "w-full flex-1 flex-col items-center justify-center gap-3 p-6";
        page.view(id, class, |page| {
            if !title.is_empty() {
                let class = "text-lg font-semibold text-fg text-center";
                page.text("middle-title", title, class);
            }
            if !note.is_empty() {
                let class = "text-sm text-fg-muted text-center max-w-md";
                page.text("middle-note", note, class);
            }
            for (id, label, is_primary) in buttons {
                let look = if *is_primary { "primary" } else { "default" };
                let props = [val("label", label.as_str()), val("variant", look)];
                page.put("button", id, &props);
            }
        });
    })
}

/// There is no engine that runs.
fn trouble(app: &App) -> Part {
    let look = ("do-look".to_owned(), "Try Again".to_owned(), false);
    if let Some(name) = &app.starting {
        return middle(
            &format!("Starting {name}…"),
            "This can take a few minutes.",
            &[],
        );
    }
    let starters = app.starters.iter().enumerate().map(|(i, starter)| {
        let label = format!("Start {}", starter.name);
        (format!("start-{i}"), label, i == 0)
    });
    let starters: Vec<_> = starters.collect();
    let Some(engine) = app.engine() else {
        if !app.are_known {
            return middle("", "Looking for container engines…", &[]);
        }
        if starters.is_empty() {
            return Part::new("view", "middle", |id, page| {
                let class = "w-full flex-1 flex-col items-center justify-center gap-3 p-6";
                page.view(id, class, |page| app.installer.shown().draw("", page));
            });
        }
        return middle(
            "No container engine is running",
            "",
            &[&starters[..], &[look]].concat(),
        );
    };
    let name = cut(&shown(&engine.name), 60);
    let (title, note) = match &app.health {
        Health::Connecting | Health::Runs => {
            return middle("", &format!("Connecting to {name}…"), &[]);
        }
        Health::Is(Error::Gone) => {
            // Only what starts this one, if there is something like that
            let own = app.starters.iter().position(|s| s.name == engine.name);
            let own = own.map(|i| (format!("start-{i}"), format!("Start {name}"), true));
            let own: Vec<_> = own.into_iter().chain([look]).collect();
            return middle(&format!("{name} isn’t running"), "", &own);
        }
        Health::Is(Error::Forbidden) => (
            format!("You don’t have permission to use {name}"),
            "Only administrators and members of the group “docker” can use it. Members of this group have full access to \
             this computer. After you’ve been added, log out and back in."
                .to_owned(),
        ),
        Health::Is(e) => (format!("{name} isn’t available"), cut(&e.to_string(), 600)),
    };
    middle(&title, &note, &[look])
}

fn stage(app: &App) -> Vec<Part> {
    let mut all: Vec<_> = problem(app).into_iter().collect();
    if app.health != Health::Runs || app.engine().is_none() {
        all.push(trouble(app));
        return all;
    }
    if app.page == Which::Engine {
        all.push(engine_page(app));
        return all;
    }
    if let Some(container) = app.open_container() {
        all.extend(one(app, container));
        return all;
    }
    let (kind, columns) = match app.page {
        Which::Images => (
            "images",
            "name=Name 320\nsize=Size 90 right\ncreated=Created 120\nusers=Used by",
        ),
        Which::Volumes => (
            "volumes",
            "name=Name 320\nsize=Size 90 right\ncreated=Created 120\nusers=Used by",
        ),
        Which::Networks => (
            "networks",
            "name=Name 260\ndriver=Driver 90\nsubnet=Subnet 160\nusers=Used by",
        ),
        _ if app.width < WIDE => (
            "containers",
            "name=Name 220\nstate=State 130\ncpu=CPU 70 right",
        ),
        _ => (
            "containers",
            "name=Name 230\nstate=State 130\nimage=Image 200\nports=Ports 120\ncpu=CPU 60 right\nmemory=Memory 80 right",
        ),
    };
    let number = app.count();
    if number == 0 {
        let (title, note) = match (app.query.trim(), app.page) {
            ("", Which::Images) => ("No Images", "Pull an image to download it."),
            ("", Which::Volumes) => ("No Volumes", "Volumes keep the data of containers."),
            ("", Which::Networks) => ("No Networks", ""),
            ("", _) => ("No Containers", "Run an image to create one."),
            (query, _) => {
                let title = format!("No results for “{}”", cut(&shown(query), 60));
                all.push(middle(&title, "", &[]));
                return all;
            }
        };
        all.push(middle(title, note, &[]));
        return all;
    }
    let at = app.position();
    all.push(Part::new(
        "list-view",
        format!("list-{kind}"),
        |id, page| {
            let class = "w-full flex-1 min-h-0 rounded-card border border-line-faint";
            let row = match byo_kit::device::is_phone("w") {
                true => 44,
                false => ROW,
            };
            let mut props = vec![
                val("count", number.to_string()),
                val("item-height", row.to_string()),
                val("columns", columns),
                val("selected", at.map_or(String::new(), |i| i.to_string())),
                val("class", class),
            ];
            // That shows all about one. For an image, it would run it at once.
            let shows_it = app.page == Which::Containers;
            props.extend(shows_it.then(|| val("tap", "open")));
            page.put("list-view", id, &props);
        },
    ));
    all
}

/// The list that is in the stage now
pub fn list_of(page: Which) -> &'static str {
    match page {
        Which::Images => "list-images",
        Which::Volumes => "list-volumes",
        Which::Networks => "list-networks",
        _ => "list-containers",
    }
}

fn items(app: &mut App, page: &mut Page) {
    let list = list_of(app.page);
    if app.drawn.items_of != list || !app.drawn.stage.has(list) {
        // They went with their list.
        app.drawn.items.clear();
        app.drawn.items_of = list;
    }
    if !app.drawn.stage.has(list) {
        return;
    }
    let range = app.range(app.count());
    let is_chosen = |key: &str| app.chosen.as_deref() == Some(key);
    let items: Vec<Part> = match app.page {
        Which::Containers => {
            let rows = rows(&app.containers, &app.query, &app.closed);
            let rows = range.filter_map(|i| Some((i, rows.get(i)?.clone())));
            rows.map(|(i, row)| container_row(app, i, &row, is_chosen(&row.key())))
                .collect()
        }
        Which::Images => {
            let all = app.found_images();
            let all = range.filter_map(|i| Some((i, *all.get(i)?)));
            all.map(|(i, image)| {
                let is_chosen = is_chosen(&image.id);
                let mut names = image.names.clone();
                names.truncate(3);
                let name = match names.is_empty() {
                    true => image.name(),
                    false => names.join(", "),
                };
                let cells = [
                    ("name", name, true),
                    ("size", size(image.size), false),
                    ("created", ago(image.created, app.now()), false),
                    ("users", users(&image.users(&app.containers)), false),
                ];
                table_row(&image.id, i, &cells, is_chosen)
            })
            .collect()
        }
        Which::Volumes => {
            let all = app.found_volumes();
            let all = range.filter_map(|i| Some((i, *all.get(i)?)));
            all.map(|(i, volume)| {
                let is_chosen = is_chosen(&volume.name);
                let known = app.volume_sizes.get(&volume.name).copied();
                let name = match volume.is_anonymous {
                    true => format!("Unnamed ({})", short(&volume.name)),
                    false => volume.name.clone(),
                };
                let cells = [
                    ("name", name, true),
                    (
                        "size",
                        known.or(volume.size).map_or("–".into(), size),
                        false,
                    ),
                    ("created", ago(volume.created, app.now()), false),
                    ("users", users(&volume.users(&app.containers)), false),
                ];
                table_row(&volume.name, i, &cells, is_chosen)
            })
            .collect()
        }
        Which::Networks => {
            let all = app.found_networks();
            let all = range.filter_map(|i| Some((i, *all.get(i)?)));
            all.map(|(i, network)| {
                let is_chosen = is_chosen(&network.id);
                let driver = match network.is_internal {
                    true => format!("{}, internal", network.driver),
                    false => network.driver.clone(),
                };
                let cells = [
                    ("name", network.name.clone(), true),
                    ("driver", driver, false),
                    ("subnet", network.subnet.clone(), false),
                    ("users", users(&network.users(&app.containers)), false),
                ];
                table_row(&network.id, i, &cells, is_chosen)
            })
            .collect()
        }
        Which::Engine => Vec::new(),
    };
    app.drawn.items.update_in("list-view", list, items, page);
}

fn users(containers: &[&Container]) -> String {
    let names: Vec<&str> = containers.iter().map(|c| &*c.name).collect();
    cut(&names.join(", "), 200)
}

fn label_class(is_main: bool, is_chosen: bool) -> String {
    let name = if is_main {
        "skin-list-label"
    } else {
        "skin-list-detail-label"
    };
    match is_chosen {
        true => format!("text-sm truncate {name} {name}-selected"),
        false => format!("text-sm truncate {name}"),
    }
}

/// Slots, what is in them, and whether that is what it is called
fn table_row(key: &str, index: usize, cells: &[(&str, String, bool)], is_chosen: bool) -> Part {
    Part::new("list-item", format!("item-{}", safe(key)), |id, page| {
        let props = [val("index", index.to_string())];
        page.put_with("list-item", id, &props, |page| {
            for (name, value, is_main) in cells {
                page.slot(name, |page| {
                    let class = label_class(*is_main, is_chosen);
                    let value = cut(&shown(value), 300);
                    page.text(&format!("{id}-{name}"), &value, &class);
                });
            }
        });
    })
}

fn dot(id: &str, container: &Container, page: &mut Page) {
    let color = match container.state {
        _ if container.has_failed() => "bg-danger",
        State::Running => "bg-success",
        State::Paused | State::Restarting => "bg-warning",
        _ => "bg-fg-faint",
    };
    let class = format!("w-2 h-2 shrink-0 rounded-full {color}");
    page.view(id, &class, |_| ());
}

/// Those at the computer can be pressed, which opens them in the browser.
fn port(id: &str, port: &Port, class: &str, page: &mut Page) {
    let label = port.label();
    match port.outside.filter(|_| port.is_web()) {
        Some(outside) => page.press(&format!("port-{id}-{outside}"), "shrink-0", |page| {
            let class = format!("{class} underline");
            page.text(&format!("port-{id}-{outside}-text"), &label, &class);
        }),
        None => {
            let outside = port.outside.unwrap_or(0);
            let end = safe(&port.protocol);
            let id = format!("closed-{id}-{outside}-{}-{end}", port.inside);
            page.text(&id, &label, class);
        }
    }
}

fn container_row(app: &App, index: usize, row: &Row, is_chosen: bool) -> Part {
    let key = safe(&row.key());
    let props = [val("index", index.to_string())];
    let main = label_class(true, is_chosen);
    let less = label_class(false, is_chosen);
    let (id, is_inside) = match row {
        Row::Project {
            name,
            running,
            count,
            is_open,
        } => {
            return Part::new("list-item", format!("item-{key}"), |id, page| {
                page.put_with("list-item", id, &props, |page| {
                    page.slot("name", |page| {
                        page.view(&format!("{id}-in"), CELL, |page| {
                            let icon = match is_open {
                                true => "sf:chevron.down fd:go-down",
                                false => "sf:chevron.right fd:go-next",
                            };
                            page.press(&format!("fold-{key}"), "shrink-0", |page| {
                                let props = [val("name", icon), val("size", "12")];
                                page.put("icon", &format!("{id}-fold"), &props);
                            });
                            let class = format!("{main} font-semibold flex-1 min-w-0");
                            page.text(&format!("{id}-name"), &cut(&shown(name), 200), &class);
                        });
                    });
                    page.slot("state", |page| {
                        let state = format!("{running} of {count} running");
                        page.text(&format!("{id}-state"), &state, &less);
                    });
                });
            });
        }
        Row::Container(id, is_inside) => (id, *is_inside),
    };
    let none = Container::default();
    let container = app.container(id).unwrap_or(&none);
    let is_busy = app.busy.contains(&container.id);
    let usage = app
        .usage
        .get(&container.id)
        .filter(|_| container.state.is_up());
    Part::new("list-item", format!("item-{key}"), |id, page| {
        page.put_with("list-item", id, &props, |page| {
            page.slot("name", |page| {
                let class = if is_inside {
                    format!("{CELL} pl-5")
                } else {
                    CELL.to_owned()
                };
                page.view(&format!("{id}-in"), &class, |page| {
                    dot(&format!("{id}-dot"), container, page);
                    let class = format!("{main} flex-1 min-w-0");
                    let name = cut(&shown(&container.name), 200);
                    page.text(&format!("{id}-name"), &name, &class);
                });
            });
            page.slot("state", |page| {
                let state = match is_busy {
                    true => "Working…".to_owned(),
                    false => container.state_label(),
                };
                page.text(&format!("{id}-state"), &state, &less);
            });
            if app.width >= WIDE {
                page.slot("image", |page| {
                    let image = cut(&shown(image_name(&container.image)), 200);
                    page.text(&format!("{id}-image"), &image, &less);
                });
                page.slot("ports", |page| {
                    let class = "w-full flex-row items-center gap-2 overflow-clip";
                    page.view(&format!("{id}-ports"), class, |page| {
                        for one in container
                            .ports
                            .iter()
                            .filter(|p| p.outside.is_some())
                            .take(4)
                        {
                            port(&key, one, &less, page);
                        }
                    });
                });
                page.slot("memory", |page| {
                    let memory = usage.map_or(String::new(), |u| size(u.memory));
                    page.text(&format!("{id}-memory"), &memory, &less);
                });
            }
            page.slot("cpu", |page| {
                let cpu = usage.map_or(String::new(), |u| u.cpu_label());
                page.text(&format!("{id}-cpu"), &cpu, &less);
            });
        });
    })
}

const CELL: &str = "w-full flex-row items-center gap-2";

/// Without what is the same for nearly all of them
fn image_name(name: &str) -> &str {
    let short = name.strip_prefix("docker.io/").unwrap_or(name);
    short.strip_prefix("library/").unwrap_or(short)
}

// -- One container ---------------------------------------------------------------

fn one(app: &App, container: &Container) -> Vec<Part> {
    let mut all = Vec::new();
    all.push(Part::new("view", "head", |id, page| {
        page.view(id, "w-full shrink-0 flex-row items-center gap-3", |page| {
            dot("head-dot", container, page);
            page.view("head-names", "flex-1 min-w-0 flex-col", |page| {
                let class = "text-lg font-semibold text-fg truncate w-full";
                page.text("head-name", &cut(&shown(&container.name), 200), class);
                let state = match app.busy.contains(&container.id) {
                    true => "Working…".to_owned(),
                    false => container.state_label(),
                };
                let mut facts = vec![state, shown(image_name(&container.image))];
                if let Some(usage) = app.usage.get(&container.id)
                    && container.state.is_up()
                {
                    let cpu = usage.cpu_label();
                    facts.extend((!cpu.is_empty()).then(|| format!("CPU {cpu}")));
                    facts.push(format!("Memory {}", size(usage.memory)));
                }
                let class = "text-sm text-fg-muted truncate w-full";
                page.text("head-facts", &cut(&facts.join(" · "), 300), class);
            });
            let options = TABS.map(|(_, name, label)| format!("{name}={label}"));
            let tab = TABS.iter().find(|(tab, ..)| *tab == app.tab);
            let props = [
                val("options", options.join("\n")),
                val("value", tab.map_or("info", |(_, name, _)| name)),
                val("class", "w-60 shrink-0"),
            ];
            page.put("segmented", "tab", &props);
        });
    }));
    match app.tab {
        Tab::Info => all.push(info(app, container)),
        Tab::Logs => all.push(Part::new("view", "log-bar", |id, page| {
            page.view(id, "w-full shrink-0 flex-row items-center gap-2", |page| {
                let props = [
                    val("value", &*app.log_query),
                    val("placeholder", "Search"),
                    val("purpose", "search"),
                    val("spelling", "off"),
                    val("events", "input"),
                    val("class", "w-52"),
                ];
                page.put("text-field", "log-find", &props);
                let term = app.seen_term();
                let note = term.and_then(|t| t.note()).unwrap_or_default();
                let class = "flex-1 min-w-0 text-sm text-fg-muted truncate";
                page.text("log-note", &cut(&shown(&note), 300), class);
                let has_logs = term.is_some_and(|t| t.has_logs());
                for (name, label) in [("copy-logs", "Copy All"), ("logs-end", "Scroll to Bottom")] {
                    let mut props = vec![val("label", label), val("size", "sm")];
                    flag_if(&mut props, "disabled", !has_logs);
                    page.put("button", &format!("do-{name}"), &props);
                }
            });
        })),
        Tab::Terminal if app.seen_term().is_none() => {
            let can_start = app.can_do("toggle") && !container.state.is_up();
            let start = ("here-toggle".to_owned(), "Start".to_owned(), true);
            let buttons = if can_start { vec![start] } else { Vec::new() };
            all.push(middle("", "The container isn’t running.", &buttons));
        }
        Tab::Terminal => {}
    }
    all
}

/// Rows of a card: a name for the ID, a label and a value
fn facts(id: &str, title: &str, rows: &[(String, String, String)], page: &mut Page) {
    let rows: Vec<_> = rows
        .iter()
        .filter(|(.., value)| !value.is_empty())
        .collect();
    if rows.is_empty() {
        return;
    }
    form::card(id, title, page, |page| {
        for (name, label, value) in rows {
            let id = format!("{id}-{name}");
            form::plain_row(&id, page, |page| {
                page.view(&format!("{id}-in"), "w-full flex-row gap-4", |page| {
                    let class = "w-40 shrink-0 text-sm skin-form-label break-words";
                    page.text(&format!("{id}-label"), &cut(&shown(label), 200), class);
                    let class = "flex-1 min-w-0 text-sm text-fg-muted break-words";
                    page.text(&format!("{id}-value"), &cut(&shown(value), 2000), class);
                });
            });
        }
    });
}

fn fact(name: &str, label: &str, value: String) -> (String, String, String) {
    (name.to_owned(), label.to_owned(), value)
}

fn info(app: &App, container: &Container) -> Part {
    let none = Details::default();
    let details = app.details.as_ref();
    let details = details.filter(|d| d.id == container.id).unwrap_or(&none);
    let now = app.now();
    let restart = match &*details.restart {
        "always" => "Always",
        "unless-stopped" => "Unless stopped",
        "on-failure" => "On failure",
        _ => "",
    };
    let limit = |amount: Option<String>| amount.unwrap_or_default();
    let ended = match details.code {
        Some(code) if details.ended > 0 => {
            format!("{}, with code {code}", ago(details.ended, now))
        }
        _ => ago(details.ended, now),
    };
    let general = [
        fact("error", "Error", details.error.clone()),
        fact("image", "Image", container.image.clone()),
        fact("id", "ID", short(&container.id).to_owned()),
        fact("command", "Command", details.command.clone()),
        fact("folder", "Working directory", details.folder.clone()),
        fact("user", "User", details.user.clone()),
        fact("created", "Created", ago(container.created, now)),
        fact("started", "Started", ago(details.started, now)),
        fact("ended", "Ended", ended),
        fact("restart", "Restart", restart.to_owned()),
        fact(
            "restarts",
            "Restarted",
            limit((details.restarts > 0).then(|| count(details.restarts as usize, "time"))),
        ),
        fact(
            "memory",
            "Memory limit",
            limit((details.most_memory > 0).then(|| size(details.most_memory))),
        ),
        fact(
            "cpus",
            "CPU limit",
            limit(
                (details.processors > 0.0).then(|| match details.processors {
                    1.0 => "1 CPU".to_owned(),
                    several => format!("{several} CPUs"),
                }),
            ),
        ),
        fact(
            "privileged",
            "Privileged",
            limit(
                details
                    .is_privileged
                    .then(|| "Yes, the container has full access to the host".to_owned()),
            ),
        ),
        fact("project", "Compose project", container.project().to_owned()),
    ];
    let mounts = details.mounts.iter().enumerate();
    let mounts: Vec<_> = mounts.map(|(i, m)| mount_fact(i, m)).collect();
    let networks = details.networks.iter().enumerate();
    let networks: Vec<_> = networks
        .map(|(i, (name, address))| match &**address {
            "" => fact(&i.to_string(), name, "Connected".to_owned()),
            address => fact(&i.to_string(), name, address.to_owned()),
        })
        .collect();
    let ports = &container.ports;
    Part::new("scroll-view", "info-scroll", |_, page| {
        let outside = "w-full flex-1 min-h-0";
        page.scroll("info", outside, "flex-col", |page| {
            facts("general", "", &general, page);
            if !ports.is_empty() {
                form::card("info-ports", "Ports", page, |page| {
                    for (i, one) in ports.iter().enumerate() {
                        let row = format!("info-port-{i}");
                        form::plain_row(&row, page, |page| {
                            port("info", one, "text-sm text-fg", page);
                            let note = match (&one.outside, &*one.address) {
                                (None, _) => "Only for other containers",
                                (_, "127.0.0.1" | "::1") => "Only on this computer",
                                _ => "",
                            };
                            let class = "flex-1 min-w-0 text-sm text-fg-muted text-right";
                            page.text(&format!("{row}-note"), note, class);
                        });
                    }
                });
            }
            facts("mounts", "Mounts", &mounts, page);
            facts("networks", "Networks", &networks, page);
            variables(app, details, page);
        });
    })
}

fn mount_fact(index: usize, mount: &Mount) -> (String, String, String) {
    let from = match (&*mount.kind, mount.is_anonymous) {
        ("volume", true) => format!("Unnamed volume ({})", short(&mount.name)),
        ("volume", _) => format!("Volume “{}”", mount.name),
        ("tmpfs", _) => "In memory".to_owned(),
        _ => mount.source.clone(),
    };
    let end = if mount.is_read_only {
        ", read-only"
    } else {
        ""
    };
    fact(&index.to_string(), &mount.target, from + end)
}

/// Their values are often passwords, so they are only sent anywhere once someone wants to see them.
fn variables(app: &App, details: &Details, page: &mut Page) {
    if details.variables.is_empty() {
        return;
    }
    let rows = details
        .variables
        .iter()
        .enumerate()
        .map(|(i, (name, value))| {
            let value = match (app.shows_values, value.is_empty()) {
                (_, true) => "Empty".to_owned(),
                (true, _) => value.clone(),
                (false, _) => "••••••••".to_owned(),
            };
            fact(&i.to_string(), name, value)
        });
    let rows: Vec<_> = rows.collect();
    facts("variables", "Environment", &rows, page);
    let label = if app.shows_values {
        "Hide Values"
    } else {
        "Show Values"
    };
    page.view("values-line", "w-full shrink-0 flex-row", |page| {
        page.put("button", "do-values", &[val("label", label)]);
    });
}

// -- The engine ------------------------------------------------------------------

fn engine_page(app: &App) -> Part {
    let info = &app.info;
    let engine = app.engine();
    let place = engine.map_or(String::new(), |e| match &e.place {
        Place::Apple(program) => program.to_string_lossy().into_owned(),
        _ => match e.is_here() {
            true => e.id.clone(),
            false => e.host().to_owned(),
        },
    });
    let running = app.containers.iter().filter(|c| c.state.is_up()).count();
    let images: u64 = app.images.iter().map(|i| i.size).sum();
    let rows = [
        fact("version", "Version", info.version.clone()),
        fact("system", "System", info.system.clone()),
        fact(
            "cpus",
            "CPUs",
            match info.processors {
                0 => String::new(),
                number => number.to_string(),
            },
        ),
        fact(
            "memory",
            "Memory",
            match info.memory {
                0 => String::new(),
                bytes => size(bytes),
            },
        ),
        fact("place", "Connection", place),
        fact("folder", "Data", info.folder.clone()),
        fact(
            "containers",
            "Containers",
            format!("{} of {} running", running, app.containers.len()),
        ),
        fact(
            "images",
            "Images",
            format!("{}, {}", app.images.len(), size(images)),
        ),
    ];
    Part::new("scroll-view", "engine-scroll", |_, page| {
        let outside = "w-full flex-1 min-h-0";
        page.scroll("engine", outside, "flex-col", |page| {
            facts("about", "", &rows, page);
        });
    })
}

// -- Menus -----------------------------------------------------------------------

/// What an item is called now
pub fn label(app: &App, name: &str, usual: &'static str) -> &'static str {
    let picked = app.picked();
    match name {
        "toggle" if picked.is_up() => "Stop",
        "pause" if picked.is_paused() => "Resume",
        _ => usual,
    }
}

fn menus(app: &App) -> Vec<Part> {
    let menus = MENUS.iter().map(|(title, items)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with("menu-item", id, &byo_kit::bar::title(title), |page| {
                for (i, (name, usual, keys)) in items.iter().enumerate() {
                    if *name == "-" {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("line-{title}-{i}"), &line);
                        continue;
                    }
                    let mut props = vec![val("label", label(app, name, usual))];
                    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                    props.extend(byo_kit::bar::standard(title, name));
                    flag_if(&mut props, "disabled", !app.can_do(name));
                    page.put("menu-item", &format!("menu-{name}"), &props);
                }
            });
        })
    });
    menus.collect()
}

/// What the second button of the pointer opens, for what is chosen
pub fn context(app: &App) -> Vec<(&'static str, &'static str, bool)> {
    let names: &[&str] = match app.picked() {
        Picked::Nothing => &[],
        Picked::Container(_) => &[
            "toggle",
            "restart",
            "pause",
            "-",
            "info",
            "logs",
            "terminal",
            "browse",
            "-",
            "copy-name",
            "copy-id",
            "-",
            "delete",
        ],
        Picked::Project(..) => &["toggle", "restart", "-", "up", "down"],
        Picked::Image(_) => &["run", "-", "copy-name", "copy-id", "-", "delete"],
        Picked::Volume(_) => &["copy-name", "-", "delete"],
        Picked::Network(_) => &["copy-name", "copy-id", "-", "delete"],
    };
    let all = MENUS.iter().flat_map(|(_, items)| *items);
    let find = |name: &str| all.clone().find(|(n, ..)| *n == name);
    let items = names.iter().filter_map(|name| match *name {
        "-" => Some(("-", "", true)),
        "run" => Some(("run", "Run…", app.can_do("run"))),
        name => {
            let (name, usual, _) = find(name)?;
            Some((*name, label(app, name, usual), app.can_do(name)))
        }
    });
    items.collect()
}

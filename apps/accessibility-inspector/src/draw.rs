//! What the window looks like.

use byo_kit::empty::Empty;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part};
use byo_kit::split::{self, Panes, Route};
use byo_kit::{device, lists, tr, tr_later, tr_now, trc, trc_later};

use crate::model::{self, Filter, Node};
use crate::{APP, Inspector, problems};

/// Narrower windows have either the windows or what is in one.
pub const NARROW: f64 = 620.0;
/// In wider ones, what there is to know is at the right, and not below.
const WIDE: f64 = 880.0;
/// How much further in something is that is in something else
const STEP: usize = 14;

const WARNING: &str = "sf:exclamationmark.triangle.fill fd:dialog-warning";
const CARD: &str =
    "w-full shrink-0 rounded-xl border border-line-faint bg-raised overflow-clip flex-col";
const LABEL: &str = "text-xs text-fg-muted";

type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 3] = [
    (
        trc_later!("menu", "File"),
        &[("close", tr_later!("Close"), "Ctrl+W")],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            ("copy", tr_later!("Copy ID"), "Ctrl+C"),
            // Translators: Copies a text with all problems in the window
            ("report", tr_later!("Copy Report"), "Ctrl+Shift+C"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("all", tr_later!("Everything"), "Ctrl+1"),
            ("problems", tr_later!("Problems"), "Ctrl+2"),
            ("controls", tr_later!("Controls"), "Ctrl+3"),
            ("headings", tr_later!("Headings"), "Ctrl+4"),
            ("images", tr_later!("Images"), "Ctrl+5"),
            LINE,
            ("pick", tr_later!("Choose on Screen"), "Ctrl+Shift+I"),
            ("next", tr_later!("Next Problem"), "Ctrl+G"),
            ("previous", tr_later!("Previous Problem"), "Ctrl+Shift+G"),
            LINE,
            ("info", tr_later!("Show Info"), "Ctrl+I"),
            LINE,
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
        ],
    ),
];

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr!("Accessibility Inspector")),
        val("app-id", APP),
        val("width", "980"),
        val("height", "640"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "360"),
        val("min-height", "420"),
    ];
    let body = byo_kit::page::window("row", "keydown,resize");
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let side = |page: &mut Page| {
                split::phone_bar(page, "w", tr!("Accessibility Inspector"));
                page.view("side-top", split::ABOVE_ALL, |_| ());
                let list = [val("count", "0"), val("class", "w-full flex-1 min-h-0")];
                page.put("source-list", "windows", &list);
            };
            // Windows come and go, so they have no address.
            split::split_at(page, APP, 220, Route::Private, side, |page| {
                page.view("right", "w-full flex-1 min-h-0 flex-col", |page| {
                    let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0";
                    let bar = [val("name", APP), val("window", "w"), val("class", class)];
                    page.put("toolbar", "bar-top", &bar);
                    page.view("middle", "flex-1 min-h-0 w-full flex-row", |page| {
                        page.view("main", "flex-1 min-w-0 min-h-0 flex-col", |_| ());
                        page.scroll("info", "hidden", "", |_| ());
                    });
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

pub fn all(app: &mut Inspector, page: &mut Page) {
    let is_narrow = app.is_narrow();
    let panes = Panes::of(!is_narrow || app.has_side, !is_narrow || !app.has_side);
    split::show(page, panes);
    let is_wide = app.width >= WIDE;
    let middle = if is_wide { "flex-row" } else { "flex-col" };
    let middle = val("class", format!("flex-1 min-h-0 w-full {middle}"));
    page.patch("view", "middle", &[middle]);
    let has_info = app.has_info && app.node().is_some();
    let (info, inside) = match (has_info, is_wide) {
        (false, _) => ("hidden", ""),
        (_, true) => (
            "w-[300px] h-full shrink-0 border-s border-line-faint",
            "flex-col gap-3 px-4 pt-1 pb-safe-offset-4",
        ),
        (_, false) => (
            "w-full h-[45%] shrink-0 border-t border-line-faint",
            "flex-col gap-3 p-4 pb-safe-offset-4",
        ),
    };
    page.patch_scroll("info", info, inside);
    let parts = split::with_toggle(bar(app), panes);
    app.bar.update_in("toolbar", "bar-top", parts, page);
    windows(app, page);
    main(app, page);
    let parts = app.node().filter(|_| has_info).map(info_parts);
    app.info.update("info", parts.unwrap_or_default(), page);
    let parts = menus(app);
    app.titles.update_in("menu", "bar", parts, page);
}

pub fn count_of(count: usize) -> String {
    problems(count)
}

fn bar(app: &Inspector) -> Vec<Part> {
    let icon = |name: &str, icon: &str, label: &str, flags: &[&str]| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        props.extend(flags.iter().map(|f| flag(f)));
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let mut all = Vec::new();
    if app.is_narrow() {
        let look = "sf:sidebar.left fd:sidebar-show";
        all.push(icon("side", look, tr!("Windows"), &["always"]));
    }
    let title = app
        .now()
        .map_or_else(String::new, |w| title_of(&w.title).to_owned());
    let count = match app.has_nodes {
        true => problems(app.problems()),
        false => String::new(),
    };
    all.push(Part::new("toolbar-item", "title", |id, page| {
        let props = [
            val("label", tr!("Title")),
            val("min-width", "90"),
            val("class", "flex-col items-start px-1"),
            flag("flexible"),
            flag("always"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            let class = "text-sm font-semibold text-fg truncate w-full";
            page.text("title-name", &title, class);
            page.text(
                "title-count",
                &count,
                "text-xs text-fg-muted truncate w-full",
            );
        });
    }));
    let options = Filter::ALL.map(|(_, name, label)| format!("{name}={}", tr_now!(label)));
    all.push(Part::new("toolbar-item", "show", |id, page| {
        let props = [
            val("label", trc!("toolbar", "Show")),
            val("sample", tr!("Everything")),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            let props = [
                val("options", options.join("\n")),
                val("value", app.filter.name()),
                val("aria-label", trc!("toolbar", "Show")),
                val("variant", "bubble"),
                val("events", "change"),
                val("class", "w-36"),
            ];
            page.put("select", "filter", &props);
        });
    }));
    let pick: &[&str] = if app.is_picking { &["pressed"] } else { &[] };
    let look = "sf:scope fd:find-location";
    all.push(icon("pick", look, tr!("Choose on Screen"), pick));
    let look = "sf:info.circle fd:dialog-information";
    let is_possible: &[&str] = if app.node().is_some() {
        &[]
    } else {
        &["disabled"]
    };
    all.push(icon("info", look, tr!("Info"), is_possible));
    all
}

fn title_of(title: &str) -> &str {
    match title.trim() {
        "" => tr!("Untitled window"),
        title => title,
    }
}

fn windows(app: &mut Inspector, page: &mut Page) {
    let selected = app.windows.iter().position(|w| w.id == app.window);
    // If there is only the list, a click on where one is has to count, too, to get back.
    let selected = selected.filter(|_| !(app.is_narrow() && app.has_side));
    let props = [
        val("count", app.windows.len().to_string()),
        val(
            "selected",
            selected.map_or(String::new(), |r| r.to_string()),
        ),
    ];
    page.patch("source-list", "windows", &props);
    let items = app.windows.iter().enumerate().map(|(i, window)| {
        Part::new("source-item", format!("win-{i}"), |id, page| {
            let mut props = vec![
                val("index", i.to_string()),
                val("label", title_of(&window.title)),
            ];
            if !window.app.is_empty() && window.app != window.title {
                props.push(val("detail", &*window.app));
            }
            let icon = match window.icon.as_str() {
                "" => "sf:macwindow fd:application-x-executable",
                icon => icon,
            };
            props.push(val("icon", icon));
            page.put("source-item", id, &props);
        })
    });
    let items = items.collect();
    app.side.update_in("source-list", "windows", items, page);
}

/// What there is instead of a list
fn nothing(app: &Inspector) -> Option<Empty> {
    let icon = "sf:accessibility fd:preferences-desktop-accessibility";
    if app.is_alone {
        let note = tr!("The accessibility service isn’t running.");
        return Some(
            Empty::new(tr!("Windows Can’t Be Inspected"))
                .icon(icon)
                .note(note),
        );
    }
    if !app.has_heard || app.now().is_some() && !app.has_nodes {
        return Some(Empty::busy(tr!("Loading…")));
    }
    if app.now().is_none() {
        let note = tr!("Open a window of another app to inspect it.");
        return Some(Empty::new(tr!("No Windows")).icon(icon).note(note));
    }
    if app.nodes.is_empty() {
        let note = tr!("A screen reader finds nothing in this window.");
        return Some(Empty::new(tr!("Nothing to Read")).icon(icon).note(note));
    }
    if app.shown().is_empty() {
        let title = match app.filter {
            Filter::Problems => tr!("No Problems Found"),
            _ => tr!("Nothing Found"),
        };
        let note = match app.filter {
            Filter::Problems => tr!(
                "Not everything can be found automatically. Also try the app with the screen reader."
            ),
            _ => "",
        };
        return Some(Empty::new(title).icon(icon).note(note));
    }
    None
}

fn main(app: &mut Inspector, page: &mut Page) {
    if let Some(nothing) = nothing(app) {
        app.rows.clear();
        return app.main.update("main", vec![nothing.part("nothing")], page);
    }
    let height = if device::is_phone("w") { "44" } else { "26" };
    let list = Part::new("list-view", "nodes", |id, page| {
        let props = [
            val("item-height", height),
            val("aria-label", tr!("Contents of the window")),
            val("class", "w-full flex-1 min-h-0"),
        ];
        page.put("list-view", id, &props);
    });
    if !app.main.has("nodes") {
        app.rows.clear();
    }
    app.main.update("main", vec![list], page);
    let row = app.row();
    let shown = app.shown();
    let props = [
        val("count", shown.len().to_string()),
        val("selected", row.map_or(String::new(), |r| r.to_string())),
    ];
    page.patch("list-view", "nodes", &props);
    let end = app.range.1.min(shown.len());
    let range = app.range.0.min(end)..end;
    let is_tree = app.filter == Filter::All;
    let items = range.map(|i| item(i, shown[i], is_tree, row == Some(i)));
    let items = items.collect();
    app.rows.update_in("list-view", "nodes", items, page);
}

fn item(i: usize, node: &Node, is_tree: bool, is_selected: bool) -> Part {
    Part::new("list-item", format!("n-{i}"), |id, page| {
        let props = [
            val("index", i.to_string()),
            val("class", "flex-row items-center gap-2 px-2"),
        ];
        page.put_with("list-item", id, &props, |page| {
            // Nobody sees the difference of what is in twenty others.
            let level = if is_tree { node.depth.min(20) } else { 0 };
            if level > 0 {
                let class = format!("w-[{}px] h-full shrink-0", level * STEP);
                page.view(&format!("{id}-in"), &class, |_| ());
            }
            let class = format!(
                "text-xs w-28 shrink-0 truncate {}",
                lists::detail(is_selected)
            );
            page.text(&format!("{id}-kind"), &node.kind, &class);
            let name = match (node.name.is_empty(), node.value.is_empty()) {
                (false, _) => &*node.name,
                (_, false) => &*node.value,
                _ => "–",
            };
            let class = format!(
                "text-sm flex-1 min-w-0 truncate {}",
                lists::label(is_selected)
            );
            page.text(&format!("{id}-name"), name, &class);
            if let Some(problem) = node.problems.iter().find_map(|p| model::problem(p)) {
                let props = [
                    val("name", WARNING),
                    val("size", "14"),
                    val("class", "text-warning shrink-0"),
                    val("role", "img"),
                    val("aria-label", problem.0),
                ];
                page.put("icon", &format!("{id}-wrong"), &props);
            }
        });
    })
}

fn info_parts(node: &Node) -> Vec<Part> {
    let mut all = vec![Part::new("view", "said", |id, page| {
        page.view(id, "w-full shrink-0 flex-col gap-0.5", |page| {
            page.text("said-title", tr!("The screen reader says"), LABEL);
            page.text(
                "said-text",
                &node.said,
                "text-base font-semibold text-fg w-full break-words",
            );
        });
    })];
    for (i, (title, help)) in node
        .problems
        .iter()
        .filter_map(|p| model::problem(p))
        .enumerate()
    {
        all.push(Part::new("view", format!("wrong-{i}"), |id, page| {
            let class = "w-full shrink-0 flex-row items-start gap-2 rounded-xl bg-warning/15 p-3";
            page.view(id, class, |page| {
                let props = [
                    val("name", WARNING),
                    val("size", "16"),
                    val("class", "text-warning shrink-0"),
                ];
                page.put("icon", &format!("{id}-icon"), &props);
                page.view(
                    &format!("{id}-box"),
                    "flex-1 min-w-0 flex-col gap-0.5",
                    |page| {
                        let class = "text-sm font-semibold text-fg w-full";
                        page.text(&format!("{id}-title"), title, class);
                        page.text(&format!("{id}-help"), help, "text-sm text-fg w-full");
                    },
                );
            });
        }));
    }
    let from = match node.from.as_str() {
        "label" => "aria-label",
        "text" => tr!("The text in it"),
        "beside" => tr!("The text next to it"),
        "page" => tr!("The website or app"),
        _ => "",
    };
    let (states, props) = (node.state.join(", "), node.props.join("\n"));
    let rows = [
        ("name", tr!("Name"), node.name.as_str()),
        ("from", tr!("Name is from"), from),
        ("role", tr!("Role"), node.kind.as_str()),
        ("value", tr!("Value"), node.value.as_str()),
        ("state", tr!("State"), states.as_str()),
        // Translators: What the app itself says about something, such as aria-label=Save
        ("props", tr!("Set by the app"), props.as_str()),
        ("id", tr!("ID"), node.id.as_str()),
    ];
    all.push(Part::new("view", "facts", |id, page| {
        page.view(id, CARD, |page| {
            for (name, label, value) in rows {
                if value.is_empty() {
                    continue;
                }
                let class = "w-full flex-col px-3 py-1.5";
                page.view(&format!("fact-{name}"), class, |page| {
                    page.text(&format!("fact-{name}-label"), label, LABEL);
                    let font = if matches!(name, "props" | "id") {
                        "font-mono whitespace-pre-wrap"
                    } else {
                        ""
                    };
                    let class = format!("text-sm text-fg w-full break-words {font}");
                    page.text(&format!("fact-{name}-value"), value, class.trim_end());
                });
            }
        });
    }));
    all.push(Part::new("button", "do-copy", |id, page| {
        let props = [
            val("label", tr!("Copy ID")),
            val("size", "sm"),
            val("class", "shrink-0 self-start"),
        ];
        page.put("button", id, &props);
    }));
    all
}

fn menus(app: &Inspector) -> Vec<Part> {
    let has_problems = app.nodes.iter().any(|n| !n.problems.is_empty());
    byo_kit::menus::draw(byo_kit::here!(), &MENUS, |item| {
        let name = item.name;
        if let Some(filter) = Filter::named(name) {
            return item.choose(filter == app.filter);
        }
        match name {
            "copy" => item.disable(app.node().is_none()),
            "report" => item.disable(app.now().is_none() || !app.has_nodes),
            "next" | "previous" => item.disable(!has_problems),
            "pick" => {
                item.check(app.is_picking);
                item.disable(app.windows.is_empty());
            }
            "info" => item.check(app.has_info),
            _ => {}
        }
    })
}

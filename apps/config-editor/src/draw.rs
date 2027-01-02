//! What the window looks like.

use std::path::Path;

use byo::Prop;
use byo_kit::empty::Empty;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if};
use byo_kit::split::{self, Panes, Route};
use byo_kit::titles;
use byo_kit::{tr, tr_later, tr_now, trc, trc_later, trn};

use super::{APP, App, NAME, known};
use crate::domain::{Domain, Origin};
use crate::tree::{Node, Place};
use crate::value::{Look, short, toml_type};

/// Narrower windows have either the tree or what is in a folder.
pub const NARROW: f64 = 680.0;

/// A name, a label and keys for each item. A dash is a line.
pub type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");

/// The submenu of `new`
pub const NEW: [Item; 6] = [
    // Translators: Adds a value that is text
    ("new-text", tr_later!("Text…"), "Ctrl+N"),
    ("new-number", tr_later!("Number…"), ""),
    ("new-switch", tr_later!("Boolean…"), ""),
    ("new-date", tr_later!("Date…"), ""),
    ("new-list", tr_later!("List…"), ""),
    // Translators: Adds a kind of value: names with values
    ("new-table", tr_later!("Table…"), ""),
];

/// The menu bar
pub const MENUS: [(&str, &[Item]); 3] = [
    (
        trc_later!("menu", "File"),
        &[
            ("domain", tr_later!("New Domain…"), "Ctrl+Shift+N"),
            LINE,
            ("import", tr_later!("Import…"), "Ctrl+O"),
            ("export", tr_later!("Export…"), "Ctrl+Shift+S"),
            LINE,
            ("file", tr_later!("Open in Text Editor"), "Ctrl+E"),
            ("show", tr_later!("Show in Files"), "Ctrl+R"),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            ("undo", tr_later!("Undo"), "Ctrl+Z"),
            ("redo", tr_later!("Redo"), "Ctrl+Shift+Z"),
            LINE,
            ("new", tr_later!("New"), ""),
            ("change", tr_later!("Edit Value…"), "F4"),
            ("rename", tr_later!("Rename…"), "F2"),
            ("reset", tr_later!("Remove or Reset"), "Ctrl+Backspace"),
            LINE,
            ("copy-value", tr_later!("Copy Value"), "Ctrl+C"),
            ("copy-path", tr_later!("Copy Path"), "Ctrl+Alt+C"),
            ("copy-command", tr_later!("Copy as Command"), "Ctrl+Shift+C"),
            LINE,
            ("clear", tr_later!("Restore Defaults for Domain"), ""),
            LINE,
            ("find", tr_later!("Find…"), "Ctrl+F"),
            ("find-next", tr_later!("Find Next"), "F3"),
            ("find-previous", tr_later!("Find Previous"), "Shift+F3"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("up", tr_later!("Up"), "Alt+Up"),
            ("address", tr_later!("Go to Address…"), "Ctrl+L"),
            LINE,
            (
                "only-own",
                tr_later!("Show Only Changed Settings"),
                "Ctrl+Shift+H",
            ),
            LINE,
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
        ],
    ),
];

/// Those for the right button
const POPUP: [Item; 12] = [
    ("change", tr_later!("Edit Value…"), "F4"),
    ("new", tr_later!("New"), ""),
    LINE,
    ("copy-value", tr_later!("Copy Value"), "Ctrl+C"),
    ("copy-path", tr_later!("Copy Path"), "Ctrl+Alt+C"),
    ("copy-command", tr_later!("Copy as Command"), "Ctrl+Shift+C"),
    LINE,
    ("rename", tr_later!("Rename…"), "F2"),
    ("reset", tr_later!("Remove or Reset"), "Ctrl+Backspace"),
    LINE,
    ("find", tr_later!("Find…"), "Ctrl+F"),
    ("find-next", tr_later!("Find Next"), "F3"),
];

const SMALL: &str = "text-xs text-fg-muted";

/// What was drawn where
#[derive(Default)]
pub struct Places {
    bar: Parts,
    side: Parts,
    tree: Parts,
    notice: Parts,
    middle: Parts,
    items: Parts,
    bottom: Parts,
    titles: Parts,
    pub sheet: Parts,
}

/// Whether there is something to open in other programs
pub fn has_file(domain: &Domain) -> bool {
    domain.own.is_some() || domain.mistake.is_some()
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr_now!(NAME)),
        val("app-id", APP),
        val("width", "980"),
        val("height", "660"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "380"),
        val("min-height", "380"),
    ];
    let body = byo_kit::page::window("row", "keydown,resize");
    // The right button of the pointer shows a menu.
    let with_menu = [
        val("class", "w-full flex-1 min-h-0 flex-col"),
        val("events", "pointerdown"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let side = |page: &mut Page| {
                split::phone_bar(page, "w", tr_now!(NAME));
                page.view("side-top", split::ABOVE_LIST, |_| ());
                page.put_with("view", "tree-box", &with_menu, |page| {
                    let class = val("class", "w-full flex-1 min-h-0");
                    page.put(
                        "source-list",
                        "tree",
                        &[val("count", "0"), flag("tree"), class],
                    );
                });
            };
            split::split_at(page, APP, 260, Route::At("/"), side, |page| {
                page.view("right", "w-full flex-1 min-h-0 flex-col", |page| {
                    let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0";
                    let bar = [val("name", APP), val("window", "w"), val("class", class)];
                    page.put("toolbar", "bar-top", &bar);
                    page.view("notice", "w-full shrink-0 flex-col", |_| ());
                    page.put_with("view", "middle", &with_menu, |_| ());
                    page.view("bottom", "w-full shrink-0 flex-col", |_| ());
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

pub fn all(app: &mut App, page: &mut Page) {
    let has_side = !app.is_narrow() || !app.is_in_content;
    let has_right = !app.is_narrow() || app.is_in_content;
    let panes = Panes::of(has_side, has_right);
    split::show(page, panes);
    split::go(page, &app.route());
    let domain = app.current().filter(|d| has_file(d));
    let path = titles::path(domain.map(|d| Path::new(&d.file)));
    page.patch("app-window", "w", &[path]);

    // While it slides away, it stays as it was.
    if panes != Panes::Sidebar {
        let parts = split::with_toggle(bar(app), panes);
        app.parts.bar.update_in("toolbar", "bar-top", parts, page);
    }
    let parts = side(app);
    app.parts.side.update("side-top", parts, page);
    tree(app, page);
    let parts = notice(app);
    app.parts.notice.update("notice", parts, page);
    middle(app, page);
    let mut parts: Vec<Part> = details(app).into_iter().collect();
    parts.push(status(app));
    app.parts.bottom.update("bottom", parts, page);
    let parts = menus(app);
    app.parts.titles.update_in("menu", "bar", parts, page);
    if let Some(sheet) = app.sheet.as_ref().filter(|s| !s.is_alert()) {
        let parts = sheet.rows(&app.domains);
        app.parts.sheet.update("sheet-body", parts, page);
    }
}

fn bar(app: &App) -> Vec<Part> {
    let icon = |page: &mut Page, name: &str, icon: &str, label: &str| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", !app.can(name));
        page.put("button", &format!("tb-{name}"), &props);
    };
    let button = |name: &'static str, image: &'static str, label: &'static str| {
        Part::new("button", format!("tb-{name}"), |_, page| {
            icon(page, name, image, label);
        })
    };
    let mut all = Vec::new();
    if app.is_narrow() {
        all.push(button(
            "back",
            "sf:chevron.left fd:go-previous",
            tr!("Back"),
        ));
    }
    // Translators: A button that goes to the folder above
    all.push(button("up", "sf:arrow.up fd:go-up", tr!("Up")));
    let address = app.address();
    all.push(Part::new("toolbar-item", "place", |id, page| {
        let props = [
            val("name", "address"),
            val("label", tr!("Address")),
            val("min-width", "160"),
            flag("flexible"),
            flag("always"),
            flag("field"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            let props = [
                val("value", &*address),
                val("placeholder", tr!("Example: appearance.accent")),
                val("spelling", "off"),
                val("events", "input,change"),
                val("variant", "bubble"),
                val("class", "w-full"),
            ];
            let id = format!("address-{}", app.address_field);
            page.put("text-field", &id, &props);
        });
    }));
    all.push(Part::new("button-group", "steps", |id, page| {
        let props = [val("label", tr!("Undo and Redo")), flag("separators")];
        page.put_with("button-group", id, &props, |page| {
            icon(
                page,
                "undo",
                "sf:arrow.uturn.backward fd:edit-undo",
                tr!("Undo"),
            );
            icon(
                page,
                "redo",
                "sf:arrow.uturn.forward fd:edit-redo",
                tr!("Redo"),
            );
        });
    }));
    // Translators: A key is the name of a setting in a file
    all.push(button("new", "sf:plus fd:list-add", tr!("New Key")));
    all
}

fn do_button(name: &str, label: &str, variant: &str, page: &mut Page) {
    let props = [
        val("label", label),
        val("size", "sm"),
        val("variant", variant),
    ];
    page.put("button", &format!("do-{name}"), &props);
}

fn side(app: &App) -> Vec<Part> {
    let field = Part::new("text-field", format!("find-{}", app.find), |id, page| {
        let props = [
            val("placeholder", tr!("Search")),
            val("purpose", "search"),
            val("spelling", "off"),
            val("events", "input,change"),
            val("variant", "bubble"),
            val("class", "w-full"),
        ];
        page.put("text-field", id, &props);
    });
    let mut all = vec![split::search_row(field)];
    if app.is_narrow() && app.is_searching() {
        let label = trn!(
            "Show {count} Result",
            "Show {count} Results",
            app.hits.len()
        );
        all.push(Part::new("button", "do-results", |_, page| {
            do_button("results", &label, "default", page);
        }));
    }
    all
}

/// The folders at the left
fn tree(app: &mut App, page: &mut Page) {
    // In a narrow window, one can choose the same again.
    let is_shown = !(app.is_searching() || app.is_narrow() && !app.is_in_content);
    let at = app.node_at().filter(|_| is_shown);
    let props = [
        val("count", app.nodes.len().to_string()),
        val("selected", at.map_or(String::new(), |i| i.to_string())),
    ];
    page.patch("source-list", "tree", &props);
    let (first, end) = app.tree_range;
    let range = first.min(app.nodes.len())..end.min(app.nodes.len());
    let items = range.map(|i| {
        let node = &app.nodes[i];
        let domain = match &node.place {
            Place::Domain(name) => app.domains.get(name),
            _ => None,
        };
        Part::new("source-item", format!("t-{i}"), |id, page| {
            let props = [val("index", i.to_string()), val("label", &*node.name)];
            page.put_with("source-item", id, &props, |page| {
                draw_node(i, id, node, domain, page);
            });
        })
    });
    let items = items.collect();
    app.parts.tree.update_in("source-list", "tree", items, page);
}

fn draw_node(i: usize, id: &str, node: &Node, domain: Option<&Domain>, page: &mut Page) {
    page.slot("start", |page| {
        // Lines show which folder something is in, below the chevrons of those around it.
        let class = "self-stretch flex-row items-center gap-1.5 shrink-0";
        page.view(&format!("{id}-start"), class, |page| {
            for depth in 0..node.depth {
                let class = "w-4 self-stretch flex-row justify-center shrink-0";
                page.view(&format!("{id}-g{depth}"), class, |page| {
                    let class = "w-px self-stretch bg-line";
                    page.view(&format!("{id}-l{depth}"), class, |_| ());
                });
            }
            page.row_button(&format!("tw-{i}"), node.is_open);
            let name = match (&node.place, node.is_open) {
                (Place::Root, _) => "sf:desktopcomputer fd:computer",
                (_, Some(true)) => "fd:folder-open fd:folder",
                _ => "fd:folder",
            };
            picture(&format!("{id}-icon"), name, page);
        });
    });
    page.slot("label", |page| {
        let color = match domain {
            Some(domain) => color(has_file(domain)),
            None => "text-fg",
        };
        let class = format!("text-sm truncate flex-1 min-w-0 {color}");
        page.text(&format!("{id}-name"), &node.name, &class);
        if domain.is_some_and(|d| d.mistake.is_some()) {
            let name = "sf:exclamationmark.triangle fd:dialog-warning";
            picture(&format!("{id}-mistake"), name, page);
        }
    });
}

fn picture(id: &str, name: &str, page: &mut Page) {
    let props = [
        val("name", name),
        val("size", "16"),
        val("class", "shrink-0"),
    ];
    page.put("icon", id, &props);
}

/// The icon for what a value is
fn look(id: &str, look: &Look, page: &mut Page) {
    let mut tile = |text: &str, color: &str| {
        // They look the same in the light and the dark, as icons do.
        let class = format!(
            "w-4 h-4 flex-row items-center justify-center shrink-0 rounded-[4px] overflow-clip {color}"
        );
        page.view(id, &class, |page| {
            let class = "text-[10px] font-bold leading-none text-white whitespace-nowrap";
            page.text(&format!("{id}-t"), text, class);
        });
    };
    match look {
        Look::Text => tile("ab", "bg-rose-600"),
        Look::Number => tile("01", "bg-blue-600"),
        Look::Path => tile("/", "bg-teal-600"),
        Look::Color(color) => {
            let class = "w-4 h-4 shrink-0 rounded-[4px] border border-line-strong";
            let props = [val("class", class), val("background-color", &**color)];
            page.put("view", id, &props);
        }
        Look::Folder => picture(id, "fd:folder", page),
        Look::Switch => picture(id, "sf:switch.2 fd:preferences-other", page),
        Look::Date => picture(id, "sf:calendar fd:x-office-calendar", page),
        Look::List => picture(id, "sf:list.bullet fd:view-list", page),
    }
}

/// What is wrong with the address or with the file
fn notice(app: &App) -> Vec<Part> {
    let mut all = Vec::new();
    if let Some(lost) = &app.lost {
        let text = format!("“{lost}” doesn’t exist.");
        all.push(Part::new("text", "lost", |id, page| {
            page.text(id, &text, "text-sm text-danger px-4 pb-2 truncate");
        }));
    }
    let domain = app.place.domain().and_then(|d| app.domains.get(d));
    let mistake = domain.and_then(|d| d.mistake.as_deref());
    let Some(mistake) = mistake.filter(|_| !app.is_searching()) else {
        return all;
    };
    // The rest is a drawing of where it is.
    let first = mistake.lines().next().unwrap_or_default();
    let last = mistake.lines().last().unwrap_or_default();
    let what = if first == last {
        first.to_owned()
    } else {
        format!("{first}: {last}")
    };
    all.push(Part::new("view", "wrong", |id, page| {
        let class = "mx-4 mb-3 flex-row items-center gap-3 px-4 py-3 rounded-xl bg-warning/15";
        page.view(id, class, |page| {
            page.view("wrong-box", "flex-1 min-w-0 flex-col gap-0.5", |page| {
                let text = tr!("This file contains an error. The previous settings are used until it’s corrected.");
                page.text("wrong-text", text, "text-sm text-fg");
                page.text("wrong-what", &what, SMALL);
            });
            do_button("file", tr!("Open File"), "default", page);
        });
    }));
    all
}

/// Whether there is no list
pub fn is_empty(app: &App) -> bool {
    match app.is_searching() {
        true => app.hits.is_empty(),
        false => app.lines.is_empty(),
    }
}

fn middle(app: &mut App, page: &mut Page) {
    let list = app.list_id();
    if is_empty(app) {
        let empty = match (app.service.is_some(), app.is_searching(), app.only_own) {
            (false, ..) => Empty::line(tr!(
                "Settings aren’t available because byo-settings isn’t running."
            )),
            (_, true, _) => Empty::new(tr!("No results")),
            (_, _, true) => Empty::new(tr!("No changed settings")),
            _ => Empty::new(tr!("No keys")),
        };
        app.parts.items.clear();
        app.range = (0, 0);
        return app
            .parts
            .middle
            .update("middle", vec![empty.part("empty")], page);
    }
    let is_searching = app.is_searching();
    let (name, second) = match (is_searching, app.is_narrow()) {
        (true, false) => (230, 170),
        (true, true) => (150, 110),
        (false, false) => (240, 100),
        (false, true) => (170, 76),
    };
    let (id, label) = match is_searching {
        true => ("place", tr!("Folder")),
        // Translators: The kind of value, such as a number or text; not the verb
        false => ("kind", tr!("Type")),
    };
    let columns = format!(
        "name={} {name}\n{id}={label} {second}\ndata={}",
        tr!("Name"),
        // Translators: Column with the values of settings
        tr!("Data")
    );
    let table = Part::new("list-view", list.clone(), |id, page| {
        let props = [
            val("columns", columns),
            val("item-height", "24"),
            val("class", "w-full flex-1 min-h-0"),
        ];
        page.put("list-view", id, &props);
    });
    if !app.parts.middle.has(&list) {
        app.parts.items.clear();
    }
    app.parts.middle.update("middle", vec![table], page);
    let count = app.count();
    let at = app.at().map_or(String::new(), |i| i.to_string());
    let props = [val("count", count.to_string()), val("selected", at)];
    page.patch("list-view", &list, &props);
    let range = app.range.0.min(count)..app.range.1.min(count);
    let items = range.map(|i| match is_searching {
        true => found(app, i),
        false => row(app, i),
    });
    let items = items.collect();
    app.parts.items.update_in("list-view", &list, items, page);
}

fn cell(page: &mut Page, slot: &str, id: &str, text: &str, class: &str) {
    page.slot(slot, |page| {
        page.text(
            &format!("{id}-{slot}"),
            text,
            &format!("text-sm truncate {class}"),
        );
    });
}

/// What someone has chosen stands out from what is only a default.
fn color(is_own: bool) -> &'static str {
    match is_own {
        true => "text-fg",
        false => "text-fg-muted",
    }
}

fn name_cell(page: &mut Page, id: &str, sign: &Look, name: &str, is_own: bool) {
    page.slot("name", |page| {
        let class = "w-full min-w-0 flex-row items-center gap-2";
        page.view(&format!("{id}-box"), class, |page| {
            look(&format!("{id}-look"), sign, page);
            let weight = if is_own { "font-medium" } else { "" };
            let class = format!("text-sm truncate {} {weight}", color(is_own));
            page.text(&format!("{id}-name"), name, &class);
        });
    });
}

fn found(app: &App, i: usize) -> Part {
    let hit = &app.hits[i];
    Part::new("list-item", format!("f-{i}"), |id, page| {
        page.put_with("list-item", id, &[val("index", i.to_string())], |page| {
            let (name, tables) = hit.path.split_last().expect("a key has a name");
            let mut place = vec![hit.domain.as_str()];
            place.extend(tables.iter().map(String::as_str));
            name_cell(page, id, &hit.look, name, hit.is_own);
            cell(page, "place", id, &place.join(" › "), "text-fg-muted");
            cell(page, "data", id, &hit.text, color(hit.is_own));
        });
    })
}

fn row(app: &App, i: usize) -> Part {
    let line = &app.lines[i];
    Part::new("list-item", format!("r-{i}"), |id, page| {
        page.put_with("list-item", id, &[val("index", i.to_string())], |page| {
            name_cell(page, id, &line.look, &line.name, line.is_own);
            cell(page, "kind", id, line.kind, "text-fg-muted");
            let text = match line.look {
                Look::Switch if line.text == "true" => tr!("Yes"),
                Look::Switch => tr!("No"),
                _ => line.text.as_str(),
            };
            cell(page, "data", id, text, color(line.is_own));
        });
    })
}

/// What the selected key or the domain is about
fn details(app: &App) -> Option<Part> {
    let part = match app.value() {
        Some((domain, path, value)) => {
            let known = known::find(&domain.name, &path[0]);
            // Not translated, as these are the names in TOML
            let facts = format!("TOML {} · {}", toml_type(value), default(domain, path));
            let reset = domain.is_own(path).then(|| match domain.default(path) {
                Some(_) => tr!("Restore Default"),
                None => tr!("Remove"),
            });
            Part::new("view", "details", |id, page| {
                let name = path.last().map_or("", String::as_str);
                describe(id, name, known.map(|k| k.about()), &facts, page, |page| {
                    do_button("change", tr!("Edit…"), "default", page);
                    if let Some(label) = reset {
                        do_button("reset", label, "default", page);
                    }
                });
            })
        }
        None => {
            let name = app.current_name()?;
            let domain = app.domains.get(name)?;
            let about = known::about(name).unwrap_or(tr!("Settings of another app"));
            let facts = match has_file(domain) {
                true => domain.file.as_str(),
                false => tr!("No changes"),
            };
            Part::new("view", "details", |id, page| {
                describe(id, name, Some(about), facts, page, |_| ());
            })
        }
    };
    Some(part)
}

fn describe(
    id: &str,
    name: &str,
    about: Option<&str>,
    facts: &str,
    page: &mut Page,
    buttons: impl FnOnce(&mut Page),
) {
    let class = "w-full flex-row items-center gap-3 px-4 py-2.5 border-t border-line-faint";
    page.view(id, class, |page| {
        page.view("details-text", "flex-1 min-w-0 flex-col gap-0.5", |page| {
            let class = "text-sm font-semibold text-fg truncate w-full";
            page.text("details-name", name, class);
            if let Some(about) = about {
                page.text("details-about", about, "text-xs text-fg w-full");
            }
            page.text("details-facts", facts, &format!("{SMALL} truncate w-full"));
        });
        page.view("details-do", "flex-row gap-2 shrink-0", buttons);
    });
}

/// What the value would be otherwise
fn default(domain: &Domain, path: &[String]) -> String {
    let Some((value, origin)) = domain.default(path) else {
        return tr!("No default").to_owned();
    };
    let text = match short(value) {
        // Translators: A default value, as in “Default: empty”
        text if text.is_empty() => trc!("value", "empty").to_owned(),
        text => text,
    };
    match (domain.is_own(path), origin) {
        // Translators: “global” is the name of a domain and stays as it is
        (true, Origin::Global) => tr!("Default: {value}, from “global”", value = text),
        (true, _) => tr!("Default: {value}", value = text),
        // Translators: “global” is the name of a domain and stays as it is
        (false, Origin::Global) => tr!("Default value, from “global”").to_owned(),
        (false, _) => tr!("Default value").to_owned(),
    }
}

/// How much there is
fn status(app: &App) -> Part {
    let text = if app.is_searching() {
        trn!("{count} result", "{count} results", app.hits.len())
    } else {
        let is_in_domain = app.place.domain().is_some();
        // A domain can have others in it, which aren't its keys.
        let is_key = |p: &Place| matches!(p, Place::Key(..));
        let lines = app.lines.iter();
        let counted = lines.filter(|l| !is_in_domain || is_key(&l.place));
        let (mut all, mut changed) = (0, 0);
        for line in counted {
            all += 1;
            changed += usize::from(line.is_own);
        }
        match is_in_domain {
            true => trn!(
                "{count} key, {changed, number} changed",
                "{count} keys, {changed, number} changed",
                all,
                changed
            ),
            false => trn!(
                "{count} folder, {changed, number} changed",
                "{count} folders, {changed, number} changed",
                all,
                changed
            ),
        }
    };
    let filter = app
        .only_own
        .then_some(tr!("Only changed settings are shown"));
    Part::new("view", "status", |id, page| {
        let class = "w-full flex-row items-center justify-between gap-3 px-4 pt-1.5 pb-safe-or-2 \
                     border-t border-line-faint bg-raised rounded-ee-concentric";
        page.view(id, class, |page| {
            page.text("status-count", &text, SMALL);
            if let Some(filter) = filter {
                page.text("status-filter", filter, &format!("{SMALL} truncate"));
            }
        });
    })
}

fn menus(app: &App) -> Vec<Part> {
    let menus = MENUS.iter().map(|(title, items)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with(
                "menu-item",
                id,
                &byo_kit::bar::title(byo_kit::here!(), title),
                |page| {
                    draw_items(app, "menu", title, items, page);
                },
            );
        })
    });
    menus.collect()
}

fn draw_items(app: &App, start: &str, title: &str, items: &[Item], page: &mut Page) {
    byo_kit::menus::items(byo_kit::here!(), page, start, title, items, |item| {
        if item.name == "copy-value" {
            item.standard = "copy";
        }
        item.disable(!app.can(item.name));
        if item.name == "only-own" {
            item.check(app.only_own);
        }
        if item.name == "new" {
            let all = NEW.iter().map(|(name, label, _)| {
                let mut props = vec![val("label", tr_now!(label))];
                flag_if(&mut props, "disabled", !app.can(name));
                (format!("{start}-{name}"), props)
            });
            item.inside = all.collect();
        }
    });
}

/// A menu for what is selected, where the event was
pub fn popup(app: &App, event: &[Prop], page: &mut Page) {
    byo_kit::context::open_with("popup", event, page, |page| {
        draw_items(app, "pop", "popup", &POPUP, page);
    });
}

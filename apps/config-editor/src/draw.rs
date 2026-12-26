//! What the window looks like.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if};
use byo_kit::props::get;

use super::{APP, About, App, Editor, NAME, Sheet, known};
use crate::domain::{Domain, Origin};
use crate::value::{KINDS, Kind, Shape, short};

/// Narrower windows have either the domains or what is in one.
pub const NARROW: f64 = 680.0;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 3] = [
    (
        "File",
        &[
            ("new", "New key…", "Ctrl+N"),
            ("domain", "New domain…", "Ctrl+Shift+N"),
            LINE,
            ("import", "Import…", "Ctrl+O"),
            ("export", "Export…", "Ctrl+Shift+S"),
            LINE,
            ("edit", "Open in text editor", "Ctrl+E"),
            ("show", "Show in Files", "Ctrl+R"),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "Edit",
        &[
            ("undo", "Undo", "Ctrl+Z"),
            ("redo", "Redo", "Ctrl+Shift+Z"),
            LINE,
            ("copy-value", "Copy value", "Ctrl+C"),
            ("copy-command", "Copy as command", "Ctrl+Shift+C"),
            LINE,
            ("rename", "Rename…", "F2"),
            ("reset", "Remove, or use default", "Ctrl+Backspace"),
            ("clear", "Use defaults for the whole domain", ""),
            LINE,
            ("find", "Find", "Ctrl+F"),
        ],
    ),
    (
        "View",
        &[
            ("only-own", "Only what was changed", "Ctrl+Shift+H"),
            LINE,
            ("toolbar", "Customize toolbar…", ""),
        ],
    ),
];

/// Those for the right button
const POPUP: [Item; 7] = [
    ("copy-value", "Copy value", "Ctrl+C"),
    ("copy-command", "Copy as command", "Ctrl+Shift+C"),
    LINE,
    ("new", "New key…", "Ctrl+N"),
    ("rename", "Rename…", "F2"),
    LINE,
    ("reset", "Remove, or use default", "Ctrl+Backspace"),
];

const SMALL: &str = "text-xs text-fg-muted";

/// What was drawn where
#[derive(Default)]
pub struct Places {
    bar: Parts,
    side: Parts,
    domains: Parts,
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
        val("title", NAME),
        val("app-id", APP),
        val("width", "980"),
        val("height", "660"),
        val("decorations", "overlay"),
        val("bar-height", "52"),
        val("min-width", "380"),
        val("min-height", "380"),
    ];
    let class = "relative w-full h-full flex-row bg-surface rounded-concentric overflow-clip";
    let body = [
        val("class", class),
        val("events", "keydown,resize"),
        flag("focusable"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            page.view("side", "hidden", |page| {
                let class = "w-full flex-col shrink-0 px-3 gap-2 pb-2";
                page.view("side-top", class, |_| ());
                let list = [
                    val("count", "0"),
                    val("item-height", "44"),
                    val("class", "w-full flex-1 min-h-0"),
                ];
                page.put("list-view", "domains", &list);
            });
            page.view("right", "flex-1 min-w-0 h-full flex-col", |page| {
                let class = "w-full h-safe-top-or-13 px-safe-top-or-3 shrink-0";
                let bar = [val("name", APP), val("window", "w"), val("class", class)];
                page.put("toolbar", "bar-top", &bar);
                page.view("notice", "w-full shrink-0 flex-col", |_| ());
                let middle = [
                    val("class", "w-full flex-1 min-h-0 flex-col"),
                    val("events", "pointerdown"),
                ];
                page.put_with("view", "middle", &middle, |_| ());
                page.view("bottom", "w-full shrink-0 flex-col", |_| ());
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

pub fn all(app: &mut App, page: &mut Page) {
    let has_side = !app.is_narrow() || !app.is_in_content;
    let has_right = !app.is_narrow() || app.is_in_content;
    let class = match (has_side, has_right) {
        (false, _) => "hidden",
        (_, false) => "w-full h-full flex-col bg-raised rounded-concentric",
        _ => {
            "w-[250px] h-full shrink-0 flex-col border-r border-line-faint bg-raised rounded-l-concentric"
        }
    };
    page.patch("view", "side", &[val("class", class)]);
    let class = match has_right {
        true => "flex-1 min-w-0 h-full flex-col",
        false => "hidden",
    };
    // The buttons of the window are over the side, if it is there.
    let corners = match has_side {
        true => "0 inherit inherit inherit",
        false => "inherit",
    };
    let right = [val("class", class), val("safe-corners", corners)];
    page.patch("view", "right", &right);

    let parts = bar(app);
    app.parts.bar.update_in("toolbar", "bar-top", parts, page);
    let parts = side(app);
    app.parts.side.update("side-top", parts, page);
    domains(app, page);
    let parts = notice(app);
    app.parts.notice.update("notice", parts, page);
    middle(app, page);
    let parts = bottom(app);
    app.parts.bottom.update("bottom", parts, page);
    let parts = menus(app);
    app.parts.titles.update_in("menu", "bar", parts, page);
    if let Some(sheet) = &app.sheet {
        let parts = sheet_rows(sheet, app);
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
        all.push(button("back", "sf:chevron.left fd:go-previous", "Back"));
    }
    let (title, note) = match app.is_searching() {
        true => ("Search", count(app.hits.len(), "key")),
        false => {
            let about = known::about(&app.chosen).unwrap_or_default();
            (app.chosen.as_str(), about.to_owned())
        }
    };
    all.push(Part::new("toolbar-item", "title", |id, page| {
        let props = [
            val("label", "Title"),
            val("min-width", "100"),
            val("class", "flex-col items-start px-1"),
            flag("flexible"),
            flag("always"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            let class = "text-sm font-semibold text-fg truncate";
            page.text("title-name", title, class);
            page.text("title-note", &note, &format!("{SMALL} truncate"));
        });
    }));
    all.push(Part::new("button-group", "steps", |id, page| {
        let props = [val("label", "Undo and redo"), flag("separators")];
        page.put_with("button-group", id, &props, |page| {
            icon(page, "undo", "sf:arrow.uturn.backward fd:edit-undo", "Undo");
            icon(page, "redo", "sf:arrow.uturn.forward fd:edit-redo", "Redo");
        });
    }));
    all.push(button(
        "edit",
        "sf:doc.text fd:text-editor",
        "Open in text editor",
    ));
    all.push(button("new", "sf:plus fd:list-add", "New key"));
    all
}

fn count(n: usize, of: &str) -> String {
    match n {
        0 => format!("No {of}s"),
        1 => format!("1 {of}"),
        n => format!("{n} {of}s"),
    }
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
    let mut all = vec![
        Part::new("view", "side-space", |id, page| {
            page.view(id, "w-full h-safe-top-or-3 shrink-0", |_| ());
        }),
        Part::new("text-field", format!("find-{}", app.find), |id, page| {
            let props = [
                val("placeholder", "Search everything"),
                val("spelling", "off"),
                val("events", "input,change"),
                val("class", "w-full"),
            ];
            page.put("text-field", id, &props);
        }),
    ];
    if app.is_narrow() && app.is_searching() {
        let label = format!("Show {}", count(app.hits.len(), "result").to_lowercase());
        all.push(Part::new("button", "do-results", |_, page| {
            do_button("results", &label, "default", page);
        }));
    }
    all
}

/// The list at the left
fn domains(app: &mut App, page: &mut Page) {
    let names = app.shown_domains();
    // In a narrow window, one can choose the same again.
    let is_shown = !(app.is_searching() || app.is_narrow() && !app.is_in_content);
    let at = app.domain_at().filter(|_| is_shown);
    let props = [
        val("count", names.len().to_string()),
        val("selected", at.map_or(String::new(), |i| i.to_string())),
    ];
    page.patch("list-view", "domains", &props);
    let (first, end) = app.domains_range;
    let range = first.min(names.len())..end.min(names.len());
    let items = range.filter_map(|i| {
        let domain = app.domains.get(&names[i])?;
        let item = Part::new("list-item", format!("d-{i}"), |id, page| {
            let class = "w-full h-full flex-row items-center px-3 gap-2";
            let props = [val("index", i.to_string()), val("class", class)];
            page.put_with("list-item", id, &props, |page| {
                draw_domain(id, domain, page);
            });
        });
        Some(item)
    });
    let items = items.collect();
    app.parts
        .domains
        .update_in("list-view", "domains", items, page);
}

fn draw_domain(id: &str, domain: &Domain, page: &mut Page) {
    let count = domain.count();
    let color = if has_file(domain) {
        "text-fg"
    } else {
        "text-fg-muted"
    };
    let about = known::about(&domain.name).unwrap_or("Of another program");
    page.view(&format!("{id}-text"), "flex-1 min-w-0 flex-col", |page| {
        let class = format!("text-sm font-medium {color} truncate w-full");
        page.text(&format!("{id}-name"), &domain.name, &class);
        let class = format!("{SMALL} truncate w-full");
        page.text(&format!("{id}-about"), about, &class);
    });
    if domain.mistake.is_some() {
        let icon = [
            val("name", "sf:exclamationmark.triangle fd:dialog-warning"),
            val("size", "16"),
            val("class", "shrink-0"),
        ];
        page.put("icon", &format!("{id}-mistake"), &icon);
    } else if count > 0 {
        let class = "text-xs text-fg-faint shrink-0";
        page.text(&format!("{id}-count"), &count.to_string(), class);
    }
}

/// What is wrong with the file
fn notice(app: &App) -> Vec<Part> {
    let mistake = app.current().and_then(|d| d.mistake.as_deref());
    let Some(mistake) = mistake.filter(|_| !app.is_searching()) else {
        return Vec::new();
    };
    // The rest is a drawing of where it is.
    let first = mistake.lines().next().unwrap_or_default();
    let last = mistake.lines().last().unwrap_or_default();
    let what = if first == last {
        first.to_owned()
    } else {
        format!("{first}: {last}")
    };
    vec![Part::new("view", "wrong", |id, page| {
        let class = "mx-4 mb-3 flex-row items-center gap-3 px-4 py-3 rounded-xl bg-warning/15";
        page.view(id, class, |page| {
            page.view("wrong-box", "flex-1 min-w-0 flex-col gap-0.5", |page| {
                let text = "The file has a mistake in it. What was in it before counts until that is corrected.";
                page.text("wrong-text", text, "text-sm text-fg");
                page.text("wrong-what", &what, SMALL);
            });
            do_button("edit", "Open file", "default", page);
        });
    })]
}

/// Whether there is no list
pub fn is_empty(app: &App) -> bool {
    match app.is_searching() {
        true => app.hits.is_empty(),
        false => app.rows.is_empty(),
    }
}

fn middle(app: &mut App, page: &mut Page) {
    let list = app.list_id();
    if is_empty(app) {
        let text = match (app.service.is_some(), app.is_searching(), app.only_own) {
            (false, ..) => "Nothing here keeps settings. Is byo-settings running?",
            (_, true, _) => "There is no key like this.",
            (_, _, true) => "Nothing was changed here.",
            _ => "There are no keys here.",
        };
        let part = Part::new("view", "empty", |id, page| {
            let class = "w-full h-full flex-col items-center justify-center p-6";
            page.view(id, class, |page| {
                page.text("empty-text", text, "text-sm text-fg-muted text-center");
            });
        });
        app.parts.items.clear();
        app.range = (0, 0);
        return app.parts.middle.update("middle", vec![part], page);
    }
    let is_searching = app.is_searching();
    let columns = match (is_searching, app.is_narrow()) {
        (true, false) => "domain=Domain 150\nkey=Key 220\nvalue=Value",
        (true, true) => "domain=Domain 110\nkey=Key 140\nvalue=Value",
        (false, false) => "key=Key 270\nkind=Type 100\nvalue=Value",
        (false, true) => "key=Key 190\nvalue=Value",
    };
    let table = Part::new("list-view", list.clone(), |id, page| {
        let props = [
            val("columns", columns),
            val("item-height", "28"),
            val("class", "w-full flex-1 min-h-0 px-2"),
        ];
        page.put("list-view", id, &props);
    });
    if !app.parts.middle.has(&list) {
        app.parts.items.clear();
    }
    app.parts.middle.update("middle", vec![table], page);
    let count = if is_searching {
        app.hits.len()
    } else {
        app.rows.len()
    };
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

fn found(app: &App, i: usize) -> Part {
    let hit = &app.hits[i];
    Part::new("list-item", format!("f-{i}"), |id, page| {
        page.put_with("list-item", id, &[val("index", i.to_string())], |page| {
            cell(page, "domain", id, &hit.domain, "text-fg-muted");
            cell(page, "key", id, &hit.path.join(" › "), color(hit.is_own));
            cell(page, "value", id, &hit.text, color(hit.is_own));
        });
    })
}

fn row(app: &App, i: usize) -> Part {
    let row = &app.rows[i];
    let has_kind = !app.is_narrow();
    Part::new("list-item", format!("r-{i}"), |id, page| {
        page.put_with("list-item", id, &[val("index", i.to_string())], |page| {
            page.slot("key", |page| {
                let class = "w-full min-w-0 flex-row items-center gap-1";
                page.view(&format!("{id}-box"), class, |page| {
                    let space = [
                        val("width", ((row.path.len() - 1) * 16).to_string()),
                        val("class", "shrink-0"),
                    ];
                    page.put("view", &format!("{id}-space"), &space);
                    let class = "w-4 h-5 items-center justify-center shrink-0";
                    match row.is_open {
                        Some(is_open) => page.press(&format!("tw-{i}"), class, |page| {
                            let sign = if is_open { "▾" } else { "▸" };
                            page.text(&format!("tws-{i}"), sign, "text-base text-fg-muted");
                        }),
                        None => page.view(&format!("{id}-none"), class, |_| ()),
                    }
                    let name = row.path.last().map_or("", String::as_str);
                    let weight = if row.is_own { "font-medium" } else { "" };
                    let class = format!("text-sm truncate {} {weight}", color(row.is_own));
                    page.text(&format!("{id}-key"), name, &class);
                });
            });
            if has_kind {
                cell(page, "kind", id, row.kind.label(), "text-fg-muted");
            }
            cell(page, "value", id, &row.text, color(row.is_own));
        });
    })
}

fn select(id: &str, options: &[(&str, &str)], value: Option<&str>, class: &str, page: &mut Page) {
    // A line for each, and what is before the first = is the value.
    let options: Vec<String> = options.iter().map(|(v, l)| format!("{v}={l}")).collect();
    let mut props = vec![val("options", options.join("\n")), val("class", class)];
    match value {
        Some(value) => props.push(val("value", value)),
        None => props.extend([val("value", ""), val("placeholder", "Choose")]),
    }
    page.put("select", id, &props);
}

/// What the selected key is about, and what changes it
fn bottom(app: &App) -> Vec<Part> {
    let (Some(editor), Some((domain, path, value))) = (&app.editor, app.value()) else {
        return Vec::new();
    };
    let known = known::find(&domain.name, &path[0]);
    let part = Part::new("view", "editor", |id, page| {
        let class = "w-full flex-col gap-2.5 px-4 pt-3 pb-safe-or-4 border-t border-line bg-raised \
                     rounded-br-concentric";
        page.view(id, class, |page| {
            page.view(
                "editor-head",
                "w-full flex-row items-center gap-3",
                |page| {
                    page.view("editor-names", "flex-1 min-w-0 flex-col", |page| {
                        let class = "text-sm font-semibold text-fg truncate w-full";
                        page.text("editor-name", &path.join(" › "), class);
                        if let Some(known) = known {
                            page.text("editor-about", known.about, SMALL);
                        }
                    });
                    let kinds = KINDS.map(|(_, name, label)| (name, label));
                    let id = format!("kind-{}", editor.number);
                    let kind = Kind::of(value).name();
                    select(&id, &kinds, Some(kind), "w-32 shrink-0", page);
                },
            );
            let options = known.filter(|k| {
                path.len() == 1 && editor.shape == Shape::Text && !k.options.is_empty()
            });
            page.view(
                "editor-field",
                "w-full flex-row items-start gap-2",
                |page| {
                    field(editor, page);
                    if let Some(known) = options {
                        let label =
                            |o: &&'static str| (*o, if o.is_empty() { "Nothing" } else { *o });
                        let options: Vec<_> = known.options.iter().map(label).collect();
                        let now = value.as_str().filter(|v| known.options.contains(v));
                        let id = format!("pick-{}", editor.number);
                        select(&id, &options, now, "w-40 shrink-0", page);
                    }
                    if editor.shape.has_lines() {
                        do_button("apply", "Save", "default", page);
                    }
                },
            );
            if let Some(mistake) = &editor.mistake {
                page.text("editor-mistake", mistake, "text-xs text-danger");
            }
            page.view(
                "editor-foot",
                "w-full flex-row flex-wrap items-center gap-1",
                |page| {
                    let class = format!("{SMALL} flex-1 min-w-32 truncate");
                    page.text("editor-default", &default(domain, path), &class);
                    do_button("copy-command", "Copy as command", "ghost", page);
                    if domain.is_own(path) {
                        do_button("rename", "Rename…", "ghost", page);
                        let label = match domain.default(path) {
                            Some(_) => "Use default",
                            None => "Remove",
                        };
                        do_button("reset", label, "ghost", page);
                    }
                },
            );
        });
    });
    vec![part]
}

/// What the value would be otherwise
fn default(domain: &Domain, path: &[String]) -> String {
    let Some((value, origin)) = domain.default(path) else {
        return "There is no default".to_owned();
    };
    let text = match short(value) {
        text if text.is_empty() => "nothing".to_owned(),
        text => text,
    };
    let from = match origin {
        Origin::Global => ", from “global”",
        _ => "",
    };
    match domain.is_own(path) {
        true => format!("Default: {text}{from}"),
        false => format!("This is the default{from}"),
    }
}

fn field(editor: &Editor, page: &mut Page) {
    let id = format!("value-{}", editor.number);
    let hint = match editor.shape {
        Shape::Table => {
            let text = "Open it in the list to change what is in it. New keys go into the table that is selected.";
            return page.text("editor-hint", text, "text-sm text-fg-muted flex-1 min-w-0");
        }
        Shape::Switch => {
            let mut props = vec![val(
                "label",
                if editor.given == "true" { "Yes" } else { "No" },
            )];
            let is_on = editor.given == "true";
            props.push(val("checked", is_on.to_string()));
            props.push(val("class", "flex-1"));
            return page.put("switch", &id, &props);
        }
        Shape::Text => "",
        Shape::Number => "Such as 12 or 1.5",
        Shape::Date => "Such as 2026-12-24, 2026-12-24 18:00 or 18:00",
        Shape::Texts | Shape::Scalars => "One in each line",
        Shape::Raw => "[ … ], as in a TOML file",
    };
    let mut props = vec![
        val("value", &*editor.given),
        val("placeholder", hint),
        val("spelling", "off"),
        val("events", "input,change"),
        val("class", "flex-1 min-w-0"),
    ];
    match editor.shape {
        Shape::Text => props.extend([
            val("rows", "1"),
            flag("multiline"),
            flag("grow"),
            flag("submit"),
        ]),
        shape if shape.has_lines() => {
            props.extend([val("rows", "3"), flag("multiline"), flag("grow")]);
        }
        _ => {}
    }
    if props.iter().any(|p| p.key() == "multiline") {
        props.retain(|p| p.key() != "class");
        props.push(val("class", "flex-1 min-w-0 max-h-40"));
    }
    page.put("text-field", &id, &props);
}

fn menus(app: &App) -> Vec<Part> {
    let menus = MENUS.iter().map(|(title, items)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with("menu-item", id, &[val("label", *title)], |page| {
                draw_items(app, "menu", items, page);
            });
        })
    });
    menus.collect()
}

fn draw_items(app: &App, start: &str, items: &[Item], page: &mut Page) {
    for (i, (name, label, keys)) in items.iter().enumerate() {
        if *name == "-" {
            // The line below something has a name that no other menu has.
            let above = items[..i].last().map_or("", |i| i.0);
            let id = format!("{start}-line-{above}");
            page.put("menu-item", &id, &[val("type", "separator")]);
            continue;
        }
        let mut props = vec![val("label", *label)];
        props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
        flag_if(&mut props, "disabled", !app.can(name));
        if *name == "only-own" {
            props.push(val("type", "checkbox"));
            flag_if(&mut props, "checked", app.only_own);
        }
        page.put("menu-item", &format!("{start}-{name}"), &props);
    }
}

/// A menu for the selected line, where the event was
pub fn popup(app: &App, event: &[Prop], page: &mut Page) {
    let names = [("x", "client-x"), ("y", "client-y"), ("seat", "seat")];
    let props = names
        .iter()
        .filter_map(|(to, from)| Some(val(to, get(event, from)?)));
    page.put_with("popup", "popup", &props.collect::<Vec<_>>(), |page| {
        draw_items(app, "pop", &POPUP, page);
    });
}

pub fn sheet_window(sheet: &Sheet, page: &mut Page) {
    let (title, height) = match sheet.about {
        About::Warning => ("Be careful", 190),
        About::NewDomain => ("New domain", 190),
        About::NewKey(_) => ("New key", 230),
        About::Rename(_) => ("Rename", 160),
        About::Import(_) => ("Import", 210),
    };
    let window = [
        val("title", title),
        val("parent", "w"),
        val("width", "360"),
        val("height", height.to_string()),
        flag("sheet"),
        flag("modal"),
    ];
    page.put_with("app-window", "sheet", &window, |page| {
        let class = "w-full h-full flex-col gap-3 p-4 bg-surface rounded-concentric overflow-clip";
        let body = [
            val("class", class),
            val("events", "keydown"),
            flag("focusable"),
        ];
        page.put_with("view", "sheet-body", &body, |_| ());
    });
}

fn sheet_rows(sheet: &Sheet, app: &App) -> Vec<Part> {
    let own = app.domains.get(sheet.name.trim());
    let is_there = own.is_some_and(|d| d.own.is_some());
    let (title, text, ok) = match &sheet.about {
        About::Warning => (
            "Wrong values can break something".to_owned(),
            "Here is everything that programs keep, also what they never expect anyone to change. If one doesn’t work any more, undo the change or remove the key.".to_owned(),
            "Go on",
        ),
        About::NewDomain => (
            "New domain".to_owned(),
            "Usually, this is the ID of an app, such as org.example.Notes. It is saved with its first key.".to_owned(),
            "Create",
        ),
        About::NewKey(table) => {
            let place: Vec<&str> = std::iter::once(&sheet.domain)
                .chain(table)
                .map(String::as_str)
                .collect();
            (format!("New key in “{}”", place.join(" › ")), String::new(), "Create")
        }
        About::Rename(path) => (
            format!("Rename “{}”", path.last().map_or("", String::as_str)),
            String::new(),
            "Rename",
        ),
        About::Import(_) => (
            "Import settings".to_owned(),
            match is_there {
                true => "There are settings in this domain. Replace them, or only the keys that are in the file?".to_owned(),
                false => "Which domain are they for?".to_owned(),
            },
            if is_there { "Replace" } else { "Import" },
        ),
    };
    let mut all = vec![Part::new("text", "sheet-title", |id, page| {
        page.text(id, &title, "text-base font-semibold text-fg");
    })];
    if !text.is_empty() {
        all.push(Part::new("text", "sheet-text", |id, page| {
            page.text(id, &text, "text-sm text-fg-muted");
        }));
    }
    if sheet.has_name() {
        all.push(Part::new("text-field", "sheet-name", |id, page| {
            let hint = match sheet.about {
                About::NewDomain | About::Import(_) => "Domain",
                _ => "Name",
            };
            let props = [
                val("value", &*sheet.given),
                val("placeholder", hint),
                val("spelling", "off"),
                val("events", "input,change"),
                val("class", "w-full"),
            ];
            page.put("text-field", id, &props);
        }));
    }
    if matches!(sheet.about, About::NewKey(_)) {
        all.push(Part::new("select", "sheet-kind", |id, page| {
            let kinds = KINDS.map(|(_, name, label)| (name, label));
            select(id, &kinds, Some(sheet.kind.name()), "w-full", page);
        }));
    }
    if let Some(mistake) = &sheet.mistake {
        all.push(Part::new("text", "sheet-mistake", |id, page| {
            page.text(id, mistake, "text-xs text-danger");
        }));
    }
    let is_import = matches!(sheet.about, About::Import(_));
    let mut buttons = Vec::new();
    if sheet.has_name() {
        buttons.push(("cancel", "Cancel", "default"));
    }
    if is_import && is_there {
        buttons.push(("add", "Add", "default"));
    }
    buttons.push(("ok", ok, "primary"));
    all.push(Part::new("view", "sheet-foot", |id, page| {
        let class = "w-full mt-auto flex-row items-center justify-end gap-2";
        page.view(id, class, |page| {
            for (name, label, variant) in &buttons {
                let props = [val("label", *label), val("variant", *variant)];
                page.put("button", &format!("do-{name}"), &props);
            }
        });
    }));
    all
}

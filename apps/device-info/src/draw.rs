//! What the window looks like.

use std::collections::HashMap;

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if};

use crate::model::{Group, Line, SECTIONS, Shown, place_of};
use crate::{APP, App};

/// Narrower windows have either the sections or what is in one.
pub const NARROW: f64 = 620.0;
const SIDE: f64 = 224.0;

/// Those that a list has at first, before it has said what it wants
pub const FIRST: (usize, usize) = (0, 60);

/// The menu bar, as in Files: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 4] = [
    (
        "File",
        &[
            ("save", "Save report…", "Ctrl+S"),
            (
                "save-all",
                "Save report with names, addresses and serial numbers…",
                "Ctrl+Shift+S",
            ),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "Edit",
        &[
            ("copy", "Copy", "Ctrl+C"),
            ("copy-section", "Copy section", "Ctrl+Shift+C"),
            LINE,
            ("find", "Find", "Ctrl+F"),
        ],
    ),
    (
        "View",
        &[
            ("refresh", "Refresh", "Ctrl+R"),
            ("toolbar", "Customize toolbar…", ""),
        ],
    ),
    (
        "Go",
        &[
            ("previous", "Previous section", "Alt+Left"),
            ("next", "Next section", "Alt+Right"),
        ],
    ),
];

/// What was drawn before, so that only what is different is sent
#[derive(Default)]
pub struct Look {
    patches: HashMap<String, Vec<u8>>,
    bar: Parts,
    top: Parts,
    sections: Parts,
    stage: Parts,
    rows: Parts,
    /// The list that the rows are in
    list: String,
}

impl Look {
    fn patch(&mut self, kind: &str, id: &str, props: &[Prop], page: &mut Page) {
        let mut new = Page::new(());
        new.patch(kind, id, props);
        if self.patches.get(id) != Some(&new.commands) {
            page.commands.extend(&new.commands);
            self.patches.insert(id.to_owned(), new.commands);
        }
    }
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Device Info"),
        val("app-id", APP),
        val("width", "860"),
        val("height", "600"),
        val("decorations", "overlay"),
        val("bar-height", "52"),
        val("min-width", "380"),
        val("min-height", "320"),
    ];
    let body = [
        val(
            "class",
            "relative w-full h-full flex-row skin-window-content rounded-concentric overflow-clip",
        ),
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
                    val("item-height", "34"),
                    val("class", "w-full flex-1 min-h-0"),
                ];
                page.put("list-view", "sections", &list);
            });
            page.view("right", "flex-1 min-w-0 h-full flex-col", |page| {
                let class = "w-full h-safe-top-or-13 px-safe-top-or-3 shrink-0";
                let bar = [val("name", APP), val("window", "w"), val("class", class)];
                page.put("toolbar", "bar", &bar);
                page.view("stage", "w-full flex-1 min-h-0 flex-col", |_| ());
            });
        });
    });
    page.put_with("menu", "menus", &[val("window", "w")], |page| {
        for (title, items) in MENUS {
            let props = byo_kit::bar::title(title);
            page.put_with("menu-item", &format!("title-{title}"), &props, |page| {
                for (i, (name, label, keys)) in items.iter().enumerate() {
                    if *name == "-" {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("line-{title}-{i}"), &line);
                        continue;
                    }
                    let mut props = vec![val("label", *label)];
                    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                    props.extend(byo_kit::bar::standard(title, name));
                    page.put("menu-item", &format!("menu-{name}"), &props);
                }
            });
        }
    });
    // This is only there to know how large the screen is.
    let screen = [
        val("order", "-1000"),
        val(
            "class",
            "absolute left-0 top-0 w-full h-full pointer-events-none",
        ),
        val("events", "resize"),
    ];
    page.put("view", "screen", &screen);
}

pub fn all(
    look: &mut Look,
    app: &App,
    sections: &[(&'static str, Vec<Group>)],
    shown: &[Shown],
    lines: &[Line],
    page: &mut Page,
) {
    let (has_side, has_stage) = match app.is_narrow() {
        true => (!app.is_in_page, app.is_in_page),
        false => (true, true),
    };
    let class = match (has_side, has_stage) {
        (false, _) => "hidden".to_owned(),
        (_, false) => "w-full h-full flex-col bg-raised rounded-concentric".to_owned(),
        _ => format!(
            "w-[{SIDE}px] h-full shrink-0 flex-col border-r border-line-faint bg-raised \
             rounded-l-concentric"
        ),
    };
    look.patch("view", "side", &[val("class", class)], page);
    // The buttons of the window are over the side, if it is there.
    let right = [
        val(
            "class",
            match has_stage {
                true => "@container flex-1 min-w-0 h-full flex-col",
                false => "hidden",
            },
        ),
        val(
            "safe-corners",
            match has_side {
                true => "0 inherit inherit inherit",
                false => "inherit",
            },
        ),
    ];
    look.patch("view", "right", &right, page);
    let new = bar(app, shown, has_side);
    look.bar.update_in("toolbar", "bar", new, page);
    look.top.update("side-top", top(app), page);
    side(look, app, sections, page);
    stage(look, app, sections, shown, lines, page);
}

fn bar(app: &App, shown: &[Shown], has_side: bool) -> Vec<Part> {
    let button = |name: &str, icon: &str, label: &str, is_disabled: bool| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", is_disabled);
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let title = match app.is_searching() {
        true => "Found",
        false => place_of(app.section).map_or("", |i| SECTIONS[i].1),
    };
    let count: usize = shown.iter().map(|g| g.rows.len()).sum();
    let note = match (app.loading.is_some(), app.is_searching(), count) {
        (true, ..) => "Still looking…".to_owned(),
        (_, true, 1) => "1 value".to_owned(),
        (_, true, count) => format!("{count} values"),
        _ => String::new(),
    };
    let names = Part::new("toolbar-item", "names", |id, page| {
        let props = [
            val("name", "title"),
            val("label", "Title"),
            val("min-width", "90"),
            val("class", "flex-col items-start px-1"),
            flag("flexible"),
            flag("always"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            page.text("name", title, "text-sm font-semibold text-fg truncate");
            if !note.is_empty() {
                page.text("note", &note, "text-xs text-fg-muted truncate");
            }
        });
    });
    let mut all = Vec::new();
    if !has_side {
        all.push(button(
            "back",
            "sf:chevron.left fd:go-previous",
            "Sections",
            false,
        ));
    }
    all.push(names);
    all.push(button(
        "refresh",
        "sf:arrow.clockwise fd:view-refresh",
        "Refresh",
        app.loading.is_some(),
    ));
    all.push(button(
        "copy",
        "sf:doc.on.doc fd:edit-copy",
        "Copy",
        count == 0,
    ));
    all.push(button(
        "save",
        "sf:square.and.arrow.down fd:document-save",
        "Save report…",
        false,
    ));
    all
}

fn top(app: &App) -> Vec<Part> {
    let space = Part::new("view", "side-space", |id, page| {
        page.view(id, "w-full h-safe-top-or-3 shrink-0", |_| ());
    });
    let find = Part::new("text-field", "find", |id, page| {
        let props = [
            val("placeholder", "Search"),
            val("value", &*app.text),
            val("spelling", "off"),
            val("events", "input,change"),
            val("variant", "bubble"),
            val("class", "w-full"),
        ];
        page.put("text-field", id, &props);
    });
    vec![space, find]
}

fn side(look: &mut Look, app: &App, sections: &[(&'static str, Vec<Group>)], page: &mut Page) {
    let at = sections.iter().position(|(name, _)| *name == app.section);
    let at = at.filter(|_| !app.is_searching());
    let props = [
        val("count", sections.len().to_string()),
        val("selected", at.map_or(String::new(), |i| i.to_string())),
    ];
    look.patch("list-view", "sections", &props, page);
    // There are only a few, so all of them are there.
    let items = sections.iter().enumerate().map(|(i, (name, _))| {
        let (_, title, icon) = SECTIONS[place_of(name).unwrap_or(0)];
        Part::new("list-item", format!("section-{name}"), |id, page| {
            let class = "w-full h-full flex-row items-center px-3 gap-2.5";
            let props = [val("index", i.to_string()), val("class", class)];
            page.put_with("list-item", id, &props, |page| {
                let icon = [
                    val("name", icon),
                    val("size", "18"),
                    val("class", "shrink-0"),
                ];
                page.put("icon", &format!("{id}-i"), &icon);
                let class = "text-sm text-fg truncate flex-1 min-w-0";
                page.text(&format!("{id}-t"), title, class);
            });
        })
    });
    let items = items.collect();
    look.sections
        .update_in("list-view", "sections", items, page);
}

fn stage(
    look: &mut Look,
    app: &App,
    sections: &[(&'static str, Vec<Group>)],
    shown: &[Shown],
    lines: &[Line],
    page: &mut Page,
) {
    let list = app.list();
    let mut parts = Vec::new();
    if lines.is_empty() {
        let text = match (app.is_searching(), app.loading.is_some()) {
            (true, _) => "Nothing was found",
            (_, true) => "Looking at this computer…",
            _ => "There is nothing to say about this computer",
        };
        parts.push(Part::new("view", "empty", |id, page| {
            let class = "w-full h-full flex-col items-center justify-center p-6";
            page.view(id, class, |page| {
                page.text("empty-text", text, "text-sm text-fg-muted text-center");
            });
        }));
    } else {
        if app.section == "overview" && !app.is_searching() {
            let groups = sections.iter().find(|(name, _)| *name == "overview");
            let first = groups.and_then(|(_, groups)| groups.first());
            parts.extend(first.map(picture));
        }
        parts.push(Part::new("list-view", &*list, |id, page| {
            let props = [
                val("count", lines.len().to_string()),
                val("item-height", "28"),
                val("selection", "multiple"),
                val("class", "w-full flex-1 min-h-0"),
            ];
            page.put("list-view", id, &props);
        }));
    }
    let is_there = !lines.is_empty();
    if look.list != list || !is_there {
        // The items go with the list that they are in.
        look.rows.clear();
    }
    look.stage.update("stage", parts, page);
    look.list = if is_there { list } else { String::new() };
    if !is_there {
        return;
    }
    let range = app.range.0.min(lines.len())..app.range.1.min(lines.len());
    let items = range.map(|i| item(i, &lines[i], shown, &look.list));
    let items = items.collect();
    look.rows.update_in("list-view", &look.list, items, page);
}

/// What kind of computer it is, and its name
fn picture(group: &Group) -> Part {
    let icon = match group.value("Kind").unwrap_or_default() {
        "Laptop" => "sf:laptopcomputer fd:computer-laptop fd:computer",
        "Tablet" => "sf:ipad fd:tablet fd:computer",
        "Desktop" => "sf:macmini.fill sf:pc fd:computer",
        "Server" => "sf:server.rack fd:network-server fd:computer",
        "Virtual machine" => "sf:cube.transparent fd:computer",
        "Single board" => "sf:cpu fd:computer",
        _ => "sf:desktopcomputer fd:computer",
    };
    let title = ["Model", "Kind"].iter().find_map(|l| group.value(l));
    let note = ["Processor", "Memory"]
        .iter()
        .filter_map(|l| group.value(l));
    let note = note.collect::<Vec<_>>().join(", ");
    Part::new("view", "picture", |id, page| {
        let class = "w-full shrink-0 flex-row items-center gap-5 px-6 pt-2 pb-4";
        page.view(id, class, |page| {
            let icon = [
                val("name", icon),
                val("size", "72"),
                val("class", "shrink-0"),
            ];
            page.put("icon", "picture-icon", &icon);
            page.view("picture-text", "flex-1 min-w-0 flex-col gap-1", |page| {
                let class = "text-xl font-semibold text-fg truncate w-full";
                page.text("picture-title", title.unwrap_or("This computer"), class);
                let class = "text-sm text-fg-muted truncate w-full";
                page.text("picture-note", &note, class);
            });
        });
    })
}

fn item(index: usize, line: &Line, shown: &[Shown], list: &str) -> Part {
    let row = line.row.map(|i| &shown[line.at].rows[i].1);
    Part::new("list-item", format!("{list}-{index}"), |id, page| {
        let class = match row {
            Some(_) => "w-full h-full flex-row items-center gap-4 px-6",
            None => "w-full h-full flex-row items-end px-6 pb-1",
        };
        let props = [val("index", index.to_string()), val("class", class)];
        page.put_with("list-item", id, &props, |page| {
            let Some(row) = row else {
                let class = "text-sm font-semibold text-fg truncate w-full";
                page.text(&format!("{id}-t"), &line.text, class);
                return;
            };
            let label = if line.goes_on { "" } else { &*row.label };
            let class = "text-sm text-fg-muted truncate shrink-0 w-28 @lg:w-48";
            page.text(&format!("{id}-l"), label, class);
            let class = "text-sm text-fg truncate flex-1 min-w-0";
            page.text(&format!("{id}-v"), &line.text, class);
            if let Some(share) = row.share {
                let props = [
                    val("value", format!("{share:.3}")),
                    val("class", "shrink-0 w-20 @lg:w-40"),
                ];
                page.put("progress-bar", &format!("{id}-b"), &props);
            }
        });
    })
}

/// How many characters of a value fit next to its label
pub fn fitting(width: f64, is_narrow: bool) -> usize {
    let width = if is_narrow { width } else { width - SIDE };
    let label = if width < 512.0 { 112.0 } else { 192.0 };
    // Two paddings and the gap. Most letters are narrower than this.
    let space = width - label - 64.0;
    ((space / 7.4) as usize).clamp(16, 160)
}

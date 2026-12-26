//! What the window looks like.

use byo::Prop;
use byo_clipboard::keys;
use byo_clipboard::look::{self, Content};
use byo_clipboard::row::Kind;
use byo_clipboard::settings::Settings;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};

use super::{APP, App};

/// Narrower windows have either the list or what is in one.
pub const NARROW: f64 = 600.0;

/// The width of the list, and what is around a picture next to it
const SIDE: f64 = 300.0;
const AROUND: f64 = 50.0;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub static MENUS: [(&str, &[Item]); 3] = [
    (
        "File",
        &[
            ("pause", "Pause", "Ctrl+Shift+P"),
            LINE,
            (
                "clear",
                "Forget all but what is pinned",
                "Ctrl+Shift+Backspace",
            ),
            ("clear-all", "Forget everything…", ""),
            LINE,
            ("settings", "Settings…", "Ctrl+,"),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "Edit",
        &[
            ("copy", "Copy again", "Ctrl+C"),
            ("copy-plain", "Copy without styles", "Ctrl+Shift+C"),
            LINE,
            ("pin", "Pin", "Ctrl+P"),
            ("remove", "Forget", "Ctrl+Backspace"),
            LINE,
            ("find", "Find", "Ctrl+F"),
        ],
    ),
    ("View", &[("toolbar", "Customize toolbar…", "")]),
];

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Clipboard"),
        val("app-id", APP),
        val("width", "840"),
        val("height", "540"),
        val("decorations", "overlay"),
        val("bar-height", "52"),
        val("min-width", "340"),
        val("min-height", "360"),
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
                    val("item-height", look::ROW.to_string()),
                    val("class", "w-full flex-1 min-h-0"),
                ];
                page.put("list-view", "list", &list);
            });
            page.view("right", "flex-1 min-w-0 h-full flex-col", |page| {
                let class = "w-full h-safe-top-or-13 px-safe-top-or-3 shrink-0";
                let bar = [val("name", APP), val("window", "w"), val("class", class)];
                page.put("toolbar", "bar-top", &bar);
                let class = "w-full flex-1 min-h-0 flex-col gap-3 px-6 pt-1 pb-4";
                page.view("stage", class, |_| ());
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

pub fn all(app: &mut App, page: &mut Page) {
    let has_one = app.chosen.is_some();
    let class = match (app.is_narrow(), has_one) {
        (true, true) => "hidden",
        (true, false) => "w-full h-full flex-col bg-raised rounded-concentric",
        _ => {
            "w-[300px] h-full shrink-0 flex-col border-r border-line-faint bg-raised rounded-l-concentric"
        }
    };
    page.patch("view", "side", &[val("class", class)]);
    let is_alone = class == "hidden";
    let class = match app.is_narrow() && !is_alone {
        true => "hidden",
        false => "flex-1 min-w-0 h-full flex-col",
    };
    // The buttons of the window are over the side, if it is there.
    let corners = match is_alone {
        true => "inherit",
        false => "0 inherit inherit inherit",
    };
    let right = [val("class", class), val("safe-corners", corners)];
    page.patch("view", "right", &right);
    let bar = bar(app);
    app.drawn.bar.update_in("toolbar", "bar-top", bar, page);
    let side = side(app);
    app.drawn.side.update("side-top", side, page);
    list(app, page);
    let stage = stage(app);
    app.drawn.stage.update("stage", stage, page);
    if app.has_sheet {
        let rows = match app.asks_to_clear {
            true => question(),
            false => settings(app),
        };
        app.drawn.sheet.update("sheet-body", rows, page);
    }
    let menus = menus(app);
    app.drawn.menus.update_in("menu", "bar", menus, page);
}

fn text(id: &str, text: &str, class: &str) -> Part {
    Part::new("text", id, |id, page| page.text(id, text, class))
}

fn bar(app: &App) -> Vec<Part> {
    let icon = |name: &str, icon: &str, label: &str, is_disabled: bool| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", is_disabled);
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let mut all = Vec::new();
    if app.is_narrow() && app.chosen.is_some() {
        all.push(icon(
            "back",
            "sf:chevron.left fd:go-previous",
            "Back",
            false,
        ));
    }
    all.push(Part::new("toolbar-space", "space", |id, page| {
        page.put("toolbar-space", id, &[flag("flexible")]);
    }));
    let row = app.row();
    let is_none = row.is_none();
    let pin = match row.is_some_and(|r| r.is_pinned) {
        true => icon("pin", "sf:pin.slash fd:window-unpin", "Unpin", is_none),
        false => icon("pin", "sf:pin fd:window-pin", "Pin", is_none),
    };
    all.push(pin);
    all.push(icon("remove", "sf:trash fd:edit-delete", "Forget", is_none));
    all.push(icon(
        "copy",
        "sf:doc.on.doc fd:edit-copy",
        "Copy again",
        is_none,
    ));
    let (sign, label) = match app.settings.is_paused {
        true => ("sf:play fd:media-playback-start", "Keep what is copied"),
        false => ("sf:pause fd:media-playback-pause", "Pause"),
    };
    all.push(icon("pause", sign, label, false));
    all.push(icon(
        "settings",
        "sf:gearshape fd:preferences-system",
        "Settings",
        false,
    ));
    all
}

fn side(app: &App) -> Vec<Part> {
    let top = Part::new("view", "side-space", |id, page| {
        page.view(id, "w-full h-safe-top-or-3 shrink-0", |_| ());
    });
    let find = Part::new("text-field", "find", |id, page| {
        let props = [
            val("placeholder", "Search"),
            val("spelling", "off"),
            val("events", "input"),
            val("variant", "bubble"),
            val("class", "w-full"),
        ];
        page.put("text-field", id, &props);
    });
    let kinds = Kind::ALL.map(|k| format!("\n{}={}", k.name(), k.label()));
    let props = [
        val("options", format!("all=Everything{}", kinds.concat())),
        val("value", app.kind.map_or("all", Kind::name)),
        val("class", "w-full"),
    ];
    let kind = Part::new("select", "kind", |id, page| page.put("select", id, &props));
    let mut all = vec![top, find, kind];
    let note = match (&app.settings, &app.service) {
        (_, None) => "",
        (s, _) if !s.has_history => "Nothing is kept. That can be changed in the settings.",
        (s, _) if s.is_paused => "Paused: nothing new is kept.",
        _ => "",
    };
    if !note.is_empty() {
        all.push(text("side-note", note, "text-xs text-fg-muted w-full px-1"));
    }
    all
}

fn list(app: &mut App, page: &mut Page) {
    let count = app.rows.len();
    let at = app.rows.iter().position(|r| Some(r.id) == app.chosen);
    let props = [
        val("count", count.to_string()),
        val("selected", at.map_or(String::new(), |i| i.to_string())),
    ];
    page.patch("list-view", "list", &props);
    let range = app.range.0.min(count)..app.range.1.min(count);
    let item = |i: usize| look::item(&format!("item-{i}"), i, &app.rows[i], app.clock);
    let items = range.map(item).collect();
    app.drawn.items.update_in("list-view", "list", items, page);
}

fn stage(app: &App) -> Vec<Part> {
    let Some(row) = app.row() else {
        return vec![empty(app)];
    };
    let known = app.content.as_ref().filter(|(id, _)| *id == row.id);
    let content = known.map_or_else(Content::default, |(_, c)| c.clone());
    let picture = app.picture.as_ref().filter(|(id, _)| *id == row.id);
    let picture = picture.map(|(_, image)| image.prop("background-image"));
    let width = match (app.width, app.is_narrow()) {
        (0.0, _) => 480.0,
        (width, true) => width - AROUND,
        (width, false) => width - SIDE - AROUND,
    };
    look::preview("one", row, &content, picture, (width, 380.0), app.clock)
}

fn empty(app: &App) -> Part {
    let keys = keys::shown(&app.settings.shortcut, app.style);
    let (title, note) = if app.service.is_none() {
        (
            "The clipboard isn’t there",
            "byo-clipboard doesn’t run, which keeps what was copied.".to_owned(),
        )
    } else if !app.is_known {
        ("", String::new())
    } else if !app.rows.is_empty() {
        ("", "Nothing is chosen.".to_owned())
    } else if !app.text.trim().is_empty() || app.kind.is_some() {
        ("", "Nothing that was copied fits this.".to_owned())
    } else {
        (
            "Nothing was copied yet",
            format!("What you copy will be here. {keys} shows it wherever you type."),
        )
    };
    Part::new("view", "empty", |id, page| {
        let class = "w-full h-full flex-col items-center justify-center gap-2 p-6";
        page.view(id, class, |page| {
            if !title.is_empty() {
                let icon = [
                    val("name", "sf:doc.on.clipboard fd:edit-paste"),
                    val("size", "56"),
                    val("class", "opacity-60"),
                ];
                page.put("icon", "empty-icon", &icon);
                let class = "text-lg font-semibold text-fg text-center";
                page.text("empty-title", title, class);
            }
            let class = "text-sm text-fg-muted text-center max-w-sm";
            page.text("empty-note", &note, class);
        });
    })
}

pub fn sheet(size: (u32, u32), page: &mut Page) {
    let window = [
        val("title", "Settings of the clipboard"),
        val("app-id", APP),
        val("parent", "w"),
        flag("sheet"),
        flag("modal"),
        val("width", size.0.to_string()),
        val("height", size.1.to_string()),
    ];
    let class = "w-full h-full flex-col gap-3 p-5 bg-surface rounded-concentric overflow-clip";
    let body = [
        val("class", class),
        val("events", "keydown"),
        flag("focusable"),
    ];
    page.put_with("app-window", "sheet", &window, |page| {
        page.put("view", "sheet-body", &body);
    });
}

const TITLE: &str = "text-base font-semibold text-fg w-full shrink-0";

fn buttons(all: &'static [(&str, &str, &str)]) -> Part {
    Part::new("view", "sheet-buttons", |id, page| {
        page.view(id, "w-full shrink-0 flex-row justify-end gap-2", |page| {
            for (id, label, variant) in all {
                let props = [val("label", *label), val("variant", *variant)];
                page.put("button", id, &props);
            }
        });
    })
}

fn question() -> Vec<Part> {
    let note = "Also what is pinned. This can’t be undone.";
    vec![
        text("sheet-title", "Forget everything that was copied?", TITLE),
        text("sheet-note", note, "text-sm text-fg-muted w-full flex-1"),
        buttons(&[
            ("sheet-done", "Cancel", "default"),
            ("sheet-clear", "Forget everything", "danger"),
        ]),
    ]
}

/// What it is about, and what changes it
fn row(id: &str, label: &str, note: &str, page: &mut Page, control: impl FnOnce(&mut Page)) {
    let class = "w-full flex-row items-center gap-4 py-2 min-h-[44px] shrink-0";
    page.view(&format!("{id}-row"), class, |page| {
        page.view(&format!("{id}-what"), "flex-1 min-w-0 flex-col", |page| {
            page.text(&format!("{id}-label"), label, "text-sm text-fg");
            if !note.is_empty() {
                page.text(&format!("{id}-note"), note, "text-xs text-fg-muted");
            }
        });
        control(page);
    });
}

fn card(id: &str, page: &mut Page, rows: impl FnOnce(&mut Page)) {
    let class =
        "w-full shrink-0 flex-col rounded-card bg-raised border border-line-faint px-4 py-1";
    page.view(id, class, rows);
}

fn switch(key: &str, label: &str, note: &str, is_on: bool, page: &mut Page) {
    row(key, label, note, page, |page| {
        let mut props = vec![val("events", "change")];
        flag_if(&mut props, "checked", is_on);
        page.put("switch", &format!("in-{key}"), &props);
    });
}

/// The options with what is chosen, which can also be something else, as it can be changed elsewhere
fn select(key: &str, options: &[(u32, &str)], value: u32, unit: &str, page: &mut Page) {
    let mut lines: Vec<_> = options.iter().map(|(v, l)| format!("{v}={l}")).collect();
    if !options.iter().any(|(v, _)| *v == value) {
        lines.push(format!("{value}={value} {unit}"));
    }
    let props = [
        val("options", lines.join("\n")),
        val("value", value.to_string()),
        val("class", "w-36 shrink-0"),
    ];
    page.put("select", &format!("in-{key}"), &props);
}

fn field(key: &str, value: &str, hint: &str, page: &mut Page) {
    let props: [Prop; 5] = [
        val("value", value),
        val("placeholder", hint),
        val("spelling", "off"),
        val("events", "change"),
        val("class", "w-44 shrink-0"),
    ];
    page.put("text-field", &format!("in-{key}"), &props);
}

fn settings(app: &App) -> Vec<Part> {
    let s: &Settings = &app.settings;
    let rows = Part::new("view", "sheet-rows", |id, page| {
        page.view(id, "w-full flex-1 min-h-0 flex-col gap-3 overflow-y-scroll", |page| {
            card("sheet-general", page, |page| {
                let note = "Turning this off forgets everything";
                switch("history", "Keep what is copied", note, s.has_history, page);
                let note = "Otherwise, it is only on the clipboard";
                switch("paste", "Paste what is chosen at once", note, s.pastes, page);
                switch("menu-bar", "Show in the menu bar", "", s.has_tray, page);
                row("shortcut", "Keys", "Such as Meta+Shift+V", page, |page| {
                    let usual = keys::open("", app.style);
                    field("shortcut", &s.shortcut, &usual, page);
                });
            });
            card("sheet-limits", page, |page| {
                row("count", "How many", "What is pinned doesn’t count", page, |page| {
                    let all = [(50, "50"), (200, "200"), (1000, "1000")];
                    select("count", &all, s.count as u32, "", page);
                });
                row("days", "For how long", "", page, |page| {
                    let all = [
                        (1, "1 day"),
                        (7, "7 days"),
                        (30, "30 days"),
                        (365, "1 year"),
                        (0, "Forever"),
                    ];
                    select("days", &all, s.days, "days", page);
                });
                row("total", "Memory for all of it", "", page, |page| {
                    let all = [(16, "16 MB"), (64, "64 MB"), (256, "256 MB")];
                    select("total", &all, s.total, "MB", page);
                });
                row("largest", "At most for one", "", page, |page| {
                    let all = [(1, "1 MB"), (4, "4 MB"), (16, "16 MB"), (64, "64 MB")];
                    select("largest", &all, s.largest, "MB", page);
                });
            });
            card("sheet-privacy", page, |page| {
                switch("pictures", "Pictures, too", "", s.has_pictures, page);
                let note = "It is in files that aren’t encrypted then. Otherwise, it is gone when you log out";
                switch("save", "Keep it on the disk", note, s.is_saved, page);
                let note = "Their app-id, with spaces. Password managers always are";
                row("ignore", "Apps that are left out", note, page, |page| {
                    field("ignore", &s.ignored.join(" "), "org.example.App", page);
                });
            });
        });
    });
    vec![
        text("sheet-title", "Clipboard", TITLE),
        rows,
        buttons(&[("sheet-done", "Done", "primary")]),
    ]
}

fn menus(app: &App) -> Vec<Part> {
    let row = app.row();
    let is_possible = |name: &str| match name {
        "copy" | "pin" | "remove" => row.is_some(),
        "copy-plain" => row.is_some_and(|r| r.is_rich || r.kind == Kind::Files),
        "clear" => app.rows.iter().any(|r| !r.is_pinned),
        "clear-all" => app.service.is_some(),
        _ => true,
    };
    let label = |name: &str, usual: &'static str| match name {
        "pin" if row.is_some_and(|r| r.is_pinned) => "Unpin",
        "pause" if app.settings.is_paused => "Keep what is copied",
        _ => usual,
    };
    let menus = MENUS.iter().map(|(title, items)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with("menu-item", id, &byo_kit::bar::title(title), |page| {
                for (i, (name, usual, keys)) in items.iter().enumerate() {
                    if *name == "-" {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("line-{title}-{i}"), &line);
                        continue;
                    }
                    let mut props = vec![val("label", label(name, usual))];
                    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                    let standard = match *name {
                        "remove" => "delete",
                        name => name,
                    };
                    props.extend(byo_kit::bar::standard(title, standard));
                    flag_if(&mut props, "disabled", !is_possible(name));
                    page.put("menu-item", &format!("menu-{name}"), &props);
                }
            });
        })
    });
    menus.collect()
}

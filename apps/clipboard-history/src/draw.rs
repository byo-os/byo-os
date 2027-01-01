//! What the window looks like.

use byo_clipboard::keys;
use byo_clipboard::look::{self, Content};
use byo_clipboard::row::Kind;
use byo_kit::alert::Alert;
use byo_kit::empty::Empty;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::share;
use byo_kit::split::{self, Panes, Route};
use byo_kit::{tr, tr_later, trc_later};

use super::{APP, App};

/// Narrower windows have either the list or what is in one.
pub const NARROW: f64 = 600.0;

/// The usual width of the list, and what is around a picture next to it
const SIDE: f64 = 300.0;
const AROUND: f64 = 50.0;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub static MENUS: [(&str, &[Item]); 3] = [
    (
        trc_later!("menu", "File"),
        &[
            ("share", share::LABEL, ""),
            LINE,
            ("pause", tr_later!("Pause"), "Ctrl+Shift+P"),
            LINE,
            (
                "clear",
                tr_later!("Delete Unpinned Items"),
                "Ctrl+Shift+Backspace",
            ),
            ("clear-all", tr_later!("Clear History…"), ""),
            LINE,
            ("settings", tr_later!("Settings…"), "Ctrl+,"),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            ("copy", tr_later!("Copy"), "Ctrl+C"),
            (
                "copy-plain",
                tr_later!("Copy as Plain Text"),
                "Ctrl+Shift+C",
            ),
            LINE,
            ("pin", tr_later!("Pin"), "Ctrl+P"),
            ("remove", tr_later!("Delete"), "Ctrl+Backspace"),
            LINE,
            ("find", tr_later!("Find…"), "Ctrl+F"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[("toolbar", tr_later!("Customize Toolbar…"), "")],
    ),
];

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr!("Clipboard")),
        val("app-id", APP),
        val("width", "840"),
        val("height", "540"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "340"),
        val("min-height", "360"),
    ];
    let body = byo_kit::page::window("row", "keydown,resize");
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let side = |page: &mut Page| {
                split::phone_bar(page, "w", tr!("Clipboard"));
                page.view("side-top", split::ABOVE_LIST, |_| ());
                let list = [
                    val("count", "0"),
                    val("item-height", look::ROW.to_string()),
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
            // What was copied is nothing for addresses, which are kept.
            split::split_at(page, APP, SIDE as u32, Route::Private, side, |page| {
                let props = [
                    val("class", "w-full flex-1 min-h-0 flex-col"),
                    val("events", "resize"),
                ];
                page.put_with("view", "right", &props, |page| {
                    let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0";
                    let bar = [val("name", APP), val("window", "w"), val("class", class)];
                    page.put("toolbar", "bar-top", &bar);
                    let class =
                        "w-full flex-1 min-h-0 flex-col gap-3 px-4 sm:px-6 pt-1 pb-safe-or-4";
                    page.view("stage", class, |_| ());
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

pub fn all(app: &mut App, page: &mut Page) {
    let has_one = app.chosen.is_some();
    let is_narrow = app.is_narrow();
    let panes = Panes::of(!is_narrow || !has_one, !is_narrow || has_one);
    split::show(page, panes);
    let side = side(app);
    app.drawn.side.update("side-top", side, page);
    list(app, page);
    // While it slides away, it stays as it was.
    if panes != Panes::Sidebar {
        let bar = split::with_toggle(bar(app), panes);
        app.drawn.bar.update_in("toolbar", "bar-top", bar, page);
        let stage = stage(app);
        app.drawn.stage.update("stage", stage, page);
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
            tr!("Back"),
            false,
        ));
    }
    all.push(Part::new("toolbar-space", "space", |id, page| {
        page.put("toolbar-space", id, &[flag("flexible")]);
    }));
    let row = app.row();
    let is_none = row.is_none();
    let pin = match row.is_some_and(|r| r.is_pinned) {
        true => icon("pin", "sf:pin.slash fd:window-unpin", tr!("Unpin"), is_none),
        false => icon("pin", "sf:pin fd:window-pin", tr!("Pin"), is_none),
    };
    all.push(pin);
    all.push(icon(
        "remove",
        "sf:trash fd:edit-delete",
        tr!("Delete"),
        is_none,
    ));
    all.push(icon(
        "copy",
        "sf:doc.on.doc fd:edit-copy",
        tr!("Copy"),
        is_none,
    ));
    all.push(share::button("do-share", !is_none));
    let (sign, label) = match app.settings.is_paused {
        true => ("sf:play.fill fd:media-playback-start", tr!("Resume")),
        false => ("sf:pause.fill fd:media-playback-pause", tr!("Pause")),
    };
    all.push(icon("pause", sign, label, false));
    all.push(icon(
        "settings",
        "sf:gearshape fd:preferences-system",
        tr!("Settings"),
        false,
    ));
    all
}

fn side(app: &App) -> Vec<Part> {
    let find = Part::new("text-field", "find", |id, page| {
        let props = [
            val("placeholder", tr!("Search")),
            val("purpose", "search"),
            val("spelling", "off"),
            val("events", "input"),
            val("variant", "bubble"),
            val("class", "w-full"),
        ];
        page.put("text-field", id, &props);
    });
    let kinds = Kind::ALL.map(|k| format!("\n{}={}", k.name(), k.label()));
    let props = [
        val(
            "options",
            format!("all={}\n-{}", tr!("All items"), kinds.concat()),
        ),
        val("value", app.kind.map_or("all", Kind::name)),
        val("class", "w-full"),
    ];
    let kind = Part::new("select", "kind", |id, page| page.put("select", id, &props));
    let mut all = vec![split::search_row(find), kind];
    let note = match (&app.settings, &app.service) {
        (_, None) => "",
        (s, _) if !s.has_history => {
            tr!("Clipboard history is off. You can turn it on in Settings.")
        }
        (s, _) if s.is_paused => tr!("Paused. New items aren’t added."),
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
        _ if app.rest > AROUND => app.rest - AROUND,
        (width, true) => width - AROUND,
        (width, false) => width - SIDE - AROUND,
    };
    look::preview(
        "one",
        row,
        &content,
        picture,
        (width, 380.0),
        "6",
        app.clock,
    )
}

fn empty(app: &App) -> Part {
    let icon = "sf:doc.on.clipboard fd:edit-paste";
    let empty = if app.service.is_none() {
        Empty::new(tr!("Clipboard history isn’t available"))
            .icon(icon)
            .note(tr!("byo-clipboard isn’t running."))
    } else if !app.is_known {
        Empty::default()
    } else if !app.rows.is_empty() {
        Empty::new(tr!("No Selection"))
    } else if !app.text.trim().is_empty() || app.kind.is_some() {
        Empty::new(tr!("No results"))
    } else {
        let keys = keys::shown(&app.settings.shortcut, app.style);
        let note = tr!(
            "Items that you copy appear here. Press {keys} in any app to paste them.",
            keys
        );
        Empty::new(tr!("No Items")).icon(icon).note(note)
    };
    empty.part("empty")
}

pub fn question(page: &mut Page) {
    Alert::new(tr!("Clear the clipboard history?"))
        .text(tr!(
            "All items will be deleted, including pinned ones. You can’t undo this action."
        ))
        .danger("clear", tr!("Clear History"))
        .cancel()
        .with("app-id", APP)
        .parent("w")
        .put("sure", page);
}

fn menus(app: &App) -> Vec<Part> {
    let row = app.row();
    let is_possible = |name: &str| match name {
        "copy" | "pin" | "remove" | "share" => row.is_some(),
        "copy-plain" => row.is_some_and(|r| r.is_rich || r.kind == Kind::Files),
        "clear" => app.rows.iter().any(|r| !r.is_pinned),
        "clear-all" => app.service.is_some(),
        _ => true,
    };
    let label = |name: &str, usual: &'static str| match name {
        "pin" if row.is_some_and(|r| r.is_pinned) => tr!("Unpin"),
        "pause" if app.settings.is_paused => tr!("Resume"),
        _ => usual,
    };
    byo_kit::menus::draw(byo_kit::here!(), &MENUS, |item| {
        let name = item.name;
        item.label = label(name, item.label);
        item.standard = match name {
            "remove" => "delete",
            name => name,
        };
        item.disable(!is_possible(name));
    })
}

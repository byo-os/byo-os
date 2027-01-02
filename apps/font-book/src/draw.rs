//! What the window looks like.

use byo_kit::alert::Alert;
use byo_kit::empty::Empty;
use byo_kit::letters;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, cut, flag_if};
use byo_kit::share;
use byo_kit::split::{self, Panes, Route};
use byo_kit::titles;
use byo_kit::{tr, tr_later, tr_now, trc, trc_later, trn};

use super::fonts::{Details, Family, Style, quoted, script_name, scripts_of};
use super::texts::{self, Reading, sample};
use super::{APP, Book, CARDS, Chosen, SIZES};

/// Narrower windows have either the list or what is in one.
pub const NARROW: f64 = 620.0;

/// From here on, there is space for the sidebar, too.
pub const WIDE: f64 = 880.0;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 3] = [
    (
        trc_later!("menu", "File"),
        &[
            ("add", tr_later!("Install Fonts…"), "Ctrl+O"),
            ("install", tr_later!("Install Opened Fonts"), "Ctrl+I"),
            LINE,
            ("show", tr_later!("Show in Files"), "Ctrl+Shift+R"),
            ("share", share::LABEL, ""),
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
            ("copy", tr_later!("Copy Character"), "Ctrl+C"),
            LINE,
            ("toggle", tr_later!("Disable or Enable"), "Ctrl+Shift+D"),
            ("remove", tr_later!("Move to Trash"), "Ctrl+Backspace"),
            LINE,
            ("find", tr_later!("Find…"), "Ctrl+F"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("list", tr_later!("List"), "Ctrl+1"),
            ("grid", tr_later!("Grid"), "Ctrl+2"),
            LINE,
            // Translators: A page that shows all letters of a font
            ("specimen", tr_later!("Specimen"), "Ctrl+3"),
            ("pangrams", tr_later!("Pangrams"), "Ctrl+4"),
            ("characters", tr_later!("Characters"), "Ctrl+5"),
            ("about", tr_later!("Font Info"), "Ctrl+6"),
            LINE,
            ("next", tr_later!("Next Pangram"), "Ctrl+Shift+N"),
            LINE,
            ("larger", tr_later!("Zoom In"), "Ctrl++"),
            ("smaller", tr_later!("Zoom Out"), "Ctrl+-"),
            ("normal", tr_later!("Actual Size"), "Ctrl+0"),
            LINE,
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
        ],
    ),
];

/// The lists of the sidebar: what it is, what it is called, and an icon
pub const KINDS: [(&str, &str, &str); 9] = [
    ("all", tr_later!("All Fonts"), "sf:textformat"),
    ("mine", tr_later!("My Fonts"), "sf:person"),
    ("recent", tr_later!("Recently Added"), "sf:clock"),
    ("sans-serif", tr_later!("Sans Serif"), "sf:character"),
    ("serif", tr_later!("Serif"), "sf:character.book.closed"),
    ("monospace", tr_later!("Monospaced"), "sf:terminal"),
    ("handwriting", tr_later!("Handwriting"), "sf:signature"),
    ("display", tr_later!("font", "Display"), "sf:sparkles"),
    ("symbols", tr_later!("Symbols"), "sf:star"),
];

/// What the list and the grid can show of each font
pub const SHOWS: [(&str, &str); 5] = [
    ("name", tr_later!("Name")),
    ("letters", tr_later!("Aa")),
    ("pangram", tr_later!("Pangram")),
    ("alphabet", tr_later!("Alphabet")),
    ("own", tr_later!("Custom text")),
];

fn tabs() -> String {
    let all = [
        ("specimen", tr!("Specimen")),
        ("pangrams", tr!("Pangrams")),
        ("characters", tr!("Characters")),
        ("about", tr!("Info")),
    ];
    all.map(|(name, label)| format!("{name}={label}"))
        .join("\n")
}

/// The sizes in a specimen
const STEPS: [u32; 6] = [48, 36, 24, 18, 14, 12];

/// How many styles are below each other at most
const MAX_STYLES: usize = 200;

const NOTE: &str = "text-xs text-fg-muted";

/// The longest text that a font says about itself, as far as it is shown
const MAX_ABOUT: usize = 3000;

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr!("Font Book")),
        val("app-id", APP),
        val("width", "1040"),
        val("height", "680"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "380"),
        val("min-height", "360"),
    ];
    let body = byo_kit::page::window("row", "keydown,resize");
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let side = |page: &mut Page| {
                page.view("side-space", "w-full h-safe-top shrink-0", |_| ());
                let kinds = [val("count", "0"), val("class", "w-full flex-1 min-h-0")];
                page.put("source-list", "kinds", &kinds);
            };
            split::split_at(page, APP, 196, Route::At("/"), side, |page| {
                let pages = [
                    // The other one has the route.
                    flag("private"),
                    val("sidebar-width", "260"),
                    val("resizable", "false"),
                    val("class", "w-full flex-1 min-h-0"),
                ];
                page.put_with("navigation-view", "pages", &pages, |page| {
                    page.slot("sidebar", |page| {
                        let left = [
                            val("class", "w-full h-full flex-col"),
                            val("events", "pointerdown"),
                        ];
                        page.put_with("view", "left", &left, |page| {
                            split::phone_bar(page, "w", tr!("Font Book"));
                            let class = "w-full flex-1 min-h-0 flex-col vertical-ui:flex-row";
                            page.view("left-in", class, |page| {
                                page.view("left-top", split::ABOVE_LIST, |_| ());
                            });
                        });
                    });
                    page.view("right", "w-full h-full flex-col", |page| {
                        let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0";
                        let bar = [val("name", APP), val("window", "w"), val("class", class)];
                        page.put("toolbar", "bar-top", &bar);
                        page.view(
                            "head",
                            "w-full shrink-0 flex-col gap-3 px-6 pb-3 skin-page-top",
                            |_| (),
                        );
                        page.view("stage", "w-full flex-1 min-h-0 flex-col", |_| ());
                    });
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

pub fn file_dialog(page: &mut Page) {
    let props = [
        val("mode", "open"),
        flag("multiple"),
        val("title", tr!("Install Fonts")),
        val(
            "filters",
            format!("{}:*.ttf *.otf *.ttc *.otc", tr!("Fonts")),
        ),
        val("parent", "w"),
    ];
    page.put("file-dialog", "ask", &props);
}

/// Whether a font should really go
pub fn question(name: &str, seat: &str, page: &mut Page) {
    Alert::new(&tr!("Move “{font}” to the Trash?", font = cut(name, 40)))
        .text(tr!(
            "All of its styles will be moved to the Trash, and apps can’t use this font anymore."
        ))
        .button("remove", tr!("Move to Trash"))
        .cancel()
        .with("app-id", APP)
        .with("seat", seat)
        .parent("w")
        .put("sure", page);
}

/// Whether there is something to do for an item of the menu.
pub fn is_possible(book: &Book, name: &str) -> bool {
    let details = book.details.as_ref();
    let is_family = matches!(book.chosen, Some(Chosen::Family(_)));
    let has_grid = book.is_grid && book.has_list();
    match name {
        "add" => book.service.is_some(),
        "install" => is_new(book) && !book.is_installing,
        "undo" => !book.undo.is_empty(),
        "redo" => !book.redo.is_empty(),
        "share" => details.is_some_and(|d| !d.file.is_empty()),
        "show" => details.is_some() && book.opener.is_some(),
        "toggle" | "remove" => {
            is_family && details.is_some_and(|d| d.is_mine) && book.asking.is_none()
        }
        "copy" => book.tab == "characters" && book.shown_glyph().is_some(),
        "specimen" | "pangrams" | "characters" | "about" => details.is_some(),
        "larger" if has_grid => book.card + 1 < CARDS.len(),
        "smaller" if has_grid => book.card > 0,
        "normal" if has_grid => true,
        "next" | "larger" | "smaller" | "normal" => details.is_some() && book.tab == "pangrams",
        _ => true,
    }
}

/// Whether there are files that can be installed
fn is_new(book: &Book) -> bool {
    let is_file = matches!(book.chosen, Some(Chosen::File(_)));
    let is_there = book.details.as_ref().is_some_and(|d| d.is_installed);
    is_file && book.details.is_some() && (!is_there || book.files.len() > 1)
}

pub fn all(book: &mut Book, page: &mut Page) {
    let (has_side, is_narrow) = (book.has_side(), book.is_narrow());
    let has_one = book.chosen.is_some();
    let has_list = book.has_list();
    let is_beside = book.is_beside_grid();

    let panes = Panes::of(has_side, true);
    split::show(page, panes);
    split::go(page, &book.route());
    page.patch("app-window", "w", &[titles::path(book.file())]);
    // The kinds of fonts aren't a step of their own.
    split::allow_back(page, false);
    let class = match (is_narrow, has_side) {
        (true, _) => "w-full h-full flex-col skin-sidebar-back rounded-concentric",
        (_, true) => "w-full h-full flex-col",
        _ => "w-full h-full flex-col skin-sidebar-back rounded-s-concentric",
    };
    page.patch("view", "left", &[val("class", class)]);
    // The grid takes all the space that what is next to it leaves.
    let width = match (is_beside, has_side) {
        (true, true) => val("content-width", "380"),
        (true, false) => val("content-width", "320"),
        _ => byo::Prop::remove("content-width"),
    };
    page.patch("navigation-view", "pages", &[width]);
    let pages = Panes::of(has_list, !is_narrow || has_one);
    split::show_in(page, "pages", pages);

    fonts(book, page);
    if has_side {
        side(book, page);
    }
    let top = top(book);
    book.top.update("left-top", top, page);
    middle(book, page);
    // While it slides away, it stays as it was.
    if pages != Panes::Sidebar {
        let bar = split::with_toggle(bar(book), panes);
        book.bar.update_in("toolbar", "bar-top", bar, page);
        let head = head(book);
        book.head.update("head", head, page);
        stage(book, page);
    }
    let menus = menus(book);
    book.titles.update_in("menu", "bar", menus, page);
}

/// Have the compositor read the files that are needed now, and forget the others.
fn fonts(book: &mut Book, page: &mut Page) {
    let needed = book.needed();
    book.fonts.retain(|key, id| {
        let is_needed = needed.contains(key);
        if !is_needed {
            page.remove("font", id);
        }
        is_needed
    });
    for key in needed {
        if !book.fonts.contains_key(&key) {
            book.next += 1;
            let id = format!("font{}", book.next);
            let props = [val("path", key.0.as_str()), val("index", key.1.as_str())];
            page.put("font", &id, &props);
            book.fonts.insert(key, id);
        }
    }
}

/// `font-family` for a style that is shown from its file
fn family_of(book: &Book, style: &Style) -> Option<String> {
    let id = book.fonts.get(&(style.path.clone(), style.index.clone()));
    match id {
        Some(id) => Some(format!("$font({id}), sans-serif")),
        // There are too many files to have all of them open.
        None => quoted(&style.family),
    }
}

fn button(name: &str, label: &str, variant: &str, is_disabled: bool) -> Part {
    let mut props = vec![val("label", label), val("variant", variant)];
    flag_if(&mut props, "disabled", is_disabled);
    Part::new("button", format!("do-{name}"), |id, page| {
        page.put("button", id, &props);
    })
}

/// One of the buttons that switch between the list and the grid
fn views(page: &mut Page, name: &str, icon: &str, label: &str, is_it: bool) {
    let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
    flag_if(&mut props, "selected", is_it);
    page.put("button", &format!("do-{name}"), &props);
}

fn bar(book: &Book) -> Vec<Part> {
    let icon = |name: &str, icon: &str, label: &str| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", !is_possible(book, name));
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let family = book.details.as_ref().map_or("", |d| &d.family);
    let title = titles::item("w", book.file(), family, "");
    let mut all = Vec::new();
    if !book.has_list() {
        all.push(icon("back", "sf:chevron.left fd:go-previous", tr!("Back")));
    }
    if !book.is_narrow() {
        all.push(Part::new("button-group", "views", |id, page| {
            page.put_with(
                "button-group",
                id,
                &[val("label", trc!("noun", "View"))],
                |page| {
                    let image = "sf:list.bullet fd:view-list";
                    views(page, "list", image, tr!("List"), !book.is_grid);
                    let image = "sf:square.grid.2x2 fd:view-grid";
                    views(page, "grid", image, tr!("Grid"), book.is_grid);
                },
            );
        }));
    }
    if book.is_beside_grid() {
        all.push(Part::new("button-group", "sizes", |id, page| {
            let props = [val("label", tr!("Size")), flag("separators")];
            page.put_with("button-group", id, &props, |page| {
                let image = "sf:minus.magnifyingglass fd:zoom-out";
                icon("smaller", image, tr!("Smaller")).draw(page);
                let image = "sf:plus.magnifyingglass fd:zoom-in";
                icon("larger", image, tr!("Larger")).draw(page);
            });
        }));
    }
    all.push(title);
    let is_disabled = book.details.as_ref().is_some_and(|d| d.is_disabled);
    all.push(match is_disabled {
        true => icon("toggle", "sf:eye fd:view-visible", tr!("Enable")),
        false => icon("toggle", "sf:eye.slash fd:view-hidden", tr!("Disable")),
    });
    all.push(icon(
        "remove",
        "sf:trash fd:edit-delete",
        tr!("Move to Trash"),
    ));
    all.push(icon("show", "sf:folder fd:folder", tr!("Show in Files")));
    all.push(share::button("do-share", is_possible(book, "share")));
    all.push(icon("add", "sf:plus fd:list-add", tr!("Install Fonts")));
    all
}

/// What the rows of the sidebar are for. `None` is the heading above the languages.
pub fn side_kinds(book: &Book) -> Vec<Option<String>> {
    let kinds = KINDS.iter().map(|k| Some(k.0.to_owned()));
    let scripts = scripts_of(&book.families);
    let heading = (!scripts.is_empty()).then_some(None);
    let scripts = scripts.iter().map(|(code, _)| Some(format!("in {code}")));
    kinds.chain(heading).chain(scripts).collect()
}

fn side(book: &mut Book, page: &mut Page) {
    let row = |id: String, index: usize, icon: Option<&str>, label: &str, count: Option<usize>| {
        Part::new("source-item", id, |id, page| {
            let mut props = vec![val("index", index.to_string()), val("label", label)];
            props.extend(icon.map(|icon| val("icon", icon)));
            props.extend(count.map(|count| val("count", count.to_string())));
            page.put("source-item", id, &props);
        })
    };
    let rows = side_kinds(book);
    let chosen = rows.iter().position(|r| r.as_ref() == Some(&book.kind));
    let kinds = KINDS.iter().enumerate();
    let mut items: Vec<_> = kinds
        .map(|(i, (name, label, icon))| {
            row(format!("kind-{name}"), i, Some(*icon), tr_now!(label), None)
        })
        .collect();
    if rows.len() > items.len() {
        let index = items.len();
        items.push(Part::new("source-item", "scripts-title", |id, page| {
            let props = [
                val("index", index.to_string()),
                val("label", tr!("Languages")),
                flag("heading"),
                flag("collapsible"),
            ];
            page.put("source-item", id, &props);
        }));
        for (code, count) in scripts_of(&book.families) {
            let (id, index) = (format!("script-{code}"), items.len());
            items.push(row(id, index, None, script_name(code), Some(count)));
        }
    }
    let props = [
        val("count", rows.len().to_string()),
        val("selected", chosen.map_or(String::new(), |i| i.to_string())),
    ];
    page.patch("source-list", "kinds", &props);
    book.kinds.update_in("source-list", "kinds", items, page);
}

fn select(id: &str, options: &str, value: &str, page: &mut Page) {
    let props = [
        val("options", options),
        val("value", value),
        val("class", "w-full shrink-0"),
    ];
    page.put("select", id, &props);
}

/// What is above the list
fn top(book: &Book) -> Vec<Part> {
    let find = Part::new("text-field", "find", |id, page| {
        let props = [
            val("placeholder", tr!("Search")),
            val("purpose", "search"),
            val("variant", "bubble"),
            val("spelling", "off"),
            val("events", "input"),
            val("class", "w-full"),
        ];
        page.put("text-field", id, &props);
    });
    // The buttons of the window are over the sidebar if it is there.
    let row = match book.has_side() && !book.is_side_closed {
        true => split::search_row_beside(find),
        false => split::search_row(find),
    };
    let mut all = vec![row];
    if !book.has_side() {
        // Instead of the sidebar
        let kinds = KINDS
            .iter()
            .map(|(name, label, _)| format!("{name}={}", tr_now!(label)));
        let scripts = scripts_of(&book.families).into_iter();
        let scripts = scripts.map(|(code, _)| format!("in {code}={}", script_name(code)));
        let options: Vec<_> = kinds.chain(scripts).collect();
        all.push(Part::new("select", "kind", |id, page| {
            select(id, &options.join("\n"), &book.kind, page);
        }));
    }
    all.push(Part::new("view", "shows-row", |id, page| {
        page.view(id, "w-full flex-row items-center gap-2", |page| {
            page.text(
                "shows-label",
                // Translators: The text that shows what the fonts look like
                tr!("Sample"),
                "shrink-0 text-xs text-fg-muted",
            );
            page.view("shows-box", "flex-1 min-w-0", |page| {
                let options: Vec<_> = SHOWS
                    .iter()
                    .map(|(n, label)| format!("{n}={}", tr_now!(label)))
                    .collect();
                select("shows", &options.join("\n"), shows(book), page);
            });
        });
    }));
    if shows(book) == "own" {
        all.push(own_text("own-list", &book.own_shown[0]));
    }
    if book.is_narrow() {
        all.push(button("add-too", tr!("Install Fonts…"), "default", false));
    }
    all
}

/// What the list or the grid shows of each font
fn shows(book: &Book) -> &str {
    &book.shows[usize::from(book.is_grid)]
}

fn own_text(id: &str, value: &str) -> Part {
    Part::new("text-field", id, |id, page| {
        let props = [
            val("placeholder", tr!("Enter sample text")),
            val("value", value),
            val("spelling", "off"),
            val("events", "input"),
            val("class", "w-full"),
        ];
        page.put("text-field", id, &props);
    })
}

/// The items from `range` that there are, for a list of so many
fn range_of(book: &Book, list: &str, count: usize) -> std::ops::Range<usize> {
    let (first, end) = book.ranges.get(list).copied().unwrap_or_default();
    first.min(count)..end.min(count)
}

/// The list or the grid
fn middle(book: &mut Book, page: &mut Page) {
    let (kind, name) = match book.is_grid {
        true => ("grid-view", "grid"),
        false => ("list-view", "list"),
    };
    if !book.middle.has(name) {
        book.items.clear();
    }
    let view = Part::new(kind, name, |id, page| {
        let class = match book.is_grid {
            true => "w-full flex-1 min-h-0 px-2",
            false => "w-full flex-1 min-h-0 px-sidebar",
        };
        page.put(kind, id, &[val("class", class)]);
    });
    book.middle.update("left-in", vec![view], page);
    let total = book.shown.len();
    let family = |i: usize| &book.families[book.shown[i]];
    let at = (0..total).find(|i| book.family() == Some(&family(*i).name));
    let mut props = vec![
        val("count", total.to_string()),
        val("selected", at.map_or(String::new(), |i| i.to_string())),
        match book.text.is_empty() && book.kind != "recent" {
            true => letters::sections((0..total).map(|i| &family(i).name)),
            false => letters::none(),
        },
    ];
    let size = CARDS[book.card];
    let (width, height) = ((size * 5 / 2 + 24).max(132), size * 3 / 2);
    match book.is_grid {
        true => props.extend([
            val("item-width", width.to_string()),
            val("item-height", (height + 56).to_string()),
        ]),
        false => props.push(val("item-height", "56")),
    }
    page.patch(kind, name, &props);
    let items = range_of(book, name, total).map(|i| match book.is_grid {
        true => card(book, i, family(i), size, height),
        false => row(book, i, family(i)),
    });
    let items = items.collect();
    book.items.update_in(kind, name, items, page);
}

/// What a family is shown with, and whether that can be in its own font
fn family_sample(book: &Book, family: &Family) -> (String, Option<String>) {
    let shows = shows(book);
    let text = texts::of_family(family, shows, &book.own);
    // Letters of a font without any would be those of another one.
    let has_letters = shows != "name" || family.scripts.iter().any(|s| s == "Latn");
    let font = quoted(&family.name).filter(|_| has_letters && !family.is_disabled);
    (text, font)
}

fn color_of(family: &Family) -> &'static str {
    match family.is_disabled {
        true => "text-fg-muted",
        false => "text-fg",
    }
}

fn row(book: &Book, i: usize, family: &Family) -> Part {
    let (text, font) = family_sample(book, family);
    Part::new("list-item", format!("item-{i}"), |id, page| {
        let class = "w-full h-full flex-col justify-center px-2 gap-0.5";
        let props = [val("index", i.to_string()), val("class", class)];
        page.put_with("list-item", id, &props, |page| {
            let class = format!("w-full text-lg leading-tight truncate {}", color_of(family));
            let mut name = vec![val("content", text), val("class", class)];
            name.extend(font.map(|f| val("font-family", f)));
            page.put("text", &format!("{id}-name"), &name);
            let note = match family.is_disabled {
                // Translators: The state of a font
                true => tr!("Disabled").to_owned(),
                false => trn!("{count} style", "{count} styles", family.styles),
            };
            let note = match shows(book) {
                "name" => note,
                _ => format!("{} · {note}", family.name),
            };
            page.text(
                &format!("{id}-note"),
                &note,
                "w-full truncate text-xs text-fg-muted",
            );
        });
    })
}

/// A font in the grid. `height` is that of the sample.
fn card(book: &Book, i: usize, family: &Family, size: u32, height: u32) -> Part {
    let (text, font) = family_sample(book, family);
    // Sentences need several lines.
    let (size, class) = match shows(book) {
        "letters" => (f64::from(size), "whitespace-nowrap leading-tight"),
        "name" => (
            f64::from(size) * 0.4,
            "w-full text-center break-words leading-tight",
        ),
        _ => {
            let size = (f64::from(size) * 0.28).max(11.0);
            (size, "w-full text-center break-words leading-tight")
        }
    };
    Part::new("list-item", format!("card-{i}"), |id, page| {
        let class_of_card = "w-full h-full flex-col items-center justify-center gap-0.5 px-2";
        let props = [val("index", i.to_string()), val("class", class_of_card)];
        page.put_with("list-item", id, &props, |page| {
            let flow = byo_kit::mirror::flow_of(&text);
            let class_of_box = format!(
                "w-full h-[{height}px] shrink-0 flex-col items-center justify-center overflow-clip {flow}"
            );
            page.view(&format!("{id}-box"), &class_of_box, |page| {
                let mut props = vec![
                    val("content", text),
                    val("class", format!("{class} {}", color_of(family))),
                    val("font-size", size.to_string()),
                ];
                props.extend(font.map(|f| val("font-family", f)));
                page.put("text", &format!("{id}-text"), &props);
            });
            let class = "text-xs text-fg truncate max-w-full text-center";
            page.text(&format!("{id}-name"), &family.name, class);
            let note = match family.is_disabled {
                // Translators: The state of a font
                true => tr!("Disabled").to_owned(),
                false => trn!("{count} style", "{count} styles", family.styles),
            };
            page.text(&format!("{id}-note"), &note, NOTE);
        });
    })
}

fn category_name(category: &str) -> &str {
    let known = KINDS.iter().find(|k| k.0 == category);
    known.map_or(tr!("Emoji"), |k| tr_now!(k.1))
}

/// Name, what it is, and what one can look at
fn head(book: &Book) -> Vec<Part> {
    let mut all = Vec::new();
    if let Some(details) = &book.details {
        all.extend(titles(book, details));
    }
    if let Some(error) = &book.error {
        all.push(Part::new("scroll-view", "error-box-scroll", |_, page| {
            let class = "w-full min-h-0 max-h-24 rounded-xl border border-line-faint bg-raised";
            page.scroll("error-box", class, "flex-col px-3 py-2", |page| {
                let class = "w-full shrink-0 text-sm text-danger";
                let props = [val("content", cut(error, MAX_ABOUT)), val("class", class)];
                page.put("text", "error", &props);
            });
        }));
    }
    if book.details.is_some() {
        // There isn't enough space for all of them next to the grid.
        if book.is_beside_grid() {
            all.push(Part::new("select", "tab", |id, page| {
                select(id, &tabs(), &book.tab, page);
            }));
            return all;
        }
        all.push(Part::new("segmented", "tab", |id, page| {
            let props = [
                val("options", tabs()),
                val("value", book.tab.as_str()),
                val("class", "self-start max-w-full phone:w-full"),
            ];
            page.put("segmented", id, &props);
        }));
    }
    all
}

fn titles(book: &Book, details: &Details) -> Vec<Part> {
    let has_letters = details.scripts.iter().any(|s| s == "Latn");
    let font = book.current_style().filter(|_| has_letters);
    let font = font.and_then(|s| Some((family_of(book, s)?, s.weight.clone())));
    let name = Part::new("text", "name", |id, page| {
        let class = "w-full shrink-0 text-3xl text-fg truncate";
        let mut props = vec![val("content", details.family.as_str()), val("class", class)];
        if let Some((font, weight)) = font {
            props.extend([val("font-family", font), val("font-weight", weight)]);
        }
        page.put("text", id, &props);
    });
    let mut facts = vec![category_name(&details.category).to_owned()];
    facts.push(trn!(
        "{count} style",
        "{count} styles",
        details.styles.len()
    ));
    if !details.axes.is_empty() {
        // Translators: A font whose weight and so on can be changed freely
        facts.push(tr!("variable").to_owned());
    }
    if details.is_disabled {
        facts.push(tr!("disabled in all apps").to_owned());
    }
    let note = Part::new("text", "note", |id, page| {
        page.text(id, &facts.join(" · "), "w-full text-sm text-fg-muted");
    });
    let mut all = vec![name, note];
    if matches!(book.chosen, Some(Chosen::File(_))) {
        all.push(Part::new("view", "new", |id, page| {
            new_files(book, details, id, page)
        }));
    }
    all
}

/// Files that someone has opened, and a button to install them
fn new_files(book: &Book, details: &Details, id: &str, page: &mut Page) {
    let class = "w-full flex-row items-center gap-3 rounded-xl border border-line-faint bg-raised px-3 py-2";
    page.view(id, class, |page| {
        if book.files.len() > 1 {
            let name = |path: &str| path.rsplit('/').next().unwrap_or_default().to_owned();
            let files = book.files.iter().enumerate();
            let options: Vec<_> = files.map(|(i, f)| format!("{i}={}", name(f))).collect();
            let at = |f: &String| book.chosen == Some(Chosen::File(f.clone()));
            let at = book.files.iter().position(at).unwrap_or(0);
            page.view("files", "flex-1 min-w-0", |page| {
                select("file", &options.join("\n"), &at.to_string(), page);
            });
        } else {
            let text = match details.is_installed {
                true => tr!("This font is installed"),
                false => tr!("This font isn’t installed"),
            };
            page.text("new-note", text, "flex-1 min-w-0 text-sm text-fg");
        }
        if is_new(book) {
            let label = match (book.is_installing, book.files.len()) {
                (true, _) => tr!("Installing…").to_owned(),
                (_, 1) => tr!("Install").to_owned(),
                (_, files) => trn!("Install {count} File", "Install {count} Files", files),
            };
            button("install", &label, "primary", book.is_installing).draw(page);
        }
    });
}

/// Fonts for scripts that are only horizontal are shown like that, whatever the interface is.
pub(crate) fn flow(book: &Book, details: &Details, name: &str) -> &'static str {
    byo_kit::mirror::flow_of(match name {
        "pane-pangrams" => reading(book, details).1,
        "pane-about" => return "",
        _ => texts::letters(&details.category, &details.scripts),
    })
}

/// What is chosen above it
fn stage(book: &mut Book, page: &mut Page) {
    let details = book.details.as_ref();
    let (name, rows) = match (details, book.tab.as_str()) {
        (None, _) => ("empty", empty(book)),
        (Some(details), "pangrams") => ("pane-pangrams", readings(book, details)),
        (Some(_), "characters") => ("pane-characters", characters(book)),
        (Some(details), "about") => ("pane-about", about(details)),
        (Some(details), _) => ("pane-specimen", specimen(book, details)),
    };
    let flow = details.map_or("", |details| flow(book, details, name));
    let scrolls = |inside: &'static str| {
        Part::new("scroll-view", format!("{name}-scroll"), move |_, page| {
            let class = format!("w-full flex-1 min-h-0 {flow}");
            page.scroll(name, class.trim_end(), inside, |_| ());
        })
    };
    let stays = |class: &'static str| {
        let class = format!("{class} {flow}");
        Part::new("view", name, move |id, page| {
            page.view(id, class.trim_end(), |_| ());
        })
    };
    let (pane, id) = match name {
        "empty" => (stays("w-full h-full flex-col"), name.to_owned()),
        "pane-characters" => (
            stays("w-full flex-1 min-h-0 flex-col gap-2"),
            name.to_owned(),
        ),
        "pane-about" => (
            scrolls("flex-col gap-3 px-6 pt-1 pb-safe-or-6"),
            format!("{name}-scroll"),
        ),
        _ => (
            scrolls("flex-col gap-4 px-6 pt-1 pb-safe-or-6"),
            format!("{name}-scroll"),
        ),
    };
    if !book.stage.has(&id) {
        book.rows.clear();
        book.cells.clear();
    }
    book.stage.update("stage", vec![pane], page);
    book.rows.update(name, rows, page);
    if name == "pane-characters" {
        let cells = glyph_cells(book);
        book.cells.update_in("grid-view", "glyphs", cells, page);
    }
}

fn empty(book: &Book) -> Vec<Part> {
    if book.chosen.is_some() || book.service.is_none() {
        return Vec::new();
    }
    let title = match book.families.is_empty() {
        true => tr!("No Fonts"),
        false => tr!("Select a font to preview it"),
    };
    let empty = Empty::new(title)
        .icon("sf:textformat fd:preferences-desktop-font")
        .button("do-add-too-2", tr!("Install Fonts…"), "primary");
    vec![empty.part("nothing")]
}

/// Text in the chosen style, with the axes as they are now
fn in_style(book: &Book, content: &str, size: f64, class: &str) -> Vec<byo::Prop> {
    let mut props = vec![
        val("content", content),
        val("class", class),
        val("font-size", size.to_string()),
    ];
    if let Some(style) = book.current_style() {
        props.extend(family_of(book, style).map(|f| val("font-family", f)));
        let axes = book.details.iter().flat_map(|d| &d.axes);
        let weight = axes.zip(&book.axes).find(|(axis, _)| axis.tag == "wght");
        let weight = weight.map_or(style.weight.clone(), |(_, w)| w.round().to_string());
        props.push(val("font-weight", weight));
        let variations = book.variations();
        if !variations.is_empty() {
            props.push(val("font-variation-settings", variations));
        }
    }
    props
}

/// The same for any style of the family. The chosen one is as the sliders say.
fn in_one(
    book: &Book,
    index: usize,
    style: &Style,
    content: &str,
    size: f64,
    class: &str,
) -> Vec<byo::Prop> {
    if index == book.style {
        return in_style(book, content, size, class);
    }
    let mut props = vec![
        val("content", content),
        val("class", class),
        val("font-size", size.to_string()),
        val("font-weight", style.weight.as_str()),
    ];
    props.extend(family_of(book, style).map(|f| val("font-family", f)));
    if !style.variations.is_empty() {
        props.push(val("font-variation-settings", style.variations.as_str()));
    }
    props
}

/// Names of files with several families don't say which one it is.
fn style_name(details: &Details, style: &Style) -> String {
    match details.styles.iter().any(|s| s.family != details.family) {
        true => format!("{} {}", style.family, style.name),
        false => style.name.clone(),
    }
}

fn slider(id: String, label: &str, range: (f64, f64), step: f64, value: f64) -> Part {
    Part::new("slider", id, |id, page| {
        let props = [
            val("label", label),
            val("min", range.0.to_string()),
            val("max", range.1.to_string()),
            val("step", step.to_string()),
            val("value", value.to_string()),
            val("events", "input,change"),
        ];
        page.put("slider", id, &props);
    })
}

/// A small heading, and lines in the chosen style below it
fn sheet(book: &Book, id: &str, label: &str, lines: &[&str], size: f64) -> Part {
    Part::new("view", id, |id, page| {
        page.view(id, "w-full shrink-0 flex-col gap-1", |page| {
            page.text(&format!("{id}-label"), label, NOTE);
            for (i, line) in lines.iter().enumerate() {
                let class = "w-full text-fg leading-tight break-words";
                let props = in_style(book, line, size, class);
                page.put("text", &format!("{id}-{i}"), &props);
            }
        });
    })
}

/// One page with all that is typical for the font
fn specimen(book: &Book, details: &Details) -> Vec<Part> {
    let mut all = Vec::new();
    if details.styles.len() > 1 {
        all.push(Part::new("select", "style", |id, page| {
            let styles = details.styles.iter().enumerate();
            let options = styles.map(|(i, s)| format!("{i}={}", style_name(details, s)));
            let options: Vec<_> = options.collect();
            select(id, &options.join("\n"), &book.style.to_string(), page);
        }));
    }
    for (i, (axis, value)) in details.axes.iter().zip(&book.axes_shown).enumerate() {
        let range = (axis.min, axis.max);
        let label = cut(&axis.name, 40);
        all.push(slider(
            format!("axis-{i}"),
            &label,
            range,
            axis.step(),
            *value,
        ));
    }
    let (large, medium) = match book.is_beside_grid() || book.is_narrow() {
        true => (112.0, 22.0),
        false => (176.0, 30.0),
    };
    let letters = texts::letters(&details.category, &details.scripts);
    all.push(Part::new("text", "large", |id, page| {
        let class = "w-full shrink-0 text-fg leading-tight";
        page.put("text", id, &in_style(book, letters, large, class));
    }));
    for (code, lines) in texts::alphabets(details) {
        let id = format!("alphabet-{code}");
        all.push(sheet(book, &id, script_name(code), lines, medium));
    }
    if texts::has_digits(details) {
        let lines = [texts::DIGITS, texts::PUNCTUATION];
        all.push(sheet(
            book,
            "digits",
            tr!("Digits and punctuation"),
            &lines,
            medium,
        ));
    }
    let (_, text) = reading(book, details);
    all.push(heading("sizes-title", tr!("Sizes")));
    all.extend(STEPS.iter().map(|size| {
        Part::new("view", format!("step-{size}"), |id, page| {
            let class = "w-full shrink-0 flex-row items-baseline gap-3";
            page.view(id, class, |page| {
                let class = "w-6 shrink-0 text-xs text-fg-muted";
                page.text(&format!("{id}-size"), &size.to_string(), class);
                let class = "flex-1 min-w-0 text-fg truncate";
                let props = in_style(book, text, f64::from(*size), class);
                page.put("text", &format!("{id}-text"), &props);
            });
        })
    }));
    if details.styles.len() > 1 {
        all.push(heading("styles-title", tr!("Styles")));
        all.extend(one_line_each(book, details, text));
    }
    all
}

fn heading(id: &'static str, text: &'static str) -> Part {
    Part::new("text", id, |id, page| {
        page.text(id, text, "shrink-0 pt-2 text-sm font-semibold text-fg");
    })
}

/// All styles, each in a line that chooses it
fn one_line_each(book: &Book, details: &Details, text: &str) -> Vec<Part> {
    let styles = details.styles.iter().take(MAX_STYLES).enumerate();
    let lines = styles.map(|(i, style)| {
        Part::new("view", format!("pick-{i}"), |id, page| {
            let back = match i == book.style {
                true => "bg-selected",
                false => "",
            };
            // The text is in line with what is above it.
            let class =
                format!("self-stretch shrink-0 flex-col gap-0.5 rounded-lg px-2 -mx-2 py-1 {back}");
            page.press(id, class.trim_end(), |page| {
                page.text(&format!("{id}-name"), &note_of(details, style), NOTE);
                let class = "w-full text-fg truncate";
                let props = in_one(book, i, style, text, 24.0, class);
                page.put("text", &format!("{id}-text"), &props);
            });
        })
    });
    lines.collect()
}

/// `Thin · 100`
fn note_of(details: &Details, style: &Style) -> String {
    format!("{} · {}", style_name(details, style), style.weight)
}

/// The pangrams that the font has all letters for, by their number
fn readable(book: &Book, details: &Details) -> Vec<usize> {
    let has = |script: &str| details.scripts.iter().any(|s| s == script);
    let has_all = |text: &str| {
        // The characters may not be known yet.
        let mut letters = text.chars().filter(|c| c.is_alphanumeric());
        book.glyphs.is_none() || letters.all(|c| book.chars.contains(&c))
    };
    let all = texts::pangrams().enumerate();
    let all = all.filter(|(_, p)| has(p.1) && has_all(p.2));
    all.map(|(i, _)| i).collect()
}

/// What is read in all styles: what it is in the menu, and the text
fn reading<'a>(book: &'a Book, details: &'a Details) -> (String, &'a str) {
    let usual = || ("usual".to_owned(), sample(details));
    let readable = readable(book, details);
    let pangram = |i: usize| texts::pangrams().nth(i).map(|p| (i.to_string(), p.2));
    match book.reading {
        Reading::Own => match book.own.trim() {
            "" => ("own".to_owned(), sample(details)),
            text => ("own".to_owned(), text),
        },
        Reading::Usual if has_usual(details, &readable) => usual(),
        Reading::Pangram(i) if readable.contains(&i) => pangram(i).unwrap_or_else(usual),
        _ => {
            let main = texts::main_script(&details.scripts);
            let is_main = |i: &&usize| texts::pangrams().nth(**i).is_some_and(|p| p.1 == main);
            let best = readable.iter().find(is_main).or(readable.first());
            best.and_then(|i| pangram(*i)).unwrap_or_else(usual)
        }
    }
}

/// Whether there is a text that isn't a pangram, or nothing else
fn has_usual(details: &Details, readable: &[usize]) -> bool {
    !details.sample.is_empty() || readable.is_empty()
}

/// The pangram after the one that is shown, or the first one
pub fn next_reading(book: &Book) -> Reading {
    let Some(details) = &book.details else {
        return book.reading;
    };
    let readable = readable(book, details);
    let (now, _) = reading(book, details);
    let next = readable.iter().position(|i| i.to_string() == now);
    let next = next.map_or(0, |i| (i + 1) % readable.len());
    readable
        .get(next)
        .map_or(Reading::Best, |i| Reading::Pangram(*i))
}

/// All styles with a pangram
fn readings(book: &Book, details: &Details) -> Vec<Part> {
    let (value, text) = reading(book, details);
    let readable = readable(book, details);
    let mut options: Vec<_> = texts::pangrams()
        .enumerate()
        .filter(|(i, _)| readable.contains(i))
        .map(|(i, p)| format!("{i}={}", tr_now!(p.0)))
        .collect();
    if has_usual(details, &readable) {
        options.push(format!("usual={}", tr!("Default sample")));
    }
    options.extend(["-".to_owned(), format!("own={}", tr!("Custom text"))]);
    let mut all = vec![Part::new("view", "reading-row", |id, page| {
        page.view(id, "w-full shrink-0 flex-row items-center gap-2", |page| {
            page.view("reading-box", "flex-1 min-w-0", |page| {
                select("reading", &options.join("\n"), &value, page);
            });
            button("next", tr!("Next"), "default", readable.len() < 2).draw(page);
        });
    })];
    if book.reading == Reading::Own {
        all.push(own_text("own", &book.own_shown[1]));
    }
    all.push(slider(
        "size".into(),
        tr!("Size"),
        SIZES,
        1.0,
        book.size_shown,
    ));
    let styles = details.styles.iter().take(MAX_STYLES).enumerate();
    all.extend(styles.map(|(i, style)| {
        Part::new("view", format!("read-{i}"), |id, page| {
            page.view(id, "w-full shrink-0 flex-col gap-1", |page| {
                page.text(&format!("{id}-name"), &note_of(details, style), NOTE);
                let class = "w-full text-fg leading-tight break-words";
                let props = in_one(book, i, style, text, book.size, class);
                page.put("text", &format!("{id}-text"), &props);
            });
        })
    }));
    all
}

fn characters(book: &Book) -> Vec<Part> {
    let find = Part::new("view", "find-glyph-row", |id, page| {
        page.view(id, "w-full shrink-0 flex-col px-6", |page| {
            let props = [
                val("placeholder", tr!("Search by name, code or character")),
                val("purpose", "search"),
                val("spelling", "off"),
                val("events", "input"),
                val("class", "w-full"),
            ];
            page.put("text-field", "find-glyph", &props);
        });
    });
    let grid = Part::new("grid-view", "glyphs", |id, page| {
        let selected = book.glyph.map_or(String::new(), |i| i.to_string());
        let props = [
            val("count", book.glyphs_shown.len().to_string()),
            val("item-width", "64"),
            val("item-height", "72"),
            val("selected", selected),
            val("class", "w-full flex-1 min-h-0 px-4"),
        ];
        page.put("grid-view", id, &props);
    });
    let about = Part::new("view", "glyph-row", |id, page| {
        let class =
            "w-full h-20 shrink-0 flex-row items-center gap-4 px-6 border-t border-line-faint";
        page.view(id, class, |page| about_glyph(book, page));
    });
    vec![find, grid, about]
}

fn about_glyph(book: &Book, page: &mut Page) {
    let Some(glyph) = book.shown_glyph() else {
        let text = match &book.glyphs {
            None => tr!("Loading characters…").to_owned(),
            Some(_) => trn!(
                "{count} character",
                "{count} characters",
                book.glyphs_shown.len()
            ),
        };
        return page.text("glyph-note", &text, "text-sm text-fg-muted");
    };
    let text = glyph.text.to_string();
    page.view(
        "glyph-box",
        "w-16 shrink-0 flex-row justify-center",
        |page| {
            let props = in_style(book, &text, 44.0, "text-fg whitespace-nowrap leading-tight");
            page.put("text", "glyph-large", &props);
        },
    );
    page.view("glyph-texts", "flex-1 min-w-0 flex-col gap-0.5", |page| {
        let name = match glyph.name.as_str() {
            "" => tr!("Unnamed character"),
            name => name,
        };
        page.text("glyph-name", name, "w-full text-sm text-fg truncate");
        page.text("glyph-code", &glyph.code(), NOTE);
    });
    let label = match book.copied == Some(glyph.text) {
        true => tr!("Copied"),
        false => tr!("Copy"),
    };
    button("copy", label, "default", false).draw(page);
}

fn glyph_cells(book: &Book) -> Vec<Part> {
    let Some(glyphs) = &book.glyphs else {
        return Vec::new();
    };
    let cells = range_of(book, "glyphs", book.glyphs_shown.len()).map(|i| {
        let glyph = &glyphs[book.glyphs_shown[i]];
        Part::new("list-item", format!("glyph-{i}"), |id, page| {
            let class = "w-full h-full flex-col items-center justify-center gap-1";
            let props = [val("index", i.to_string()), val("class", class)];
            page.put_with("list-item", id, &props, |page| {
                let class = "text-fg whitespace-nowrap leading-tight";
                let props = in_style(book, &glyph.text.to_string(), 28.0, class);
                page.put("text", &format!("{id}-text"), &props);
                let class = "text-[10px] text-fg-muted";
                page.text(&format!("{id}-code"), &glyph.code()[2..], class);
            });
        })
    });
    cells.collect()
}

fn about(details: &Details) -> Vec<Part> {
    let scripts: Vec<_> = details.scripts.iter().map(|s| script_name(s)).collect();
    let mut facts = vec![
        (tr!("Languages"), byo_kit::formats::list(&scripts)),
        (
            tr!("Glyphs"),
            byo_kit::formats::number(details.glyphs as f64, 0),
        ),
    ];
    let texts = details.texts.iter();
    facts.extend(texts.map(|(label, text)| (tr_now!(label), text.clone())));
    facts.push((tr!("File"), details.file.clone()));
    let facts = facts.into_iter().filter(|(_, text)| !text.is_empty());
    let rows = facts.enumerate().map(|(i, (label, text))| {
        Part::new("view", format!("fact-{i}"), |id, page| {
            page.view(id, "w-full shrink-0 flex-col gap-0.5", |page| {
                page.text(&format!("{id}-label"), label, NOTE);
                let class = "w-full text-sm text-fg";
                let text = cut(&text, MAX_ABOUT);
                let props = [val("content", text), val("class", class)];
                page.put("text", &format!("{id}-text"), &props);
            });
        })
    });
    let mut rows: Vec<_> = rows.collect();
    rows.push(Part::new("view", "about-row", |id, page| {
        page.view(id, "shrink-0 flex-row", |page| {
            button("show-too", tr!("Show in Files"), "default", false).draw(page);
        });
    }));
    rows
}

fn menus(book: &Book) -> Vec<Part> {
    byo_kit::menus::draw(byo_kit::here!(), &MENUS, |item| {
        let name = item.name;
        let is_disabled = book.details.as_ref().is_some_and(|d| d.is_disabled);
        item.label = match (name, is_disabled) {
            ("toggle", true) => tr!("Enable"),
            ("toggle", false) => tr!("Disable"),
            ("undo", _) if !book.undo.is_empty() => tr!("Undo Move to Trash"),
            ("redo", _) if !book.redo.is_empty() => tr!("Redo Move to Trash"),
            _ => item.label,
        };
        item.standard = match name {
            "remove" => "delete",
            name => name,
        };
        if matches!(name, "list" | "grid") {
            item.choose((name == "grid") == book.is_grid);
        }
        item.disable(!is_possible(book, name));
    })
}

//! What the window looks like.

use std::collections::BTreeSet;

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if, shorten};
use byo_kit::props::get;

use super::catalog::{Icon, Set};
use super::{APP, About, App, NAME, Place, SIZES};

/// Narrower windows show either what there is at the side, or the icons, or one of them.
pub const NARROW: f64 = 600.0;
/// Those that are at least that wide show everything.
pub const WIDE: f64 = 940.0;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 3] = [
    (
        "File",
        &[
            ("folder", "Open folder…", "Ctrl+O"),
            ("file", "Open picture…", "Ctrl+Shift+O"),
            LINE,
            ("save", "Save picture…", "Ctrl+S"),
            ("show", "Show in Files", "Ctrl+R"),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "Edit",
        &[
            ("copy-name", "Copy name", "Ctrl+C"),
            ("copy-line", "Copy as command", "Ctrl+Shift+C"),
            ("copy-picture", "Copy picture", "Ctrl+P"),
            LINE,
            ("find", "Find", "Ctrl+F"),
        ],
    ),
    (
        "View",
        &[
            ("larger", "Larger icons", "Ctrl++"),
            ("smaller", "Smaller icons", "Ctrl+-"),
            ("usual", "Usual size", "Ctrl+0"),
            LINE,
            ("details", "Details", "Ctrl+I"),
            ("toolbar", "Customize toolbar…", ""),
        ],
    ),
];

/// Those for the right button
const POPUP: [Item; 7] = [
    ("copy-name", "Copy name", "Ctrl+C"),
    ("copy-line", "Copy as command", "Ctrl+Shift+C"),
    ("copy-picture", "Copy picture", "Ctrl+P"),
    ("save", "Save picture…", "Ctrl+S"),
    LINE,
    ("show", "Show in Files", "Ctrl+R"),
    ("details", "Details", "Ctrl+I"),
];

/// The sizes that icons are usually shown in
const SAMPLES: [u32; 6] = [16, 22, 24, 32, 48, 64];

/// The sizes of pictures to copy
const PICTURES: [u32; 9] = [16, 24, 32, 48, 64, 128, 256, 512, 1024];

/// So many other names of a symbol are listed.
const MOST_SAME: usize = 12;

/// How wide a letter of the names below icons is, about
const LETTER: u32 = 6;

const CARD: &str =
    "w-full shrink-0 flex-col rounded-xl border border-line-faint bg-raised overflow-clip";
const ROW: &str = "w-full flex-row items-center gap-3 px-3 py-2";
const SMALL: &str = "text-xs text-fg-muted";

/// What was drawn where
#[derive(Default)]
pub struct Places {
    bar: Parts,
    top: Parts,
    rows: Parts,
    middle: Parts,
    items: Parts,
    details: Parts,
    titles: Parts,
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", NAME),
        val("app-id", APP),
        val("width", "1080"),
        val("height", "700"),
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
                    val("item-height", "28"),
                    val("class", "w-full flex-1 min-h-0 px-2"),
                ];
                page.put("list-view", "rows", &list);
            });
            page.view("right", "flex-1 min-w-0 h-full flex-col", |page| {
                let class = "w-full h-safe-top-or-13 px-safe-top-or-3 shrink-0";
                let bar = [val("name", APP), val("window", "w"), val("class", class)];
                page.put("toolbar", "bar-top", &bar);
                page.view("rest", "w-full flex-1 min-h-0 flex-row", |page| {
                    let middle = [val("class", "hidden"), val("events", "pointerdown")];
                    page.put_with("view", "middle", &middle, |_| ());
                    page.view("details", "hidden", |_| ());
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

pub fn all(app: &mut App, page: &mut Page) {
    let has_side = app.is_seen(Place::Side);
    let has_right = app.is_seen(Place::Grid) || app.is_seen(Place::Details);
    let class = match (has_side, has_right) {
        (false, _) => "hidden",
        (_, false) => "w-full h-full flex-col bg-raised rounded-concentric",
        _ => {
            "w-[220px] h-full shrink-0 flex-col border-r border-line-faint bg-raised rounded-l-concentric"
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
    let class = match app.is_seen(Place::Grid) {
        true => "flex-1 min-w-0 h-full flex-col",
        false => "hidden",
    };
    page.patch("view", "middle", &[val("class", class)]);
    let class = match (app.is_seen(Place::Details), app.is_wide()) {
        (false, _) => "hidden",
        (_, true) => {
            "w-[320px] shrink-0 h-full flex-col gap-3 px-4 pt-1 pb-6 border-l border-line-faint \
             overflow-y-scroll"
        }
        _ => "flex-1 min-w-0 h-full flex-col gap-3 px-4 pt-1 pb-6 overflow-y-scroll",
    };
    page.patch("view", "details", &[val("class", class)]);

    let parts = bar(app);
    app.parts.bar.update_in("toolbar", "bar-top", parts, page);
    let parts = top(app);
    app.parts.top.update("side-top", parts, page);
    rows(app, page);
    middle(app, page);
    let parts = match app.is_seen(Place::Details) {
        true => details(app),
        false => Vec::new(),
    };
    app.parts.details.update("details", parts, page);
    let parts = menus(app);
    app.parts.titles.update_in("menu", "bar", parts, page);
}

/// With commas between thousands
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn bar(app: &App) -> Vec<Part> {
    let icon = |page: &mut Page, name: &str, icon: &str, label: &str, more: &[Prop]| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", !app.can(name));
        props.extend_from_slice(more);
        page.put("button", &format!("tb-{name}"), &props);
    };
    let button = |name: &'static str, image: &'static str, label: &'static str| {
        Part::new("button", format!("tb-{name}"), |_, page| {
            icon(page, name, image, label, &[]);
        })
    };
    let hidden = |name: &'static str, image: &'static str, label: &'static str| {
        Part::new("button", format!("tb-{name}"), |_, page| {
            icon(page, name, image, label, &[flag("hidden")]);
        })
    };
    let mut all = Vec::new();
    if !app.is_wide() && app.can("back") {
        all.push(button("back", "sf:chevron.left fd:go-previous", "Back"));
    }
    let rows = app.catalog.rows();
    let row = app.catalog.row_of(&app.choice).and_then(|at| rows.get(at));
    let title = row.map_or("Icons", |r| r.label.as_str());
    let folder = app
        .folder
        .as_ref()
        .filter(|_| app.choice.set == Some(Set::Files));
    let folder = folder
        .and_then(|f| f.file_name())
        .map(|n| n.to_string_lossy());
    let title = match &app.choice.group {
        None => folder.as_deref().unwrap_or(title),
        Some(_) => title,
    };
    let note = match app.shown.len() {
        1 => "1 icon".to_owned(),
        n => format!("{} icons", thousands(n)),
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
    all.push(Part::new("button-group", "sizes", |id, page| {
        let props = [val("label", "Size"), flag("separators")];
        page.put_with("button-group", id, &props, |page| {
            let image = "sf:minus.magnifyingglass fd:zoom-out";
            icon(page, "smaller", image, "Smaller icons", &[]);
            let image = "sf:plus.magnifyingglass fd:zoom-in";
            icon(page, "larger", image, "Larger icons", &[]);
        });
    }));
    all.push(button(
        "copy-name",
        "sf:doc.on.doc fd:edit-copy",
        "Copy name",
    ));
    all.push(button(
        "details",
        "sf:sidebar.right fd:sidebar-show-right",
        "Details",
    ));
    // For those who want them
    all.push(hidden(
        "copy-line",
        "sf:terminal fd:utilities-terminal",
        "Copy as command",
    ));
    all.push(hidden(
        "copy-picture",
        "sf:photo fd:image-x-generic",
        "Copy picture",
    ));
    all.push(hidden(
        "save",
        "sf:square.and.arrow.down fd:document-save",
        "Save picture",
    ));
    all.push(hidden(
        "folder",
        "sf:folder fd:document-open",
        "Open folder",
    ));
    all
}

fn do_button(name: &str, label: &str, is_disabled: bool, page: &mut Page) {
    let mut props = vec![val("label", label), val("size", "sm")];
    flag_if(&mut props, "disabled", is_disabled);
    page.put("button", &format!("do-{name}"), &props);
}

/// What is above the list at the side
fn top(app: &App) -> Vec<Part> {
    let mut all = vec![
        Part::new("view", "side-space", |id, page| {
            page.view(id, "w-full h-safe-top-or-3 shrink-0", |_| ());
        }),
        Part::new("text-field", app.field(), |id, page| {
            let props = [
                val("placeholder", "Search"),
                val("spelling", "off"),
                val("events", "input,change"),
                val("variant", "bubble"),
                val("class", "w-full"),
            ];
            page.put("text-field", id, &props);
        }),
    ];
    if app.is_narrow() && !app.text.is_empty() {
        let label = format!("Show {} icons", thousands(app.shown.len()));
        all.push(Part::new("button", "do-results", |_, page| {
            do_button("results", &label, app.shown.is_empty(), page);
        }));
    }
    all
}

/// The list at the side
fn rows(app: &mut App, page: &mut Page) {
    let rows = app.catalog.rows();
    // In a narrow window, one can choose the same again.
    let at = app.catalog.row_of(&app.choice);
    let at = at.filter(|_| !app.is_narrow() || app.place != Place::Side);
    let props = [
        val("count", rows.len().to_string()),
        val("selected", at.map_or(String::new(), |i| i.to_string())),
    ];
    page.patch("list-view", "rows", &props);
    let (first, end) = app.side_range;
    let range = first.min(rows.len())..end.min(rows.len());
    let items = range.map(|i| {
        let row = &rows[i];
        Part::new("list-item", format!("r-{i}"), |id, page| {
            let (space, look) = match &row.choice.group {
                Some(_) => ("pl-6", "text-sm text-fg"),
                None => ("pl-2", "text-sm font-semibold text-fg"),
            };
            let class = format!("w-full h-full flex-row items-center gap-2 pr-2 {space}");
            let props = [val("index", i.to_string()), val("class", class)];
            page.put_with("list-item", id, &props, |page| {
                let look = format!("{look} flex-1 min-w-0 truncate");
                page.text(&format!("{id}-label"), &row.label, &look);
                let look = "text-xs text-fg-faint shrink-0";
                page.text(&format!("{id}-count"), &thousands(row.count), look);
            });
        })
    });
    let items = items.collect();
    app.parts.rows.update_in("list-view", "rows", items, page);
}

/// An icon, or a small picture of a file
fn picture(id: &str, icon: &Icon, size: u32, has_accent: bool, page: &mut Page) {
    let mut props = vec![val("size", size.to_string())];
    if icon.set == Set::Files {
        props.push(val("path", &*icon.name));
        return page.put("thumbnail", id, &props);
    }
    props.push(val("name", icon.full()));
    flag_if(&mut props, "accent", has_accent);
    page.put("icon", id, &props);
}

fn message(id: &str, text: &str) -> Part {
    Part::new("view", id, |id, page| {
        let class = "w-full h-full flex-col items-center justify-center p-6";
        page.view(id, class, |page| {
            let look = "text-sm text-fg-muted text-center max-w-sm";
            page.text(&format!("{id}-text"), text, look);
        });
    })
}

fn middle(app: &mut App, page: &mut Page) {
    if app.shown.is_empty() {
        let text = match (app.service.is_some(), app.missing > 0, app.text.is_empty()) {
            (false, ..) => "Nothing here knows which icons there are. Is byo-icons running?",
            (_, true, _) => "",
            (_, _, false) => "There is no icon like this.",
            _ => "There are no icons on this computer.",
        };
        app.parts.items.clear();
        app.range = (0, 0);
        return app
            .parts
            .middle
            .update("middle", vec![message("no-icons", text)], page);
    }
    let grid = Part::new("grid-view", "grid", |id, page| {
        page.put(
            "grid-view",
            id,
            &[val("class", "w-full flex-1 min-h-0 px-2")],
        );
    });
    if !app.parts.middle.has("grid") {
        app.parts.items.clear();
    }
    app.parts.middle.update("middle", vec![grid], page);
    let size = SIZES[app.size];
    let (width, height) = ((size + 40).max(112), size + 48);
    let at = app.at();
    let props = [
        val("count", app.shown.len().to_string()),
        val("selected", at.map_or(String::new(), |i| i.to_string())),
        val("item-width", width.to_string()),
        val("item-height", height.to_string()),
    ];
    page.patch("grid-view", "grid", &props);
    let count = app.shown.len();
    let range = app.range.0.min(count)..app.range.1.min(count);
    let items = range.filter_map(|i| {
        let icon = app.catalog.get(app.shown[i])?;
        Some(Part::new("list-item", format!("i-{i}"), |id, page| {
            let class = "w-full h-full flex-col items-center justify-center gap-2 px-1";
            let props = [val("index", i.to_string()), val("class", class)];
            page.put_with("list-item", id, &props, |page| {
                picture(&format!("{id}-pic"), icon, size, false, page);
                // The end of a name says more than what is before it.
                let name = shorten(icon.label(), ((width - 8) / LETTER) as usize);
                let class = "text-xs text-fg truncate max-w-full text-center";
                page.text(&format!("{id}-name"), &name, class);
            });
        }))
    });
    let items = items.collect();
    app.parts.items.update_in("grid-view", "grid", items, page);
}

fn heading(id: &'static str, text: &'static str) -> Part {
    Part::new("text", id, |id, page| {
        page.text(
            id,
            text,
            "text-xs font-semibold text-fg-muted pt-2 shrink-0",
        );
    })
}

/// A line with a name, a value and a button
fn line(id: &str, label: &str, value: &str, button: Option<(&str, &str)>, page: &mut Page) {
    page.view(id, ROW, |page| {
        page.view(
            &format!("{id}-box"),
            "flex-1 min-w-0 flex-col gap-0.5",
            |page| {
                if !label.is_empty() {
                    page.text(&format!("{id}-label"), label, SMALL);
                }
                let class = "text-sm text-fg w-full break-words";
                page.text(&format!("{id}-value"), value, class);
            },
        );
        if let Some((name, label)) = button {
            let props = [
                val("label", label),
                val("size", "sm"),
                val("variant", "ghost"),
            ];
            page.put("button", name, &props);
        }
    });
}

fn details(app: &App) -> Vec<Part> {
    let Some(icon) = app.icon() else {
        return vec![message(
            "none-chosen",
            "Choose an icon to see more about it.",
        )];
    };
    let mut all = vec![head(app, icon)];
    all.push(heading("samples", "Usual sizes"));
    for (i, (on_accent, has_accent)) in [(false, false), (true, false), (false, true), (true, true)]
        .into_iter()
        .enumerate()
    {
        // Pictures in files and those of apps stay as they are.
        if !has_accent || matches!(icon.set, Set::Symbols | Set::Theme | Set::Kinds) {
            all.push(samples(i, icon, on_accent, has_accent));
        }
    }
    all.push(heading("names", "To use it"));
    all.push(names(app, icon));
    all.push(heading("from", "Where it is from"));
    all.push(from(app, icon));
    let others = app.catalog.equivalents(icon);
    if !others.is_empty() {
        all.push(heading("others", "The same elsewhere"));
        all.push(equivalents(&others));
    }
    if app.can("save") {
        all.push(heading("picture", "As a picture"));
        all.push(export(app));
    }
    all
}

fn head(app: &App, icon: &Icon) -> Part {
    let note = match icon.set {
        Set::Files => "In a file".to_owned(),
        Set::Theme if app.catalog.is_missing(icon) => {
            let themes = app.catalog.themes_of(icon);
            let from = themes.iter().find(|(_, has)| *has).map(|(theme, _)| *theme);
            let from = from.map_or("another theme".to_owned(), |t| format!("“{t}”"));
            format!("Not in “{}”, so that of {from} is shown", app.catalog.theme)
        }
        set => set.label().to_owned(),
    };
    Part::new("view", "head", |id, page| {
        let class = "w-full flex-col items-center gap-2 py-3 shrink-0";
        page.view(id, class, |page| {
            picture("head-pic", icon, 96, false, page);
            let class = "text-base font-semibold text-fg text-center w-full break-words pt-1";
            page.text("head-name", icon.label(), class);
            page.text("head-note", &note, &format!("{SMALL} text-center w-full"));
        });
    })
}

/// The icon in all usual sizes next to each other
fn samples(i: usize, icon: &Icon, on_accent: bool, has_accent: bool) -> Part {
    Part::new("view", format!("samples-{i}"), |id, page| {
        page.view(id, "w-full flex-col gap-1 shrink-0", |page| {
            let (back, look) = match on_accent {
                true => ("bg-accent", "text-xs text-on-accent"),
                false => (
                    "bg-surface border border-line-faint",
                    "text-xs text-fg-faint",
                ),
            };
            let class =
                format!("w-full flex-row items-end justify-between px-3 py-2 rounded-xl {back}");
            page.view(&format!("{id}-row"), &class, |page| {
                for size in SAMPLES {
                    let id = format!("{id}-{size}");
                    page.view(&id, "flex-col items-center gap-1", |page| {
                        picture(&format!("{id}-pic"), icon, size, has_accent, page);
                        page.text(&format!("{id}-size"), &size.to_string(), look);
                    });
                }
            });
            if has_accent {
                let text = match on_accent {
                    true => "In the accent color, on that",
                    false => "In the accent color",
                };
                page.text(&format!("{id}-note"), text, SMALL);
            }
        });
    })
}

/// What to copy
fn names(app: &App, icon: &Icon) -> Part {
    let full = icon.full();
    let label = |by: &str| {
        let is_copied = app
            .copied
            .as_ref()
            .is_some_and(|c| c.by.0 == by && c.by.1 == full);
        if is_copied { "Copied" } else { "Copy" }
    };
    Part::new("view", "names-card", |id, page| {
        page.view(id, CARD, |page| {
            let what = if icon.set == Set::Files {
                "Path"
            } else {
                "Name"
            };
            let button = ("do-copy-name", label("name"));
            line("name-row", what, &full, Some(button), page);
            if icon.set != Set::Files {
                let button = ("do-copy-line", label("line"));
                line("line-row", "Command", &app.line(icon), Some(button), page);
            }
        });
    })
}

/// The sizes that there are files for, such as `16, 22, 48`
fn sizes(about: &About) -> String {
    let mut own = BTreeSet::new();
    let mut has_any = false;
    for file in &about.files {
        let Some((size, theme)) = file.what.split_once(' ') else {
            continue;
        };
        let Ok(size) = size.parse::<u32>() else {
            continue;
        };
        if theme != about.theme {
            continue;
        }
        // Drawings for small sizes have less in them.
        match file.path.ends_with(".svg") && size >= 64 {
            true => has_any = true,
            false => drop(own.insert(size)),
        }
    }
    let mut sizes: Vec<_> = own.iter().map(u32::to_string).collect();
    sizes.extend(has_any.then(|| "any".to_owned()));
    sizes.join(", ")
}

fn from(app: &App, icon: &Icon) -> Part {
    let themes = app.catalog.themes_of(icon);
    let list = |has: bool| {
        let themes = themes.iter().filter(|(_, h)| *h == has);
        themes.map(|(t, _)| *t).collect::<Vec<_>>().join(", ")
    };
    let (with, without) = (list(true), list(false));
    Part::new("view", "from-card", |id, page| {
        page.view(id, CARD, |page| {
            let about = app.about.as_ref();
            if let Some(file) = app.file() {
                let show = Some(("do-show", "Show"));
                line("file-row", "File", file, show, page);
            } else if icon.set == Set::Apps {
                let text = "The app says which picture it is.";
                line("file-row", "File", text, None, page);
            } else if about.is_some() {
                let text = "No theme has one, so it is drawn by the system.";
                line("file-row", "File", text, None, page);
            }
            if let Some(about) = about {
                let own = icon.name.replace('/', "-");
                if !about.found.is_empty() && about.found != own {
                    line("found-row", "Icon", &about.found, None, page);
                }
                let sizes = sizes(about);
                if !sizes.is_empty() {
                    line("sizes-row", "Sizes in pixels", &sizes, None, page);
                }
            }
            if !with.is_empty() {
                line("with-row", "Themes that have it", &with, None, page);
            }
            if !without.is_empty() && !with.is_empty() {
                line("without-row", "Themes without it", &without, None, page);
            }
            let same: &[String] = about.map_or(&[], |a| a.same.as_slice());
            if !same.is_empty() {
                let mut names = same[..same.len().min(MOST_SAME)].join(", ");
                if same.len() > MOST_SAME {
                    names += &format!(" and {} more", same.len() - MOST_SAME);
                }
                line(
                    "same-row",
                    "Other names of the same picture",
                    &names,
                    None,
                    page,
                );
            }
        });
    })
}

fn equivalents(others: &[(String, bool)]) -> Part {
    Part::new("view", "others-card", |id, page| {
        page.view(id, CARD, |page| {
            for (i, (name, is_there)) in others.iter().enumerate() {
                let id = format!("other-{i}");
                page.view(&id, ROW, |page| {
                    let icon = [val("name", &**name), val("size", "22")];
                    page.put("icon", &format!("{id}-pic"), &icon);
                    let color = if *is_there {
                        "text-fg"
                    } else {
                        "text-fg-muted"
                    };
                    let class = format!("text-sm {color} flex-1 min-w-0 break-words");
                    page.text(&format!("{id}-name"), name, &class);
                    if *is_there {
                        let props = [
                            val("label", "Show"),
                            val("size", "sm"),
                            val("variant", "ghost"),
                        ];
                        page.put("button", &format!("to-{i}"), &props);
                    } else {
                        page.text(&format!("{id}-note"), "Not here", SMALL);
                    }
                });
            }
        });
    })
}

/// How to get a picture of it
fn export(app: &App) -> Part {
    let name = app.chosen.as_deref().unwrap_or_default();
    let is_copied = |c: &super::Copied| c.by.0 == "picture" && c.by.1 == name;
    let is_copied = app.copied.as_ref().is_some_and(is_copied);
    Part::new("view", "picture-card", |id, page| {
        page.view(id, CARD, |page| {
            page.view("size-row", ROW, |page| {
                page.text("size-label", "Size", "text-sm text-fg flex-1 min-w-0");
                let options = PICTURES.map(|size| format!("{size}={size} px"));
                let props = [
                    val("options", options.join("\n")),
                    val("value", app.picture_size.to_string()),
                    val("class", "w-28 shrink-0"),
                ];
                page.put("select", "picture-size", &props);
            });
            page.view("accent-row", ROW, |page| {
                let props = [
                    val("label", "In the accent color"),
                    val("checked", app.has_accent.to_string()),
                    val("class", "flex-1"),
                ];
                page.put("switch", "picture-accent", &props);
            });
            page.view("buttons-row", ROW, |page| {
                let label = if is_copied { "Copied" } else { "Copy" };
                do_button("copy-picture", label, false, page);
                do_button("save", "Save…", false, page);
            });
        });
    })
}

fn menus(app: &App) -> Vec<Part> {
    let menus = MENUS.iter().map(|(title, items)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with("menu-item", id, &byo_kit::bar::title(title), |page| {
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
        let standard = match *name {
            "copy-name" => "copy",
            name => name,
        };
        props.extend(byo_kit::bar::standard("Edit", standard));
        flag_if(&mut props, "disabled", !app.can(name));
        if *name == "details" {
            props.push(val("type", "checkbox"));
            flag_if(&mut props, "checked", app.is_seen(Place::Details));
        }
        page.put("menu-item", &format!("{start}-{name}"), &props);
    }
}

/// A menu for the selected icon, where the event was
pub fn popup(app: &App, event: &[Prop], page: &mut Page) {
    let names = [("x", "client-x"), ("y", "client-y"), ("seat", "seat")];
    let props = names
        .iter()
        .filter_map(|(to, from)| Some(val(to, get(event, from)?)));
    page.put_with("popup", "popup", &props.collect::<Vec<_>>(), |page| {
        draw_items(app, "pop", &POPUP, page);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::File;

    #[test]
    fn numbers() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1000), "1,000");
        assert_eq!(thousands(1234567), "1,234,567");
    }

    #[test]
    fn sizes_of_files() {
        let file = |what: &str, path: &str| File {
            what: what.into(),
            path: path.into(),
        };
        let mut about = About {
            theme: "Nudge".into(),
            files: vec![
                file("48 Nudge", "/a.png"),
                file("16 Nudge", "/b.png"),
                file("16 Nudge", "/b.svg"),
                file("22 Adwaita", "/c.png"),
            ],
            ..About::default()
        };
        assert_eq!(sizes(&about), "16, 48");
        about.files.push(file("64 Nudge", "/d.svg"));
        assert_eq!(sizes(&about), "16, 48, any");
    }
}

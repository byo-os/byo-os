//! What the window looks like.

use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, cut, flag_if};

use super::fonts::{Details, quoted, sample, script_name, scripts_of};
use super::{APP, Book, Chosen, SIZES};

/// Narrower windows have either the list or what is in one.
pub const NARROW: f64 = 620.0;

/// From here on, there is space for the sidebar, too.
pub const WIDE: f64 = 880.0;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 3] = [
    (
        "File",
        &[
            ("add", "Install fonts…", "Ctrl+O"),
            ("install", "Install what is shown", "Ctrl+I"),
            LINE,
            ("show", "Show in Files", "Ctrl+Shift+R"),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "Edit",
        &[
            ("copy", "Copy character", "Ctrl+C"),
            LINE,
            ("toggle", "Disable or enable", "Ctrl+Shift+D"),
            ("remove", "Remove…", "Ctrl+Backspace"),
            LINE,
            ("find", "Find", "Ctrl+F"),
        ],
    ),
    (
        "View",
        &[
            ("sample", "Sample", "Ctrl+1"),
            ("styles", "Styles", "Ctrl+2"),
            ("characters", "Characters", "Ctrl+3"),
            ("about", "About the font", "Ctrl+4"),
            LINE,
            ("larger", "Larger", "Ctrl++"),
            ("smaller", "Smaller", "Ctrl+-"),
            ("normal", "Normal size", "Ctrl+0"),
            LINE,
            ("toolbar", "Customize toolbar…", ""),
        ],
    ),
];

/// The lists of the sidebar: what it is, what it is called, and an icon
pub const KINDS: [(&str, &str, &str); 9] = [
    ("all", "All fonts", "sf:textformat"),
    ("mine", "My fonts", "sf:person"),
    ("recent", "Recently added", "sf:clock"),
    ("sans-serif", "Sans serif", "sf:character"),
    ("serif", "Serif", "sf:character.book.closed"),
    ("monospace", "Fixed width", "sf:terminal"),
    ("handwriting", "Handwriting", "sf:signature"),
    ("display", "Display", "sf:sparkles"),
    ("symbols", "Symbols", "sf:star"),
];

const TABS: &str = "sample=Sample\nstyles=Styles\ncharacters=Characters\nabout=About";

/// The sizes below the one that can be changed
const STEPS: [u32; 6] = [48, 36, 24, 18, 14, 12];

const SIDE_ITEM: f64 = 30.0;
const NOTE: &str = "text-xs text-fg-muted";

/// The longest text that a font says about itself, as far as it is shown
const MAX_ABOUT: usize = 3000;

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Font Book"),
        val("app-id", APP),
        val("width", "1040"),
        val("height", "680"),
        val("decorations", "overlay"),
        val("bar-height", "52"),
        val("min-width", "380"),
        val("min-height", "360"),
    ];
    let body = [
        val(
            "class",
            "relative w-full h-full flex-row bg-surface rounded-concentric overflow-clip",
        ),
        val("events", "keydown,resize"),
        flag("focusable"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            page.view("side", "hidden", |page| {
                page.view("side-space", "w-full h-safe-top-or-3 shrink-0", |_| ());
                let height = KINDS.len() as f64 * SIDE_ITEM;
                side_list("kinds", "w-full shrink-0", Some(height), page);
                let class = "w-full shrink-0 px-4 pt-4 pb-1 text-xs font-semibold text-fg-muted";
                page.text("scripts-title", "Languages", class);
                side_list("scripts", "w-full flex-1 min-h-0", None, page);
            });
            page.view("left", "hidden", |page| {
                page.view(
                    "left-top",
                    "w-full flex-col shrink-0 px-3 gap-2 pb-2",
                    |_| (),
                );
                let list = [
                    val("count", "0"),
                    val("item-height", "56"),
                    val("class", "w-full flex-1 min-h-0"),
                ];
                page.put("list-view", "list", &list);
            });
            page.view("right", "flex-1 min-w-0 h-full flex-col", |page| {
                let class = "w-full h-safe-top-or-13 px-safe-top-or-3 shrink-0";
                let bar = [val("name", APP), val("window", "w"), val("class", class)];
                page.put("toolbar", "bar-top", &bar);
                page.view("head", "w-full shrink-0 flex-col gap-3 px-6 pb-3", |_| ());
                page.view("stage", "w-full flex-1 min-h-0 flex-col", |_| ());
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

fn side_list(id: &str, class: &str, height: Option<f64>, page: &mut Page) {
    let mut props = vec![
        val("count", "0"),
        val("item-height", SIDE_ITEM.to_string()),
        val("class", class),
    ];
    props.extend(height.map(|h| val("height", h.to_string())));
    page.put("list-view", id, &props);
}

pub fn file_dialog(page: &mut Page) {
    let props = [
        val("mode", "open"),
        flag("multiple"),
        val("title", "Install fonts"),
        val("filters", "Fonts:*.ttf *.otf *.ttc *.otc"),
        val("parent", "w"),
    ];
    page.put("file-dialog", "ask", &props);
}

/// Whether a font should really go
pub fn question(name: &str, page: &mut Page) {
    let title = format!("Remove “{}”?", cut(name, 40));
    let window = [
        val("title", title.as_str()),
        val("app-id", APP),
        val("parent", "w"),
        val("width", "380"),
        val("height", "150"),
        flag("fixed"),
        flag("modal"),
        flag("sheet"),
    ];
    let body = [
        val(
            "class",
            "w-full h-full flex-col gap-2 p-4 bg-surface rounded-concentric overflow-clip",
        ),
        val("events", "keydown"),
        flag("focusable"),
    ];
    page.put_with("app-window", "sure", &window, |page| {
        page.put_with("view", "sure-body", &body, |page| {
            page.text("sure-title", &title, "text-base font-semibold text-fg");
            let note =
                "All of its styles go to the trash, and other programs can’t use it any more.";
            page.text("sure-note", note, "text-sm text-fg-muted");
            page.view("sure-space", "flex-1", |_| ());
            page.view("sure-row", "w-full flex-row justify-end gap-2", |page| {
                let no = [val("label", "Cancel"), val("variant", "default")];
                page.put("button", "do-remove-no", &no);
                let yes = [val("label", "Remove"), val("variant", "primary")];
                page.put("button", "do-remove-yes", &yes);
            });
        });
    });
}

/// Whether there is something to do for an item of the menu.
pub fn is_possible(book: &Book, name: &str) -> bool {
    let details = book.details.as_ref();
    let is_family = matches!(book.chosen, Some(Chosen::Family(_)));
    match name {
        "add" => book.service.is_some(),
        "install" => is_new(book) && !book.is_installing,
        "show" => details.is_some() && book.opener.is_some(),
        "toggle" | "remove" => is_family && details.is_some_and(|d| d.is_mine) && !book.is_asking,
        "copy" => book.tab == "characters" && book.shown_glyph().is_some(),
        "sample" | "styles" | "characters" | "about" => details.is_some(),
        "larger" | "smaller" | "normal" => details.is_some() && book.tab == "sample",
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
    let has_list = !is_narrow || !has_one;

    // The buttons of the window are over the first of these that is there.
    let class = match has_side {
        true => {
            "w-[196px] h-full shrink-0 flex-col border-r border-line-faint bg-raised rounded-l-concentric"
        }
        false => "hidden",
    };
    page.patch("view", "side", &[val("class", class)]);
    let class = match (has_list, is_narrow, has_side) {
        (false, ..) => "hidden",
        (_, true, _) => "w-full h-full flex-col bg-raised rounded-concentric",
        (_, _, true) => "w-[260px] h-full shrink-0 flex-col border-r border-line-faint",
        _ => {
            "w-[260px] h-full shrink-0 flex-col border-r border-line-faint bg-raised rounded-l-concentric"
        }
    };
    let corners = |is_first: bool| match is_first {
        true => val("safe-corners", "inherit"),
        false => val("safe-corners", "0 inherit inherit inherit"),
    };
    page.patch("view", "left", &[val("class", class), corners(!has_side)]);
    let class = match is_narrow && !has_one {
        true => "hidden",
        false => "flex-1 min-w-0 h-full flex-col",
    };
    let right = [val("class", class), corners(!has_side && !has_list)];
    page.patch("view", "right", &right);

    fonts(book, page);
    let bar = bar(book);
    book.bar.update_in("toolbar", "bar-top", bar, page);
    if has_side {
        side(book, page);
    }
    let top = top(book);
    book.top.update("left-top", top, page);
    list(book, page);
    let head = head(book);
    book.head.update("head", head, page);
    stage(book, page);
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
fn family_of(book: &Book, style: &super::Style) -> Option<String> {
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

fn bar(book: &Book) -> Vec<Part> {
    let icon = |name: &str, icon: &str, label: &str| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", !is_possible(book, name));
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let space = Part::new("toolbar-space", "space", |id, page| {
        page.put("toolbar-space", id, &[flag("flexible")]);
    });
    let mut all = Vec::new();
    if book.is_narrow() && book.chosen.is_some() {
        all.push(icon("back", "sf:chevron.left fd:go-previous", "Back"));
    }
    all.push(space);
    let is_disabled = book.details.as_ref().is_some_and(|d| d.is_disabled);
    all.push(match is_disabled {
        true => icon("toggle", "sf:eye fd:view-visible", "Enable"),
        false => icon("toggle", "sf:eye.slash fd:view-hidden", "Disable"),
    });
    all.push(icon("remove", "sf:trash fd:edit-delete", "Remove"));
    all.push(icon("show", "sf:folder fd:folder", "Show in Files"));
    all.push(icon("add", "sf:plus fd:list-add", "Install fonts"));
    all
}

/// The lists of the sidebar for languages, by what they are
pub fn script_kinds(book: &Book) -> Vec<String> {
    let all = scripts_of(&book.families).into_iter();
    all.map(|(code, _)| format!("in {code}")).collect()
}

fn side(book: &mut Book, page: &mut Page) {
    let row = |id: &str, index: usize, icon: Option<&str>, label: &str, count: Option<usize>| {
        Part::new("list-item", id, |id, page| {
            let class = "w-full h-full flex-row items-center px-4 gap-2";
            let props = [val("index", index.to_string()), val("class", class)];
            page.put_with("list-item", id, &props, |page| {
                if let Some(icon) = icon {
                    let icon = [
                        val("name", icon),
                        val("size", "16"),
                        val("class", "shrink-0"),
                    ];
                    page.put("icon", &format!("{id}-icon"), &icon);
                }
                let class = "flex-1 min-w-0 text-sm text-fg truncate";
                page.text(&format!("{id}-label"), label, class);
                if let Some(count) = count {
                    page.text(&format!("{id}-count"), &count.to_string(), NOTE);
                }
            });
        })
    };
    let at = |at: Option<usize>| val("selected", at.map_or(String::new(), |i| i.to_string()));

    let kinds = KINDS.iter().enumerate();
    let kinds = kinds
        .map(|(i, (name, label, icon))| row(&format!("kind-{name}"), i, Some(*icon), label, None));
    let kinds = kinds.collect();
    let chosen = KINDS.iter().position(|k| k.0 == book.kind);
    let props = [val("count", KINDS.len().to_string()), at(chosen)];
    page.patch("list-view", "kinds", &props);
    book.kinds.update_in("list-view", "kinds", kinds, page);

    let scripts = scripts_of(&book.families);
    let chosen = scripts
        .iter()
        .position(|s| book.kind.strip_prefix("in ") == Some(s.0));
    let props = [val("count", scripts.len().to_string()), at(chosen)];
    let scripts = scripts.iter().enumerate();
    let scripts = scripts.map(|(i, (code, count))| {
        row(
            &format!("script-{code}"),
            i,
            None,
            script_name(code),
            Some(*count),
        )
    });
    let scripts = scripts.collect();
    page.patch("list-view", "scripts", &props);
    book.scripts
        .update_in("list-view", "scripts", scripts, page);
}

fn select(id: &str, options: &str, value: &str, page: &mut Page) {
    let props = [
        val("options", options),
        val("value", value),
        val("class", "w-full"),
    ];
    page.put("select", id, &props);
}

/// What is above the list
fn top(book: &Book) -> Vec<Part> {
    let space = Part::new("view", "left-space", |id, page| {
        let class = match book.has_side() {
            true => "w-full h-1 shrink-0",
            false => "w-full h-safe-top-or-3 shrink-0",
        };
        page.view(id, class, |_| ());
    });
    let find = Part::new("text-field", "find", |id, page| {
        let props = [
            val("placeholder", "Search"),
            val("spelling", "off"),
            val("events", "input"),
            val("class", "w-full"),
        ];
        page.put("text-field", id, &props);
    });
    let mut all = vec![space, find];
    if !book.has_side() {
        // Instead of the sidebar
        let kinds = KINDS
            .iter()
            .map(|(name, label, _)| format!("{name}={label}"));
        let scripts = scripts_of(&book.families).into_iter();
        let scripts = scripts.map(|(code, _)| format!("in {code}={}", script_name(code)));
        let options: Vec<_> = kinds.chain(scripts).collect();
        all.push(Part::new("select", "kind", |id, page| {
            select(id, &options.join("\n"), &book.kind, page);
        }));
    }
    if book.is_narrow() {
        all.push(button("add-too", "Install fonts…", "default", false));
    }
    all
}

/// `18 styles`
fn count(number: usize, one: &str, many: &str) -> String {
    match number {
        1 => format!("1 {one}"),
        _ => format!("{number} {many}"),
    }
}

/// The items from `range` that there are, for a list of so many
fn range_of(book: &Book, list: &str, count: usize) -> std::ops::Range<usize> {
    let (first, end) = book.ranges.get(list).copied().unwrap_or_default();
    first.min(count)..end.min(count)
}

fn list(book: &mut Book, page: &mut Page) {
    let total = book.shown.len();
    let family = |i: usize| &book.families[book.shown[i]];
    let at = (0..total).find(|i| book.family() == Some(&family(*i).name));
    let items = range_of(book, "list", total).map(|i| {
        let family = family(i);
        // Letters of a font without any would be those of another one.
        let has_letters = family.scripts.iter().any(|s| s == "Latn");
        let font = quoted(&family.name).filter(|_| has_letters && !family.is_disabled);
        Part::new("list-item", format!("item-{i}"), |id, page| {
            let class = "w-full h-full flex-col justify-center px-4 gap-0.5";
            let props = [val("index", i.to_string()), val("class", class)];
            page.put_with("list-item", id, &props, |page| {
                let color = match family.is_disabled {
                    true => "text-fg-muted",
                    false => "text-fg",
                };
                let class = format!("w-full text-lg leading-tight truncate {color}");
                let mut name = vec![val("content", family.name.as_str()), val("class", class)];
                name.extend(font.map(|f| val("font-family", f)));
                page.put("text", &format!("{id}-name"), &name);
                let note = match family.is_disabled {
                    true => "Disabled".to_owned(),
                    false => count(family.styles, "style", "styles"),
                };
                page.text(&format!("{id}-note"), &note, NOTE);
            });
        })
    });
    let items = items.collect();
    let props = [
        val("count", total.to_string()),
        val("selected", at.map_or(String::new(), |i| i.to_string())),
    ];
    page.patch("list-view", "list", &props);
    book.items.update_in("list-view", "list", items, page);
}

fn category_name(category: &str) -> &str {
    let known = KINDS.iter().find(|k| k.0 == category);
    known.map_or("Emoji", |k| k.1)
}

/// Name, what it is, and what one can look at
fn head(book: &Book) -> Vec<Part> {
    let mut all = Vec::new();
    if let Some(details) = &book.details {
        all.extend(titles(book, details));
    }
    if let Some(error) = &book.error {
        all.push(Part::new("view", "error-box", |id, page| {
            let class = "w-full max-h-24 overflow-y-scroll flex-col rounded-xl border border-line-faint bg-raised px-3 py-2";
            page.view(id, class, |page| {
                let class = "w-full shrink-0 text-sm text-danger";
                let props = [val("content", cut(error, MAX_ABOUT)), val("class", class)];
                page.put("text", "error", &props);
            });
        }));
    }
    if book.details.is_some() {
        all.push(Part::new("segmented", "tab", |id, page| {
            let props = [
                val("options", TABS),
                val("value", book.tab.as_str()),
                val("class", "self-start max-w-full"),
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
    facts.push(count(details.styles.len(), "style", "styles"));
    if !details.axes.is_empty() {
        facts.push("variable".to_owned());
    }
    if details.is_disabled {
        facts.push("disabled, so that no program finds it".to_owned());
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
                true => "This font is installed.",
                false => "This font isn’t installed.",
            };
            page.text("new-note", text, "flex-1 min-w-0 text-sm text-fg");
        }
        if is_new(book) {
            let label = match (book.is_installing, book.files.len()) {
                (true, _) => "Installing…".to_owned(),
                (_, 1) => "Install".to_owned(),
                (_, files) => format!("Install all {files}"),
            };
            button("install", &label, "primary", book.is_installing).draw(page);
        }
    });
}

/// What is chosen above it
fn stage(book: &mut Book, page: &mut Page) {
    let details = book.details.as_ref();
    let (name, rows) = match (details, book.tab.as_str()) {
        (None, _) => ("empty", empty(book)),
        (Some(details), "styles") => ("pane-styles", styles(book, details)),
        (Some(_), "characters") => ("pane-characters", characters(book)),
        (Some(details), "about") => ("pane-about", about(details)),
        (Some(details), _) => ("pane-sample", samples(book, details)),
    };
    if !book.stage.has(name) {
        book.rows.clear();
        book.cells.clear();
    }
    let pane = Part::new("view", name, |id, page| {
        let class = match id {
            "empty" => "w-full h-full flex-col items-center justify-center gap-3 p-6",
            "pane-sample" => {
                "w-full flex-1 min-h-0 overflow-y-scroll flex-col gap-4 px-6 pt-1 pb-6"
            }
            "pane-about" => "w-full flex-1 min-h-0 overflow-y-scroll flex-col gap-3 px-6 pt-1 pb-6",
            _ => "w-full flex-1 min-h-0 flex-col gap-2",
        };
        page.view(id, class, |_| ());
    });
    book.stage.update("stage", vec![pane], page);
    book.rows.update(name, rows, page);
    match name {
        "pane-styles" => {
            let cells = style_cells(book);
            book.cells.update_in("list-view", "styles", cells, page);
        }
        "pane-characters" => {
            let cells = glyph_cells(book);
            book.cells.update_in("grid-view", "glyphs", cells, page);
        }
        _ => {}
    }
}

fn empty(book: &Book) -> Vec<Part> {
    if book.chosen.is_some() || book.service.is_none() {
        return Vec::new();
    }
    let icon = Part::new("icon", "empty-icon", |id, page| {
        let props = [
            val("name", "sf:textformat fd:preferences-desktop-font"),
            val("size", "64"),
            val("class", "opacity-60"),
        ];
        page.put("icon", id, &props);
    });
    let note = Part::new("text", "empty-note", |id, page| {
        let text = match book.families.is_empty() {
            true => "There are no fonts.",
            false => "Choose a font to see what it looks like.",
        };
        page.text(id, text, "text-sm text-fg-muted text-center");
    });
    vec![
        icon,
        note,
        button("add-too-2", "Install fonts…", "default", false),
    ]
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

fn samples(book: &Book, details: &Details) -> Vec<Part> {
    let mut all = Vec::new();
    if details.styles.len() > 1 {
        all.push(Part::new("select", "style", |id, page| {
            // Names of files with several families don't say which one it is.
            let has_others = details.styles.iter().any(|s| s.family != details.family);
            let styles = details.styles.iter().enumerate();
            let options = styles.map(|(i, s)| match has_others {
                true => format!("{i}={} {}", s.family, s.name),
                false => format!("{i}={}", s.name),
            });
            let options: Vec<_> = options.collect();
            select(id, &options.join("\n"), &book.style.to_string(), page);
        }));
    }
    let slider = |id: String, label: &str, range: (f64, f64), step: f64, value: f64| {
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
    };
    all.push(slider("size".into(), "Size", SIZES, 1.0, book.size_shown));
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
    let usual = sample(details);
    all.push(Part::new("text-field", "sample", |id, page| {
        let props = [
            val("placeholder", usual),
            val("default-value", book.sample_shown.as_str()),
            val("spelling", "off"),
            val("events", "input"),
            val("class", "w-full"),
        ];
        page.put("text-field", id, &props);
    }));
    let text = match book.sample.trim() {
        "" => usual,
        text => text,
    };
    all.push(Part::new("text", "large", |id, page| {
        let class = "w-full shrink-0 text-fg leading-tight";
        page.put("text", id, &in_style(book, text, book.size, class));
    }));
    all.extend(STEPS.iter().map(|size| {
        Part::new("view", format!("step-{size}"), |id, page| {
            page.view(
                id,
                "w-full shrink-0 flex-row items-baseline gap-3",
                |page| {
                    let class = "w-6 shrink-0 text-xs text-fg-muted";
                    page.text(&format!("{id}-size"), &size.to_string(), class);
                    let class = "flex-1 min-w-0 text-fg truncate";
                    let props = in_style(book, text, f64::from(*size), class);
                    page.put("text", &format!("{id}-text"), &props);
                },
            );
        })
    }));
    all
}

fn styles(book: &Book, details: &Details) -> Vec<Part> {
    vec![Part::new("list-view", "styles", |id, page| {
        let props = [
            val("count", details.styles.len().to_string()),
            val("item-height", "76"),
            val("selected", book.style.to_string()),
            val("class", "w-full flex-1 min-h-0"),
        ];
        page.put("list-view", id, &props);
    })]
}

fn style_cells(book: &Book) -> Vec<Part> {
    let Some(details) = &book.details else {
        return Vec::new();
    };
    let text = match book.sample.trim() {
        "" => sample(details),
        text => text,
    };
    let cells = range_of(book, "styles", details.styles.len()).map(|i| {
        let style = &details.styles[i];
        Part::new("list-item", format!("style-{i}"), |id, page| {
            let class = "w-full h-full flex-col justify-center px-6 gap-1";
            let props = [val("index", i.to_string()), val("class", class)];
            page.put_with("list-item", id, &props, |page| {
                let name = match style.family == details.family {
                    true => style.name.clone(),
                    false => format!("{} {}", style.family, style.name),
                };
                page.text(
                    &format!("{id}-name"),
                    &format!("{name} · {}", style.weight),
                    NOTE,
                );
                let class = "w-full text-2xl text-fg truncate";
                let mut props = vec![
                    val("content", text),
                    val("class", class),
                    val("font-weight", style.weight.as_str()),
                ];
                props.extend(family_of(book, style).map(|f| val("font-family", f)));
                if !style.variations.is_empty() {
                    let variations = style.variations.as_str();
                    props.push(val("font-variation-settings", variations));
                }
                page.put("text", &format!("{id}-text"), &props);
            });
        })
    });
    cells.collect()
}

fn characters(book: &Book) -> Vec<Part> {
    let find = Part::new("view", "find-row", |id, page| {
        page.view(id, "w-full shrink-0 flex-col px-6", |page| {
            let props = [
                val("placeholder", "Search for a name, a code or a character"),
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
            None => "Reading the characters…".to_owned(),
            Some(_) => count(book.glyphs_shown.len(), "character", "characters"),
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
            "" => "Without a name",
            name => name,
        };
        page.text("glyph-name", name, "w-full text-sm text-fg truncate");
        page.text("glyph-code", &glyph.code(), NOTE);
    });
    let label = match book.copied == Some(glyph.text) {
        true => "Copied",
        false => "Copy",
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
        ("Languages", scripts.join(", ")),
        ("Glyphs", details.glyphs.to_string()),
    ];
    facts.extend(details.texts.iter().cloned());
    facts.push(("File", details.file.clone()));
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
            button("show-too", "Show in Files", "default", false).draw(page);
        });
    }));
    rows
}

fn menus(book: &Book) -> Vec<Part> {
    let menus = MENUS.iter().map(|(title, items)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with("menu-item", id, &[val("label", *title)], |page| {
                for (i, (name, label, keys)) in items.iter().enumerate() {
                    if *name == "-" {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("line-{title}-{i}"), &line);
                        continue;
                    }
                    let is_disabled = book.details.as_ref().is_some_and(|d| d.is_disabled);
                    let label = match (*name, is_disabled) {
                        ("toggle", true) => "Enable",
                        ("toggle", false) => "Disable",
                        _ => *label,
                    };
                    let mut props = vec![val("label", label)];
                    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                    flag_if(&mut props, "disabled", !is_possible(book, name));
                    page.put("menu-item", &format!("menu-{name}"), &props);
                }
            });
        })
    });
    menus.collect()
}

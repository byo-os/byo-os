//! What windows look like, and the tabs in them.

use byo::Prop;
use byo_kit::activity;
use byo_kit::alert::Alert;
use byo_kit::formats;
use byo_kit::mirror::{CHOICES, Writing};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::share;
use byo_kit::{tr, tr_later, tr_now, trc, trn};

use crate::doc::{self, Document, Kind, LISTED};
use crate::settings::MONO;
use crate::styles::{BLOCKS, Block, STYLES};
use crate::windows::Window;
use crate::{APP, Ask, MENUS, Settings, Tab, text};

const LENS: &str = "sf:magnifyingglass fd:edit-find";

/// How high a line is in what is too large for a field
const LINE_HEIGHT: usize = 20;

/// More of a line can't be seen anyway, however wide the window is.
const WIDEST: usize = 1000;

const ICON: &str = "sf:doc.text fd:text-x-generic";

/// A window without tabs
pub fn frame(w: u64, window: &Window, size: (f64, f64), at: Option<(f64, f64)>, page: &mut Page) {
    let mut props = vec![
        val("title", ""),
        val("app-id", APP),
        val("width", size.0.to_string()),
        val("height", size.1.to_string()),
        val("min-width", "340"),
        val("min-height", "220"),
    ];
    if let Some((x, y)) = at {
        props.extend([val("x", x.to_string()), val("y", y.to_string())]);
    }
    page.put_with("app-window", &format!("w{w}"), &props, |page| {
        let class = "w-full h-full flex-col skin-window-content dir-auto rounded-b-concentric overflow-clip";
        let props = [val("class", class), val("events", "keydown")];
        page.put_with("view", &format!("frame{w}"), &props, |page| {
            page.put_with("tab-view", &format!("tabs{w}"), &window.props(w), |_| ());
        });
    });
    let bar = [val("window", format!("w{w}"))];
    page.put_with("menu", &format!("menu{w}"), &bar, |_| ());
}

fn label(tab: &Tab) -> Vec<Prop> {
    let mut label = vec![val("label", &*tab.document.name), val("icon", ICON)];
    flag_if(&mut label, "edited", tab.document.is_changed());
    label
}

/// Put a tab into its window. What is in it is only made if it is new, and stays as it is otherwise.
pub fn insert(n: u64, tab: &mut Tab, is_new: bool, page: &mut Page) {
    let w = tab.window;
    tab.shown.label = label(tab);
    // Files that are dropped on the text would be inserted by it otherwise.
    let body = [
        val("class", "w-full flex-1 min-h-0 flex-col"),
        val("events", "keydown, dragover capture"),
    ];
    page.patch_with("tab-view", &format!("tabs{w}"), |page| {
        let id = format!("tab{w}-{n}");
        page.put_with("tab", &id, &tab.shown.label, |page| {
            let id = format!("body{n}");
            match is_new {
                true => page.put_with("view", &id, &body, |page| places(n, page)),
                false => page.put("view", &id, &body),
            }
        });
    });
}

/// The parts of a tab that stay
fn places(n: u64, page: &mut Page) {
    page.view(&format!("top{n}"), "w-full shrink-0 flex-col", |_| ());
    // The text keeps the focus while someone types here, and with it what is selected.
    let over = [
        val("class", "w-full shrink-0 flex-col"),
        val("events", "keydown"),
        flag("focus-over"),
    ];
    page.put_with("view", &format!("over{n}"), &over, |_| ());
    let class = "w-full flex-1 min-h-0 flex-col bg-field inside-fg-on-field";
    page.view(&format!("stage{n}"), class, |_| ());
    let class = "w-full h-7 px-status gap-4 shrink-0 flex-row items-center skin-status-bar";
    page.view(&format!("foot{n}"), class, |_| ());
}

pub fn tab(n: u64, tab: &mut Tab, settings: &Settings, page: &mut Page) {
    let label = label(tab);
    if label != tab.shown.label {
        let mut props = label.clone();
        props.extend((!tab.document.is_changed()).then(|| Prop::remove("edited")));
        page.patch("tab", &format!("tab{}-{n}", tab.window), &props);
        tab.shown.label = label;
    }
    let parts = match tab.document.is_rich() {
        true => vec![toolbar(n, tab)],
        false => Vec::new(),
    };
    tab.shown.top.update(&format!("top{n}"), parts, page);
    let parts = match tab.find.is_open {
        true => finder(n, tab),
        false => Vec::new(),
    };
    tab.shown.over.update(&format!("over{n}"), parts, page);
    stage(n, tab, settings, page);
    let parts = foot(n, tab);
    tab.shown.foot.update(&format!("foot{n}"), parts, page);
}

/// What a window has of the tab that is shown
pub fn window(
    n: u64,
    window: &mut Window,
    tab: &Tab,
    settings: &Settings,
    recent: &[String],
    page: &mut Page,
) {
    title(window, tab, page);
    let parts = menus(n, tab, settings, recent);
    let place = format!("menu{}", tab.window);
    window.shown.menus.update_in("menu", &place, parts, page);
}

fn title(window: &mut Window, tab: &Tab, page: &mut Page) {
    let document = &tab.document;
    let name = &document.name;
    let title = match () {
        () if document.is_large() => tr!("{name} — Read-Only", name),
        () if document.is_changed() => tr!("{name} — Edited", name),
        () => name.clone(),
    };
    // Its icon is only there while the file is.
    let path = document.path.as_ref().filter(|_| !document.is_gone);
    let doing = path.map(|p| activity::document(p)).unwrap_or_default();
    window
        .shown
        .doing
        .show(&format!("w{}", tab.window), doing, page);
    let path = path.map_or(String::new(), |p| p.to_string_lossy().into_owned());
    let title = vec![val("title", title), val("path", path)];
    if title != window.shown.title {
        page.patch("app-window", &format!("w{}", tab.window), &title);
        window.shown.title = title;
    }
}

fn menus(n: u64, tab: &Tab, settings: &Settings, recent: &[String]) -> Vec<Part> {
    let document = &tab.document;
    let (is_rich, is_large) = (document.is_rich(), document.is_large());
    let is_plain = !is_rich && !is_large;
    let is_possible = |name: &str| match name {
        "save" | "save-as" | "duplicate" | "replace" | "convert" => !is_large,
        "share" => !document.content.text.is_empty(),
        "revert" => document.path.is_some() && !document.is_gone,
        "find-next" | "find-previous" => !tab.find.text.is_empty(),
        "fonts" | "writing" => !is_large,
        "wrap" | "mono" | "larger" | "smaller" | "usual" => is_plain,
        _ => true,
    };
    let is_checked = |name: &str| match name {
        "wrap" => Some(settings.wraps),
        "mono" => Some(settings.family == MONO),
        "in-tabs" => Some(settings.in_tabs),
        _ => None,
    };
    let menus = MENUS.iter().map(|(title, items)| {
        Part::new("menu-item", format!("title{n}-{title}"), |id, page| {
            page.put_with(
                "menu-item",
                id,
                &byo_kit::bar::title(byo_kit::here!(), title),
                |page| {
                    for (i, (name, label, keys)) in items.iter().enumerate() {
                        if *name == "-" {
                            let line = [val("type", "separator")];
                            page.put("menu-item", &format!("line{n}-{title}-{i}"), &line);
                            continue;
                        }
                        if *name == "recent" {
                            recents(n, tr_now!(label), recent, page);
                            continue;
                        }
                        let is_block = *name == "code-block" || BLOCKS.iter().any(|b| b.0 == *name);
                        let is_block = is_block && *name != "code";
                        let is_style = STYLES.contains(name) || is_block || *name == "link";
                        let label = match *name {
                            "convert" if is_rich => tr!("Make Plain Text"),
                            _ => tr_now!(label),
                        };
                        let mut props = vec![val("label", label)];
                        props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                        props.extend(byo_kit::bar::standard(title, name));
                        let can = is_possible(name)
                            && (is_rich || !is_style)
                            && (is_rich || *name != "toolbar");
                        flag_if(&mut props, "disabled", !can);
                        if let Some(is_on) = is_checked(name) {
                            props.push(val("type", "checkbox"));
                            flag_if(&mut props, "checked", is_on);
                        }
                        let id = format!("do{n}-{name}-m");
                        if *name != "writing" {
                            page.put("menu-item", &id, &props);
                            continue;
                        }
                        page.put_with("menu-item", &id, &props, |page| {
                            directions(n, document, page);
                        });
                    }
                },
            );
        })
    });
    menus.collect()
}

/// Where the lines of this document can go
fn directions(n: u64, document: &Document, page: &mut Page) {
    let own = document.writing.map_or("auto", Writing::name);
    for (name, label) in CHOICES {
        let mut props = vec![val("label", tr_now!(label)), val("type", "radio")];
        flag_if(&mut props, "checked", name == own);
        page.put("menu-item", &format!("do{n}-writing-{name}-m"), &props);
    }
}

/// Where its lines go: as someone wants it for this one, or for all plain ones, or as its letters need it. Otherwise, as the interface.
fn writing_of(document: &Document, settings: &Settings) -> &'static str {
    let all =
        Some(&*settings.writing).filter(|w| !document.is_rich() && !matches!(*w, "auto" | ""));
    let own = document.writing.or(all.map(Writing::named));
    let own = own.or_else(|| Writing::of_text(&document.content.text));
    own.map_or("", Writing::class)
}

fn recents(n: u64, label: &str, recent: &[String], page: &mut Page) {
    let mut props = vec![val("label", label)];
    flag_if(&mut props, "disabled", recent.is_empty());
    page.put_with("menu-item", &format!("recents{n}"), &props, |page| {
        for (i, path) in recent.iter().enumerate() {
            let name = doc::name_of(path.as_ref());
            // With the folder, if there are two of that name
            let others = recent.iter().filter(|r| doc::name_of(r.as_ref()) == name);
            let folder = path.rsplit('/').nth(1).unwrap_or_default();
            let label = match others.count() {
                0 | 1 => name,
                _ => format!("{name} — {folder}"),
            };
            page.put(
                "menu-item",
                &format!("do{n}-recent-{i}-m"),
                &[val("label", label)],
            );
        }
        if !recent.is_empty() {
            let line = [val("type", "separator")];
            page.put("menu-item", &format!("line{n}-recent"), &line);
            let forget = [val("label", tr!("Clear Menu"))];
            page.put("menu-item", &format!("do{n}-forget-m"), &forget);
        }
    });
}

fn label_of(block: Block) -> &'static str {
    let found = BLOCKS.iter().find(|(.., b)| *b == block);
    // Translators: The style of ordinary text, as opposed to headings
    tr_now!(found.map_or(tr_later!("Body"), |(_, label, _)| *label))
}

/// What the icons of the toolbar are, and what they do
const LETTERS: [(&str, &str, &str); 4] = [
    ("bold", "sf:bold fd:format-text-bold", tr_later!("Bold")),
    (
        "italic",
        "sf:italic fd:format-text-italic",
        tr_later!("Italic"),
    ),
    (
        "underline",
        "sf:underline fd:format-text-underline",
        tr_later!("Underline"),
    ),
    (
        "strike",
        "sf:strikethrough fd:format-text-strikethrough",
        tr_later!("Strikethrough"),
    ),
];
const LISTS: [(&str, &str, &str); 2] = [
    (
        "bullet",
        "sf:list.bullet fd:format-list-unordered",
        tr_later!("Bulleted List"),
    ),
    (
        "number",
        "sf:list.number fd:format-list-ordered",
        tr_later!("Numbered List"),
    ),
];

fn toolbar(n: u64, tab: &Tab) -> Part {
    let look = &tab.look;
    let is_on = |name: &str| {
        let style = STYLES.iter().position(|s| *s == name);
        style.is_some_and(|i| look.styles & (1 << i) != 0) || look.block.name() == name
    };
    let button = |page: &mut Page, name: &str, icon: &str, label: &str, more: &[Prop]| {
        let mut props = vec![val("icon", icon), val("label", label)];
        props.extend_from_slice(more);
        page.put("button", &format!("do{n}-{name}"), &props);
    };
    Part::new("toolbar", format!("bar{n}"), |id, page| {
        let props = [
            val("name", APP),
            val("window", format!("w{}", tab.window)),
            val("class", "w-full h-11 px-3 border-b border-line-faint"),
        ];
        page.put_with("toolbar", id, &props, |page| {
            let style = [
                val("name", "style"),
                val("label", label_of(look.block)),
                flag("always"),
                flag("opens-menu"),
            ];
            page.put("button", &format!("para{n}"), &style);
            for (group, label, buttons) in [
                ("letters", tr!("Text Style"), &LETTERS[..]),
                ("lists", tr!("Lists"), &LISTS[..]),
            ] {
                let props = [val("name", group), val("label", label), val("size", "sm")];
                page.put_with("button-group", &format!("{group}{n}"), &props, |page| {
                    for (name, icon, label) in buttons {
                        let mut more = Vec::new();
                        flag_if(&mut more, "selected", is_on(name));
                        button(page, name, icon, tr_now!(label), &more);
                    }
                });
            }
            let link = "sf:link fd:insert-link";
            button(page, "link", link, tr!("Add Link"), &[val("name", "link")]);
            let props = share::props(!tab.document.content.text.is_empty());
            page.put("button", &format!("do{n}-share"), &props);
            let space = [val("name", "space"), flag("flexible")];
            page.put("toolbar-space", &format!("space{n}"), &space);
            button(page, "find", LENS, tr!("Find"), &[val("name", "find")]);
            // For those who want them
            let more = [
                ("undo", "sf:arrow.uturn.backward fd:edit-undo", tr!("Undo")),
                ("redo", "sf:arrow.uturn.forward fd:edit-redo", tr!("Redo")),
                (
                    "save",
                    "sf:square.and.arrow.down fd:document-save",
                    tr!("Save"),
                ),
            ];
            for (name, icon, label) in more {
                button(
                    page,
                    name,
                    icon,
                    label,
                    &[val("name", name), flag("hidden")],
                );
            }
        });
    })
}

/// The menu of the button for the kind of paragraph
pub fn styles(n: u64, current: Block, seat: &str, page: &mut Page) {
    let props = [
        val("at", format!("para{n}")),
        val("seat", seat),
        val("min-width", "160"),
    ];
    page.put_with("popup", &format!("styles{n}"), &props, |page| {
        for (name, label, block) in BLOCKS {
            let name = if name == "code" { "code-block" } else { name };
            let mut props = vec![val("label", tr_now!(label)), val("type", "radio")];
            flag_if(&mut props, "checked", block == current);
            page.put("menu-item", &format!("do{n}-{name}-p"), &props);
        }
    });
}

fn finder(n: u64, tab: &Tab) -> Vec<Part> {
    let find = &tab.find;
    let field = |id: String, value: &str, hint: &str| -> (String, Vec<Prop>) {
        let props = vec![
            val("default-value", value),
            val("placeholder", hint),
            val("spelling", "off"),
            val("events", "input"),
            // On a phone, it has a line of its own.
            val(
                "class",
                "flex-1 min-w-0 max-w-[320px] phone:flex-none phone:w-full phone:max-w-none",
            ),
        ];
        (id, props)
    };
    let count = match (find.text.is_empty(), find.all.len(), find.at) {
        (true, ..) => String::new(),
        (_, 0, _) => tr!("Not found").into(),
        (_, all, Some(at)) => {
            tr!("{at, number} of {all, number}", at = at + 1, all)
        }
        // Translators: How often a text is in a document
        (_, all, None) => trn!("{count} found", "{count} found", all),
    };
    let button = |page: &mut Page, name: &str, icon: &str, label: &str| {
        let props = [
            val("label", label),
            val("icon", icon),
            val("variant", "bubble"),
            val("size", "sm"),
        ];
        page.put("button", &format!("do{n}-{name}"), &props);
    };
    let row = "w-full flex-row phone:flex-wrap items-center gap-2 px-3 py-1.5";
    let first = Part::new("view", format!("row{n}-find"), |id, page| {
        page.view(id, row, |page| {
            let (field_id, props) = field(format!("find{n}"), &find.first.0, tr!("Find"));
            page.put("text-field", &field_id, &props);
            let class = "text-xs text-fg-muted flex-1 min-w-0 truncate";
            page.text(&format!("found{n}"), &count, class);
            let case = [
                val("label", tr!("Match case")),
                val("checked", find.has_case.to_string()),
            ];
            page.put("checkbox", &format!("case{n}"), &case);
            button(
                page,
                "find-previous",
                "sf:chevron.up fd:go-up",
                tr!("Previous"),
            );
            button(page, "find-next", "sf:chevron.down fd:go-down", tr!("Next"));
            let done = [
                val("label", tr!("Done")),
                val("sign", "close"),
                val("variant", "bubble"),
                val("size", "sm"),
            ];
            page.put("button", &format!("do{n}-find-end"), &done);
        });
    });
    let mut all = vec![first];
    if find.is_replacing {
        all.push(Part::new("view", format!("row{n}-with"), |id, page| {
            page.view(id, row, |page| {
                let (field_id, props) =
                    field(format!("with{n}"), &find.first.1, tr!("Replace with"));
                page.put("text-field", &field_id, &props);
                for (name, label) in [
                    // Translators: Replaces the text that was found
                    ("replace-one", trc!("text", "Replace")),
                    ("replace-all", tr!("Replace All")),
                ] {
                    let mut props = vec![val("label", label), val("size", "sm")];
                    flag_if(&mut props, "disabled", find.all.is_empty());
                    page.put("button", &format!("do{n}-{name}"), &props);
                }
            });
        }));
    }
    all.push(Part::new("view", format!("row{n}-end"), |id, page| {
        page.view(id, "w-full h-px shrink-0 bg-line-faint", |_| ());
    }));
    all
}

/// The field, or the lines of what is too large for one
fn stage(n: u64, tab: &mut Tab, settings: &Settings, page: &mut Page) {
    let new = tab.stage(n);
    let place = format!("stage{n}");
    let is_new = tab.shown.stage.as_ref() != Some(&new);
    if is_new && let Some((kind, id)) = tab.shown.stage.take() {
        page.remove(kind, &id);
        tab.shown.lines.clear();
    }
    let document = &tab.document;
    match &document.kind {
        Kind::Large(starts) => {
            let count = starts.len().min(LISTED);
            if is_new {
                let props = [
                    val("count", count.to_string()),
                    val("item-height", LINE_HEIGHT.to_string()),
                    val("class", "w-full flex-1 min-h-0"),
                ];
                page.patch_with("view", &place, |page| page.put(new.0, &new.1, &props));
            }
            let (from, to) = (tab.range.0, tab.range.1.min(count));
            let digits = starts.len().to_string().len();
            let lines = (from..to).map(|i| {
                let end = starts
                    .get(i + 1)
                    .map_or(document.content.text.len(), |e| e - 1);
                let line = &document.content.text[starts[i]..end];
                line_part(n, tab.round, i, digits, line)
            });
            let lines = lines.collect();
            tab.shown.lines.update_in(new.0, &new.1, lines, page);
        }
        kind => {
            let is_rich = matches!(kind, Kind::Rich(_));
            // What a document has itself counts more.
            let family = match kind {
                Kind::Rich(base) => &base.font,
                _ => &settings.family,
            };
            let mono = if family == MONO { "font-mono" } else { "" };
            let wraps = is_rich || settings.wraps;
            let is_prose = is_rich || is_prose(document);
            let class = match is_rich {
                true => mono.to_owned(),
                false => format!("{mono} text-[{}px]", settings.size),
            };
            let look = vec![
                val("wrap", if wraps { "on" } else { "off" }),
                val("spelling", if is_prose { "on" } else { "off" }),
                val("text-class", class),
                val("font-family", family_of(family)),
                val("class", writing_of(document, settings)),
            ];
            if is_new {
                let mut props = vec![
                    val("value", &*document.content.text),
                    val("variant", "plain"),
                    val("events", "input,format,selection"),
                    flag("multiline"),
                    flag("tabs"),
                ];
                if is_rich {
                    props.push(flag("rich"));
                    props.push(val("spans", &*document.content.spans));
                    props.push(val("paragraphs", &*document.content.paragraphs));
                }
                props.extend(look.iter().cloned());
                page.patch_with("view", &place, |page| page.put(new.0, &new.1, &props));
            } else if look != tab.shown.look {
                page.patch(new.0, &new.1, &look);
            }
            tab.shown.look = look;
        }
    }
    tab.shown.stage = Some(new);
}

/// For `font-family`. It is empty for the fonts of the system, and for a name that would mean something else there.
fn family_of(name: &str) -> String {
    let is_usable = name != MONO && !name.is_empty();
    match is_usable && !name.contains([',', '"', '\'', '$', '\\']) {
        true => format!("\"{name}\""),
        false => String::new(),
    }
}

/// The panel to choose the font of a text. In rich text, that is the one of all that has no other one.
pub fn fonts(n: u64, tab: &Tab, settings: &Settings, page: &mut Page) {
    let (family, title, parts) = match &tab.document.kind {
        Kind::Rich(base) => (&base.font, tr!("Document Font"), "search preview"),
        _ => (
            &settings.family,
            tr!("Plain Text Font"),
            "search size preview",
        ),
    };
    let props = [
        val("title", title),
        val("parent", format!("w{}", tab.window)),
        val("parts", parts),
        val("family", &**family),
        val("size", settings.size.to_string()),
    ];
    page.put("font-dialog", &format!("fonts{n}"), &props);
}

/// Whether it is for people rather than for programs, and words can be wrong
fn is_prose(document: &Document) -> bool {
    match document.name.rsplit_once('.') {
        Some((_, end)) => ["txt", "md", "markdown", "rtf"].contains(&&*end.to_lowercase()),
        None => document.path.is_none(),
    }
}

fn line_part(n: u64, round: u64, index: usize, digits: usize, line: &str) -> Part {
    let line: String = line.chars().take(WIDEST).collect();
    // Text has neither tabs nor several spaces.
    let line = line.replace('\t', "\u{2003}").replace(' ', "\u{a0}");
    Part::new(
        "list-item",
        format!("row{n}-{round}-{index}"),
        |id, page| {
            let class = "w-full h-full flex-row items-center gap-4 px-4 overflow-clip";
            let props = [val("index", index.to_string()), val("class", class)];
            page.put_with("list-item", id, &props, |page| {
                let number = format!("{:\u{a0}>digits$}", index + 1);
                let class =
                    "font-mono text-xs text-fg-faint whitespace-nowrap shrink-0 select-none";
                page.text(&format!("{id}-n"), &number, class);
                let class = "font-mono text-sm text-fg whitespace-nowrap shrink-0";
                page.text(&format!("{id}-t"), &line, class);
            });
        },
    )
}

fn foot(n: u64, tab: &Tab) -> Vec<Part> {
    let document = &tab.document;
    let (line, column) = tab.place;
    let (from, to) = tab.selection;
    let place = match &document.kind {
        Kind::Large(starts) if starts.len() > LISTED => {
            tr!(
                "This file is too large to edit. Only the first {count, number} lines are shown.",
                count = LISTED
            )
        }
        Kind::Large(_) => tr!("This file is too large to edit.").to_owned(),
        _ => tr!("Line {line, number}, column {column, number}", line, column),
    };
    let mut notes = Vec::new();
    match to > from && !document.is_large() {
        true => {
            let counts = text::counts(text::slice(&document.content.text, from, to));
            notes.push(tr!(
                "{words, plural, one {# word} other {# words}} and {characters, plural, one {# character} other {# characters}} selected",
                words = counts.words,
                characters = counts.characters
            ));
        }
        false => {
            let counts = tab.counts;
            notes.push(trn!("{count} line", "{count} lines", counts.lines));
            notes.push(trn!("{count} word", "{count} words", counts.words));
            notes.push(trn!(
                "{count} character",
                "{count} characters",
                counts.characters
            ));
        }
    }
    if let Kind::Plain(format) = &document.kind {
        notes.push(format.encoding.name().to_owned());
        notes.push(format.line_end.name().to_owned());
    }
    if document.is_gone {
        notes.push(tr!("The file no longer exists").into());
    }
    let class = "text-xs text-fg-muted truncate";
    vec![
        Part::new("view", format!("place{n}-field"), |id, page| {
            let field = "shrink-0 max-w-full flex-row items-center skin-status-field";
            page.view(id, field, |page| {
                page.text(&format!("place{n}"), &place, &format!("{class} min-w-0"));
            });
        }),
        Part::new("view", format!("notes{n}-field"), |id, page| {
            let field = "flex-1 min-w-0 flex-row items-center skin-status-field";
            page.view(id, field, |page| {
                let class = format!("{class} flex-1 min-w-0 text-end");
                page.text(&format!("notes{n}"), &notes.join("  ·  "), &class);
            });
        }),
    ]
}

// -- asking ---------------------------------------------------------------------------------------

fn buttons(ask: &Ask, alert: Alert) -> Alert {
    match ask {
        Ask::Unsaved => alert
            .danger("discard", tr!("Don’t Save"))
            .button("save", tr!("Save"))
            .cancel(),
        Ask::Changed(_) => alert
            .button("keep", tr!("Keep My Version"))
            .button("load", tr!("Load New Version")),
        Ask::Conflict => alert
            .danger("yes", tr!("Replace"))
            .button("load", tr!("Load New Version"))
            .cancel()
            // Both of the others lose something.
            .with("default", "cancel"),
        Ask::Loses => alert
            .button("other", tr!("Save As…"))
            .button("yes", tr!("Save Anyway"))
            .cancel(),
        Ask::Encoding(_) => alert.button("yes", tr!("Save as UTF-8")).cancel(),
        Ask::Plain => alert.button("yes", tr!("Convert")).cancel(),
        Ask::Revert => alert.danger("load", tr!("Revert")).cancel(),
        Ask::Link => alert
            .button("yes", tr!("Set Link"))
            .button("remove", tr!("Remove Link"))
            .cancel(),
        // Translators: The button that goes to the line that was entered
        Ask::Line => alert.button("yes", tr!("Go")).cancel(),
        Ask::Error(..) => alert,
    }
}

/// The title and the rest
fn question(tab: &Tab, ask: &Ask) -> (String, String) {
    let document = &tab.document;
    let name = &document.name;
    let text = |title: &str, note: &str| (title.to_owned(), note.to_owned());
    match ask {
        Ask::Unsaved => (
            tr!("Save changes to “{name}”?", name),
            tr!("Your changes will be lost if you don’t save them.").into(),
        ),
        Ask::Changed(_) => (
            tr!("“{name}” was changed by another app", name),
            match document.is_changed() {
                true => tr!("If you load the new version, your changes will be lost."),
                false => tr!("You can load the new version or keep yours."),
            }
            .into(),
        ),
        Ask::Conflict => (
            tr!("“{name}” was changed by another app", name),
            tr!("The file has changed since you opened it. Do you want to replace it with your version?")
                .into(),
        ),
        Ask::Loses => (
            tr!("“{name}” contains content that can’t be saved", name),
            {
                let all: Vec<_> = document.loses.iter().map(|l| tr_now!(l)).collect();
                // Translators: {things} is a list such as “tables and page breaks”
                tr!(
                    "Text Editor can’t save: {things}. To keep the original, save this as another file.",
                    things = formats::list(&all)
                )
            },
        ),
        Ask::Encoding(c) => {
            let encoding = match &document.kind {
                Kind::Plain(format) => format.encoding.name(),
                _ => "",
            };
            (
                tr!("“{c}” can’t be saved in this file", c),
                tr!("The file uses {encoding}, which doesn’t include this character. UTF-8 supports all characters.", encoding),
            )
        }
        Ask::Plain => text(
            tr!("Convert to plain text?"),
            tr!("Styles, links, lists, and the undo history will be lost."),
        ),
        Ask::Revert => (
            tr!("Revert “{name}” to the saved version?", name),
            tr!("Changes you made since you last saved will be lost.").into(),
        ),
        // Translators: A web address. The noun
        Ask::Link => text(tr!("Link"), tr!("Enter a web or email address.")),
        Ask::Line => {
            let count = tab.counts.lines;
            text(tr!("Go to line"), &tr!("Enter a line number from 1 to {count, number}.", count))
        }
        Ask::Error(title, why) => text(title, why),
    }
}

pub fn ask(n: u64, tab: &Tab, ask: &Ask, page: &mut Page) {
    let (title, note) = question(tab, ask);
    let alert = Alert::new(&title)
        .text(&note)
        .with("app-id", APP)
        .parent(&format!("w{}", tab.window));
    let alert = match ask {
        Ask::Link => alert.field(&tab.look.link, "https://"),
        Ask::Line => alert.field(&tab.place.0.to_string(), "1"),
        _ => alert,
    };
    buttons(ask, alert).put(&format!("ask{n}-{}", tab.asked), page);
}

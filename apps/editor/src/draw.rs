//! What a window looks like.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};

use crate::doc::{self, Kind, LISTED};
use crate::styles::{BLOCKS, Block, STYLES};
use crate::{APP, Ask, MENUS, Settings, Window, text};

const LENS: &str = "sf:magnifyingglass fd:edit-find";

/// How high a line is in what is too large for a field
const LINE_HEIGHT: usize = 20;

/// More of a line can't be seen anyway, however wide the window is.
const WIDEST: usize = 1000;

/// The parts of a window that stay
pub fn frame(n: u64, page: &mut Page) {
    let window = [
        val("title", ""),
        val("app-id", APP),
        val("width", "720"),
        val("height", "560"),
        val("min-width", "340"),
        val("min-height", "220"),
    ];
    page.put_with("app-window", &format!("w{n}"), &window, |page| {
        let class = "w-full h-full flex-col bg-surface rounded-b-concentric overflow-clip";
        // Files that are dropped on the text would be inserted by it otherwise.
        let body = [
            val("class", class),
            val("events", "keydown, dragover capture"),
        ];
        page.put_with("view", &format!("body{n}"), &body, |page| {
            page.view(&format!("top{n}"), "w-full shrink-0 flex-col", |_| ());
            // The text keeps the focus while someone types here, and with it what is selected.
            let over = [
                val("class", "w-full shrink-0 flex-col"),
                val("events", "keydown"),
                flag("focus-over"),
            ];
            page.put_with("view", &format!("over{n}"), &over, |_| ());
            let class = "w-full flex-1 min-h-0 flex-col bg-field";
            page.view(&format!("stage{n}"), class, |_| ());
            let class =
                "w-full h-7 px-4 gap-4 shrink-0 flex-row items-center border-t border-line-faint";
            page.view(&format!("foot{n}"), class, |_| ());
        });
    });
    let bar = [val("window", format!("w{n}"))];
    page.put_with("menu", &format!("menu{n}"), &bar, |_| ());
}

pub fn window(n: u64, window: &mut Window, settings: Settings, recent: &[String], page: &mut Page) {
    title(n, window, page);
    let parts = menus(n, window, settings, recent);
    let place = format!("menu{n}");
    window.shown.menus.update_in("menu", &place, parts, page);
    let parts = match window.document.is_rich() {
        true => vec![toolbar(n, window)],
        false => Vec::new(),
    };
    window.shown.top.update(&format!("top{n}"), parts, page);
    let parts = match window.find.is_open {
        true => finder(n, window),
        false => Vec::new(),
    };
    window.shown.over.update(&format!("over{n}"), parts, page);
    stage(n, window, settings, page);
    let parts = foot(n, window);
    window.shown.foot.update(&format!("foot{n}"), parts, page);
}

fn title(n: u64, window: &mut Window, page: &mut Page) {
    let document = &window.document;
    let note = match () {
        () if document.is_large() => " — Read only",
        () if document.is_changed() => " — Edited",
        () => "",
    };
    // Its icon is only there while the file is.
    let path = document.path.as_ref().filter(|_| !document.is_gone);
    let path = path.map_or(String::new(), |p| p.to_string_lossy().into_owned());
    let title = vec![
        val("title", format!("{}{note}", document.name)),
        val("path", path),
    ];
    if title != window.shown.title {
        page.patch("app-window", &format!("w{n}"), &title);
        window.shown.title = title;
    }
}

fn menus(n: u64, window: &Window, settings: Settings, recent: &[String]) -> Vec<Part> {
    let document = &window.document;
    let (is_rich, is_large) = (document.is_rich(), document.is_large());
    let is_plain = !is_rich && !is_large;
    let is_possible = |name: &str| match name {
        "save" | "save-as" | "duplicate" | "replace" | "convert" => !is_large,
        "share" => !document.content.text.is_empty(),
        "revert" => document.path.is_some() && !document.is_gone,
        "find-next" | "find-previous" => !window.find.text.is_empty(),
        "wrap" | "mono" | "larger" | "smaller" | "usual" => is_plain,
        _ => true,
    };
    let is_checked = |name: &str| match name {
        "wrap" => Some(settings.wraps),
        "mono" => Some(settings.is_mono),
        _ => None,
    };
    let menus = MENUS.iter().map(|(title, items)| {
        Part::new("menu-item", format!("title{n}-{title}"), |id, page| {
            page.put_with("menu-item", id, &byo_kit::bar::title(title), |page| {
                for (i, (name, label, keys)) in items.iter().enumerate() {
                    if *name == "-" {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("line{n}-{title}-{i}"), &line);
                        continue;
                    }
                    if *name == "recent" {
                        recents(n, label, recent, page);
                        continue;
                    }
                    let is_block = *name == "code-block" || BLOCKS.iter().any(|b| b.0 == *name);
                    let is_block = is_block && *name != "code";
                    let is_style = STYLES.contains(name) || is_block || *name == "link";
                    let label = match *name {
                        "convert" if is_rich => "Make plain text",
                        _ => *label,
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
                    page.put("menu-item", &format!("do{n}-{name}-m"), &props);
                }
            });
        })
    });
    menus.collect()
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
            let forget = [val("label", "Clear this list")];
            page.put("menu-item", &format!("do{n}-forget-m"), &forget);
        }
    });
}

fn label_of(block: Block) -> &'static str {
    let found = BLOCKS.iter().find(|(.., b)| *b == block);
    found.map_or("Body", |(_, label, _)| *label)
}

/// What the icons of the toolbar are, and what they do
const LETTERS: [(&str, &str, &str); 4] = [
    ("bold", "sf:bold fd:format-text-bold", "Bold"),
    ("italic", "sf:italic fd:format-text-italic", "Italic"),
    (
        "underline",
        "sf:underline fd:format-text-underline",
        "Underline",
    ),
    (
        "strike",
        "sf:strikethrough fd:format-text-strikethrough",
        "Strikethrough",
    ),
];
const LISTS: [(&str, &str, &str); 2] = [
    (
        "bullet",
        "sf:list.bullet fd:format-list-unordered",
        "Bulleted list",
    ),
    (
        "number",
        "sf:list.number fd:format-list-ordered",
        "Numbered list",
    ),
];

fn toolbar(n: u64, window: &Window) -> Part {
    let look = &window.look;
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
            val("window", format!("w{n}")),
            val("class", "w-full h-11 px-3 border-b border-line-faint"),
        ];
        page.put_with("toolbar", id, &props, |page| {
            let style = [
                val("name", "style"),
                val("label", label_of(look.block)),
                flag("always"),
            ];
            page.put("button", &format!("para{n}"), &style);
            for (group, label, buttons) in [
                ("letters", "Letters", &LETTERS[..]),
                ("lists", "Lists", &LISTS[..]),
            ] {
                let props = [val("name", group), val("label", label), val("size", "sm")];
                page.put_with("button-group", &format!("{group}{n}"), &props, |page| {
                    for (name, icon, label) in buttons {
                        let mut more = Vec::new();
                        flag_if(&mut more, "selected", is_on(name));
                        button(page, name, icon, label, &more);
                    }
                });
            }
            let link = "sf:link fd:insert-link";
            button(page, "link", link, "Link", &[val("name", "link")]);
            let space = [val("name", "space"), flag("flexible")];
            page.put("toolbar-space", &format!("space{n}"), &space);
            button(page, "find", LENS, "Find", &[val("name", "find")]);
            // For those who want them
            let more = [
                ("undo", "sf:arrow.uturn.backward fd:edit-undo", "Undo"),
                ("redo", "sf:arrow.uturn.forward fd:edit-redo", "Redo"),
                ("save", "sf:square.and.arrow.down fd:document-save", "Save"),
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
            let mut props = vec![val("label", label), val("type", "radio")];
            flag_if(&mut props, "checked", block == current);
            page.put("menu-item", &format!("do{n}-{name}-p"), &props);
        }
    });
}

fn finder(n: u64, window: &Window) -> Vec<Part> {
    let find = &window.find;
    let field = |id: String, value: &str, hint: &str| -> (String, Vec<Prop>) {
        let props = vec![
            val("default-value", value),
            val("placeholder", hint),
            val("spelling", "off"),
            val("events", "input"),
            val("class", "flex-1 min-w-0 max-w-[320px]"),
        ];
        (id, props)
    };
    let count = match (find.text.is_empty(), find.all.len(), find.at) {
        (true, ..) => String::new(),
        (_, 0, _) => "Not found".into(),
        (_, all, Some(at)) => format!("{} of {all}", at + 1),
        (_, all, None) => format!("{all} found"),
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
    let row = "w-full flex-row items-center gap-2 px-3 py-1.5";
    let first = Part::new("view", format!("row{n}-find"), |id, page| {
        page.view(id, row, |page| {
            let (field_id, props) = field(format!("find{n}"), &find.first.0, "Find");
            page.put("text-field", &field_id, &props);
            let class = "text-xs text-fg-muted flex-1 min-w-0 truncate";
            page.text(&format!("found{n}"), &count, class);
            let case = [
                val("label", "Match case"),
                val("checked", find.has_case.to_string()),
            ];
            page.put("checkbox", &format!("case{n}"), &case);
            button(page, "find-previous", "sf:chevron.up fd:go-up", "Previous");
            button(page, "find-next", "sf:chevron.down fd:go-down", "Next");
            button(page, "find-end", "sf:xmark fd:window-close", "Done");
        });
    });
    let mut all = vec![first];
    if find.is_replacing {
        all.push(Part::new("view", format!("row{n}-with"), |id, page| {
            page.view(id, row, |page| {
                let (field_id, props) = field(format!("with{n}"), &find.first.1, "Replace with");
                page.put("text-field", &field_id, &props);
                for (name, label) in [("replace-one", "Replace"), ("replace-all", "Replace all")] {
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
fn stage(n: u64, window: &mut Window, settings: Settings, page: &mut Page) {
    let new = window.stage(n);
    let place = format!("stage{n}");
    let is_new = window.shown.stage.as_ref() != Some(&new);
    if is_new && let Some((kind, id)) = window.shown.stage.take() {
        page.remove(kind, &id);
        window.shown.lines.clear();
    }
    let document = &window.document;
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
            let (from, to) = (window.range.0, window.range.1.min(count));
            let digits = starts.len().to_string().len();
            let lines = (from..to).map(|i| {
                let end = starts
                    .get(i + 1)
                    .map_or(document.content.text.len(), |e| e - 1);
                let line = &document.content.text[starts[i]..end];
                line_part(n, window.round, i, digits, line)
            });
            let lines = lines.collect();
            window.shown.lines.update_in(new.0, &new.1, lines, page);
        }
        kind => {
            let is_rich = matches!(kind, Kind::Rich(_));
            let family = if settings.is_mono { "font-mono" } else { "" };
            let wraps = is_rich || settings.wraps;
            let is_prose = is_rich || is_prose(&document.name);
            let class = match is_rich {
                true => String::new(),
                false => format!("{family} text-[{}px]", settings.size),
            };
            let look = vec![
                val("wrap", if wraps { "on" } else { "off" }),
                val("spelling", if is_prose { "on" } else { "off" }),
                val("text-class", class),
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
            } else if look != window.shown.look {
                page.patch(new.0, &new.1, &look);
            }
            window.shown.look = look;
        }
    }
    window.shown.stage = Some(new);
}

/// Whether it is for people rather than for programs, and words can be wrong
fn is_prose(name: &str) -> bool {
    match name.rsplit_once('.') {
        Some((_, end)) => ["txt", "md", "markdown", "rtf"].contains(&&*end.to_lowercase()),
        None => name.starts_with("Untitled"),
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

/// `1 word`, `2 words`
fn many(count: usize, what: &str) -> String {
    match count {
        1 => format!("1 {what}"),
        _ => format!("{count} {what}s"),
    }
}

fn foot(n: u64, window: &Window) -> Vec<Part> {
    let document = &window.document;
    let (line, column) = window.place;
    let (from, to) = window.selection;
    let place = match &document.kind {
        Kind::Large(starts) if starts.len() > LISTED => format!(
            "This file is too large to be changed here, and only its first {LISTED} lines are shown."
        ),
        Kind::Large(_) => "This file is too large to be changed here, only to be read.".to_owned(),
        _ => format!("Line {line}, column {column}"),
    };
    let mut notes = Vec::new();
    match to > from && !document.is_large() {
        true => {
            let counts = text::counts(text::slice(&document.content.text, from, to));
            let characters = many(counts.characters, "character");
            notes.push(format!(
                "{} and {characters} selected",
                many(counts.words, "word")
            ));
        }
        false => {
            let counts = window.counts;
            notes.push(many(counts.lines, "line"));
            notes.push(many(counts.words, "word"));
            notes.push(many(counts.characters, "character"));
        }
    }
    if let Kind::Plain(format) = &document.kind {
        notes.push(format.encoding.name().to_owned());
        notes.push(format.line_end.name().to_owned());
    }
    if document.is_gone {
        notes.push("The file was removed".into());
    }
    let class = "text-xs text-fg-muted truncate";
    vec![
        Part::new("text", format!("place{n}"), |id, page| {
            page.text(id, &place, &format!("{class} shrink-0 max-w-full"));
        }),
        Part::new("text", format!("notes{n}"), |id, page| {
            let class = format!("{class} flex-1 min-w-0 text-right");
            page.text(id, &notes.join("  ·  "), &class);
        }),
    ]
}

// -- asking ---------------------------------------------------------------------------------------

/// The name, label and variant of a button. The last one is what Enter does.
type Answer = (&'static str, &'static str, &'static str);

const CANCEL: Answer = ("cancel", "Cancel", "default");

pub fn answers(ask: &Ask) -> Vec<Answer> {
    match ask {
        Ask::Unsaved => vec![
            ("discard", "Don’t save", "danger"),
            CANCEL,
            ("save", "Save", "primary"),
        ],
        Ask::Changed(_) => vec![
            ("load", "Load the new one", "default"),
            ("keep", "Keep what is here", "primary"),
        ],
        Ask::Conflict => vec![
            ("yes", "Replace it", "danger"),
            ("load", "Load the new one", "default"),
            CANCEL,
        ],
        Ask::Loses => vec![
            ("yes", "Save anyway", "default"),
            CANCEL,
            ("other", "Save as…", "primary"),
        ],
        Ask::Encoding(_) => vec![CANCEL, ("yes", "Save as UTF-8", "primary")],
        Ask::Plain => vec![CANCEL, ("yes", "Make plain text", "primary")],
        Ask::Revert => vec![("load", "Load the file", "danger"), CANCEL],
        Ask::Link => vec![
            ("remove", "No link", "default"),
            CANCEL,
            ("yes", "Use it", "primary"),
        ],
        Ask::Line => vec![CANCEL, ("yes", "Go there", "primary")],
        Ask::Error(..) => vec![("ok", "OK", "primary")],
    }
}

/// The title and the rest
fn question(window: &Window, ask: &Ask) -> (String, String) {
    let document = &window.document;
    let name = &document.name;
    let text = |title: &str, note: &str| (title.to_owned(), note.to_owned());
    match ask {
        Ask::Unsaved => (
            format!("Save the changes to “{name}”?"),
            "They are lost otherwise.".into(),
        ),
        Ask::Changed(_) => (
            format!("“{name}” is another one now"),
            match document.is_changed() {
                true => "Another program has changed the file. What you have changed here is lost if you load it.",
                false => "Another program has changed the file.",
            }
            .into(),
        ),
        Ask::Conflict => (
            format!("“{name}” is another one now"),
            "Another program has changed the file since it was opened here. Do you want to replace that?"
                .into(),
        ),
        Ask::Loses => (
            format!("“{name}” has more than can be saved"),
            format!(
                "This app can’t save: {}. Save it as another file to keep the original.",
                document.loses.join(", ")
            ),
        ),
        Ask::Encoding(c) => {
            let encoding = match &document.kind {
                Kind::Plain(format) => format.encoding.name(),
                _ => "",
            };
            (
                format!("“{c}” can’t be saved in this file"),
                format!("It is written in {encoding}, which has only some characters. UTF-8 has all of them."),
            )
        }
        Ask::Plain => text(
            "Make plain text?",
            "Styles, links and lists are lost, and what you have undone or could undo.",
        ),
        Ask::Revert => (
            format!("Load “{name}” again?"),
            "What you have changed since it was saved is lost.".into(),
        ),
        Ask::Link => text("Link", "Where does it lead to?"),
        Ask::Line => {
            let count = window.counts.lines;
            text("Go to line", &format!("There are {count}."))
        }
        Ask::Error(title, why) => text(title, why),
    }
}

pub fn ask(n: u64, window: &Window, ask: &Ask, page: &mut Page) {
    let number = window.asked;
    let (title, note) = question(window, ask);
    let hint = match ask {
        Ask::Link => Some("https://"),
        Ask::Line => Some("1"),
        _ => None,
    };
    // About as many letters fit into a line.
    let lines = |text: &str, most: usize| text.chars().count().div_ceil(most).max(1);
    let height = 32 + 24 * lines(&title, 42) + 8 + 20 * lines(&note, 50) + 16 + 24;
    let height = height + if hint.is_some() { 42 } else { 0 };
    let props = [
        val("title", &*title),
        val("app-id", APP),
        val("parent", format!("w{n}")),
        val("width", "400"),
        val("height", height.to_string()),
        flag("fixed"),
        flag("modal"),
        flag("sheet"),
    ];
    page.put_with("app-window", &format!("ask{n}-{number}"), &props, |page| {
        let body = [
            val(
                "class",
                "w-full h-full flex-col gap-2 p-4 bg-surface rounded-concentric overflow-clip",
            ),
            val("events", "keydown"),
            flag("focusable"),
            // The text still knows what is selected then.
            flag("focus-over"),
        ];
        page.put_with("view", &format!("askbody{n}-{number}"), &body, |page| {
            let class = "text-base font-semibold text-fg w-full";
            page.text(&format!("asktitle{n}"), &title, class);
            page.text(
                &format!("asknote{n}"),
                &note,
                "text-sm text-fg-muted w-full",
            );
            if let Some(hint) = hint {
                let props = [
                    val("default-value", &*window.typed),
                    val("placeholder", hint),
                    val("spelling", "off"),
                    val("events", "input"),
                    val("class", "w-full"),
                ];
                page.put("text-field", &format!("typed{n}-{number}"), &props);
            }
            page.view(&format!("askspace{n}"), "flex-1", |_| ());
            let class = "w-full shrink-0 flex-row justify-end gap-2";
            page.view(&format!("askrow{n}"), class, |page| {
                for (answer, label, variant) in answers(ask) {
                    let props = [val("label", label), val("variant", variant)];
                    page.put("button", &format!("answer{n}-{number}-{answer}"), &props);
                }
            });
        });
    });
}

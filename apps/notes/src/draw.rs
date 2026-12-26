//! What the window looks like.

use std::collections::HashMap;

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if, shorten};
use byo_kit::props::get;

use super::{APP, Format, Notes, Open, Place, Row, Step};
use crate::store::Note;
use crate::{names, words};

/// A `navigation-view` has only one of its two parts below that.
pub const NARROW: f64 = 672.0;

/// There is space for folders, notes and text from here on.
pub const WIDE: f64 = 900.0;

/// What a note can be for others that it is dragged to
pub const TYPES: [&str; 2] = ["text/markdown", "text/plain;charset=utf-8"];

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 5] = [
    (
        "File",
        &[
            ("new", "New note", "Ctrl+N"),
            ("folder", "New folder", "Ctrl+Shift+N"),
            LINE,
            ("import", "Import…", "Ctrl+O"),
            ("export-md", "Export as Markdown…", ""),
            ("export-txt", "Export as text…", ""),
            ("share", "Share…", ""),
            LINE,
            ("settings", "Settings…", "Ctrl+,"),
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "Edit",
        &[
            ("undo", "Undo deleting", "Ctrl+Z"),
            LINE,
            ("find", "Search", "Ctrl+F"),
        ],
    ),
    (
        "Format",
        &[
            ("title", "Title", "Ctrl+Alt+1"),
            ("heading", "Heading", "Ctrl+Alt+2"),
            ("subheading", "Subheading", "Ctrl+Alt+3"),
            ("body", "Body", "Ctrl+Alt+0"),
            ("quote", "Quote", "Ctrl+Shift+9"),
            ("block", "Code block", ""),
            LINE,
            ("bullets", "Bulleted list", "Ctrl+Shift+8"),
            ("numbers", "Numbered list", "Ctrl+Shift+7"),
            LINE,
            ("bold", "Bold", "Ctrl+B"),
            ("italic", "Italic", "Ctrl+I"),
            ("underline", "Underline", "Ctrl+U"),
            ("strike", "Strikethrough", "Ctrl+Shift+X"),
            ("code", "Code", "Ctrl+E"),
            LINE,
            ("link", "Link…", "Ctrl+K"),
        ],
    ),
    (
        "Note",
        &[
            ("pin", "Pinned", "Ctrl+Alt+P"),
            ("duplicate", "Duplicate", "Ctrl+D"),
            ("move", "Move to", ""),
            LINE,
            ("delete", "Delete", "Ctrl+Backspace"),
            ("restore", "Put back", ""),
        ],
    ),
    (
        "View",
        &[
            ("sort-changed", "Last changed first", ""),
            ("sort-title", "By title", ""),
            LINE,
            ("toolbar", "Customize toolbar…", ""),
            ("full", "Full screen", "Ctrl+Shift+F"),
        ],
    ),
];

/// What the right button shows for a note
const FOR_NOTE: [Item; 8] = [
    ("pin", "Pinned", ""),
    ("duplicate", "Duplicate", ""),
    ("move", "Move to", ""),
    ("export-md", "Export as Markdown…", ""),
    ("export-txt", "Export as text…", ""),
    ("share", "Share…", ""),
    LINE,
    ("delete", "Delete", ""),
];

const FOR_DELETED: [Item; 3] = [
    ("restore", "Put back", ""),
    LINE,
    ("delete", "Delete for good…", ""),
];

/// What the window got last, so that only what is different is sent
#[derive(Default)]
pub struct Drawn {
    props: HashMap<&'static str, Vec<Prop>>,
    bar: Parts,
    head: Parts,
    folders: Parts,
    notes: Parts,
    paper: Parts,
    titles: Parts,
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Notes"),
        val("app-id", APP),
        val("width", "1040"),
        val("height", "680"),
        val("min-width", "380"),
        val("min-height", "360"),
        val("decorations", "overlay"),
        val("bar-height", "52"),
    ];
    // It can't have the focus itself, or a press on the toolbar would take that from the text.
    let body = [
        val(
            "class",
            "w-full h-full flex-col bg-surface rounded-concentric overflow-clip",
        ),
        val("events", "keydown,resize"),
    ];
    let rest = [
        val("class", "w-full flex-1 min-h-0 flex-col"),
        // The toolbar is below the buttons of the window already.
        val("safe-area", "0 inherit inherit"),
        val("safe-corners", "0 0 inherit inherit"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let class =
                "w-full h-safe-top-or-13 px-safe-top-or-3 shrink-0 border-b border-line-faint";
            let bar = [val("name", APP), val("window", "w"), val("class", class)];
            page.put("toolbar", "bar-top", &bar);
            page.put_with("view", "rest", &rest, |page| {
                page.put_with("navigation-view", "nav", &navigation(None), |page| {
                    page.slot("sidebar", sidebar);
                    page.view("paper", "relative w-full h-full flex-col", |_| ());
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

/// The two lists
fn sidebar(page: &mut Page) {
    page.view("side", "w-full h-full flex-row", |page| {
        let folders = [
            val("class", folders_class(None)),
            val("events", "dragover,pointerdown"),
        ];
        page.put_with("view", "folders-box", &folders, |page| {
            let list = [
                val("count", "0"),
                val("item-height", "32"),
                val("class", "w-full flex-1 min-h-0"),
            ];
            page.put("list-view", "folders", &list);
        });
        let notes = [
            val("class", notes_class(None)),
            val("events", "pointerdown"),
        ];
        page.put_with("view", "notes-box", &notes, |page| {
            let class = "w-full h-11 px-3 shrink-0 flex-row items-center gap-2";
            page.view("head", class, |_| ());
            let list = [
                val("count", "0"),
                val("item-height", "56"),
                val("class", "w-full flex-1 min-h-0"),
                flag("draggable"),
            ];
            page.put("list-view", "notes", &list);
        });
    });
}

fn navigation(notes: Option<&Notes>) -> [Prop; 4] {
    let shows_note = notes.is_some_and(|n| n.step == Step::Note);
    let is_stepping = notes.is_some_and(Notes::is_stepping);
    [
        val("title", "Notes"),
        val("class", "w-full h-full"),
        val("showing", if shows_note { "content" } else { "sidebar" }),
        val("sidebar-width", if is_stepping { "280" } else { "480" }),
    ]
}

fn folders_class(notes: Option<&Notes>) -> &'static str {
    match notes.filter(|n| n.is_stepping()) {
        None => {
            "w-[200px] h-full shrink-0 flex-col pt-2 bg-raised rounded-b-concentric border-r border-line-faint"
        }
        Some(notes) if notes.step == Step::Folders => {
            "w-full h-full flex-col pt-2 bg-raised rounded-b-concentric"
        }
        Some(_) => "hidden",
    }
}

fn notes_class(notes: Option<&Notes>) -> &'static str {
    let is_away = notes.is_some_and(|n| n.is_stepping() && n.step == Step::Folders);
    match is_away {
        true => "hidden",
        false => "flex-1 min-w-0 h-full flex-col",
    }
}

impl Drawn {
    pub fn update(&mut self, notes: &Notes, page: &mut Page) {
        self.patch("navigation-view", "nav", &navigation(Some(notes)), page);
        let class = [val("class", folders_class(Some(notes)))];
        self.patch("view", "folders-box", &class, page);
        let class = [val("class", notes_class(Some(notes)))];
        self.patch("view", "notes-box", &class, page);

        self.bar
            .update_in("toolbar", "bar-top", toolbar(notes), page);
        self.folder_list(notes, page);
        self.head.update("head", head(notes), page);
        self.note_list(notes, page);
        self.paper.update("paper", paper(notes), page);
        self.titles.update_in("menu", "bar", titles(notes), page);
    }

    fn patch(&mut self, kind: &str, id: &'static str, props: &[Prop], page: &mut Page) {
        if self.props.get(id).is_none_or(|old| old != props) {
            page.patch(kind, id, props);
            self.props.insert(id, props.to_vec());
        }
    }

    fn folder_list(&mut self, notes: &Notes, page: &mut Page) {
        let rows = notes.rows();
        let at = rows.iter().position(|r| r.place == notes.place);
        self.patch("list-view", "folders", &list(rows.len(), at), page);
        let range = notes.folder_range;
        let range = range.0.min(rows.len())..range.1.min(rows.len());
        let items = range.map(|i| folder(notes, i, &rows[i])).collect();
        self.folders.update_in("list-view", "folders", items, page);
    }

    fn note_list(&mut self, notes: &Notes, page: &mut Page) {
        let mut props = list(notes.shown.len(), notes.at()).to_vec();
        let has_place = shows_places(notes);
        props.push(val("item-height", if has_place { "74" } else { "56" }));
        self.patch("list-view", "notes", &props, page);
        let count = notes.shown.len();
        let range = notes.note_range.0.min(count)..notes.note_range.1.min(count);
        let item = |i: usize| item(notes, i, &notes.store.notes[notes.shown[i]]);
        let items = range.map(item).collect();
        self.notes.update_in("list-view", "notes", items, page);
    }
}

fn list(count: usize, selected: Option<usize>) -> [Prop; 2] {
    let selected = selected.map_or(String::new(), |i| i.to_string());
    [val("count", count.to_string()), val("selected", selected)]
}

/// Notes from several folders are in the list.
fn shows_places(notes: &Notes) -> bool {
    let is_mixed = notes.place == Place::All || !notes.query.is_empty();
    is_mixed && notes.place != Place::Deleted && !notes.store.folders.is_empty()
}

pub fn title_of(note: &Note) -> &str {
    match &*note.title {
        "" => names::NOTHING,
        title => title,
    }
}

fn icon(id: &str, name: &str, size: &str, class: &str, page: &mut Page) {
    let props = [val("name", name), val("size", size), val("class", class)];
    page.put("icon", id, &props);
}

// -- The toolbar ----------------------------------------------------------------

fn tool(name: &str, icon: &str, label: &str, is_possible: bool, is_on: bool) -> Vec<Prop> {
    let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
    flag_if(&mut props, "disabled", !is_possible);
    flag_if(&mut props, "selected", is_on);
    props
}

fn button(name: &str, icon: &str, label: &str, is_possible: bool) -> Part {
    let props = tool(name, icon, label, is_possible, false);
    Part::new("button", format!("do-{name}"), |id, page| {
        page.put("button", id, &props);
    })
}

fn space(id: &'static str) -> Part {
    Part::new("toolbar-space", id, |id, page| {
        page.put("toolbar-space", id, &[flag("flexible")]);
    })
}

/// Buttons of which any can be on
fn group(
    notes: &Notes,
    id: &'static str,
    label: &str,
    buttons: &[(&str, &str, &str)],
    is_on: impl Fn(&str) -> bool,
) -> Part {
    let can_write = can(notes, "bold");
    Part::new("button-group", id, |id, page| {
        page.put_with("button-group", id, &[val("label", label)], |page| {
            for (name, icon, label) in buttons {
                let props = tool(name, icon, label, can_write, is_on(name));
                page.put("button", &format!("do-{name}"), &props);
            }
        });
    })
}

fn toolbar(notes: &Notes) -> Vec<Part> {
    let format = &notes.format;
    let letters = [
        ("bold", "sf:bold fd:format-text-bold", "Bold"),
        ("italic", "sf:italic fd:format-text-italic", "Italic"),
        (
            "underline",
            "sf:underline fd:format-text-underline",
            "Underline",
        ),
    ];
    let lists = [
        (
            "bullets",
            "sf:list.bullet fd:view-list-bullet",
            "Bulleted list",
        ),
        (
            "numbers",
            "sf:list.number fd:view-list-ordered",
            "Numbered list",
        ),
    ];
    let find = format!("find-{}", notes.finder);
    let search = Part::new("toolbar-item", "search", |id, page| {
        let props = [
            val("label", "Search"),
            val("name", "search"),
            flag("field"),
            flag("always"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            let props = [
                val("placeholder", "Search"),
                val("spelling", "off"),
                val("events", "input"),
                val("variant", "bubble"),
                val("class", "w-36 shrink-0"),
            ];
            page.put("text-field", &find, &props);
        });
    });
    vec![
        button(
            "new",
            "sf:square.and.pencil fd:document-new",
            "New note",
            true,
        ),
        button(
            "folder",
            "sf:folder.badge.plus fd:folder-new",
            "New folder",
            true,
        ),
        button(
            "delete",
            "sf:trash fd:edit-delete",
            "Delete",
            can(notes, "delete"),
        ),
        space("space-start"),
        button(
            "styles",
            "sf:textformat fd:preferences-desktop-font",
            "Style",
            can(notes, "bold"),
        ),
        group(notes, "letters", "Letters", &letters, |name| {
            format.styles.iter().any(|s| s == name)
        }),
        group(notes, "lists", "Lists", &lists, |name| {
            is_paragraph(format, name)
        }),
        button("link", "sf:link fd:insert-link", "Link", can(notes, "link")),
        space("space-end"),
        search,
    ]
}

fn is_paragraph(format: &Format, name: &str) -> bool {
    let mut formats = super::FORMATS.iter();
    formats.any(|(n, prop, value)| *n == name && *prop == "paragraph" && *value == format.paragraph)
}

// -- The lists ------------------------------------------------------------------

fn folder(notes: &Notes, i: usize, row: &Row) -> Part {
    let is_over = notes.over == Some(i);
    let name = match &row.place {
        Place::All => "sf:tray.full fd:folder-documents",
        Place::Folder(_) => "sf:folder fd:folder",
        Place::Deleted => "sf:trash fd:user-trash",
    };
    let is_renamed = match &row.place {
        Place::Folder(folder) => notes.renaming.as_ref() == Some(folder),
        _ => false,
    };
    Part::new("list-item", format!("folder-{i}"), |id, page| {
        let look = if is_over { "bg-highlight" } else { "" };
        let class = format!("w-full h-full flex-row items-center gap-2 pr-3 rounded-lg {look}");
        let mut props = vec![val("index", i.to_string()), val("class", class)];
        flag_if(&mut props, "editing", is_renamed);
        page.put_with("list-item", id, &props, |page| {
            // Its place in the tree
            let inside = [
                val("class", "shrink-0 h-full"),
                val("width", (8 + 14 * row.depth.min(8)).to_string()),
            ];
            page.put("view", &format!("{id}-in"), &inside);
            icon(&format!("{id}-icon"), name, "16", "shrink-0", page);
            if is_renamed {
                let props = [
                    val("value", &*row.label),
                    val("variant", "inline"),
                    val("spelling", "off"),
                    val("events", "change"),
                    val("class", "flex-1 min-w-0"),
                ];
                return page.put("text-field", "folder-name", &props);
            }
            let class = "text-sm text-fg truncate flex-1 min-w-0";
            page.text(&format!("{id}-label"), &row.label, class);
            let class = "text-xs text-fg-muted shrink-0";
            page.text(&format!("{id}-count"), &row.count.to_string(), class);
        });
    })
}

fn head(notes: &Notes) -> Vec<Part> {
    let mut all = Vec::new();
    let small = |name: &str, label: &str| {
        let props = [
            val("label", label),
            val("variant", "ghost"),
            val("size", "sm"),
        ];
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    if notes.is_stepping() {
        all.push(small("folders", "Folders"));
    }
    let is_deleted = notes.place == Place::Deleted;
    let name = match &notes.place {
        _ if !notes.query.is_empty() && !is_deleted => "Found",
        Place::All => "All notes",
        Place::Folder(folder) if folder.is_empty() => "Notes",
        Place::Folder(folder) => folder.rsplit('/').next().unwrap_or(folder),
        Place::Deleted => crate::store::DELETED,
    };
    all.push(Part::new("text", "head-name", |id, page| {
        let class = "text-sm font-semibold text-fg truncate flex-1 min-w-0";
        page.text(id, name, class);
    }));
    let count = words::count(notes.shown.len());
    all.push(Part::new("text", "head-count", |id, page| {
        page.text(id, &count, "text-xs text-fg-muted shrink-0");
    }));
    let has_deleted = || notes.store.notes.iter().any(Note::is_deleted);
    if is_deleted && has_deleted() {
        all.push(small("empty", "Empty…"));
    }
    all
}

fn item(notes: &Notes, i: usize, note: &Note) -> Part {
    let has_place = shows_places(notes);
    let (shown, spans) = match notes.query.is_empty() {
        true => (note.words.clone(), String::new()),
        false => {
            let class = "font-semibold text-accent";
            notes.query.excerpt(&note.text, &note.folded, class)
        }
    };
    let shown = match (note.is_strange, shown.is_empty()) {
        (true, _) => "Not a note".to_owned(),
        (_, true) => "Nothing else".to_owned(),
        _ => shown.replace(char::is_control, " "),
    };
    let date = words::short(note.modified, &notes.now);
    Part::new("list-item", format!("note-{i}"), |id, page| {
        let class = "w-full h-full flex-col justify-center px-3 gap-0.5";
        let props = [val("index", i.to_string()), val("class", class)];
        page.put_with("list-item", id, &props, |page| {
            let row = "w-full flex-row items-center gap-1.5";
            page.view(&format!("{id}-top"), row, |page| {
                if note.is_pinned {
                    let name = "sf:pin.fill fd:view-pin";
                    icon(&format!("{id}-pin"), name, "12", "shrink-0", page);
                }
                let class = "text-sm font-semibold text-fg truncate flex-1 min-w-0";
                page.text(&format!("{id}-title"), title_of(note), class);
            });
            page.view(&format!("{id}-more"), row, |page| {
                let class = "text-xs text-fg shrink-0 whitespace-nowrap";
                page.text(&format!("{id}-date"), &date, class);
                let mut props = vec![
                    val("content", shown),
                    val("class", "text-xs text-fg-muted truncate flex-1 min-w-0"),
                ];
                props.extend((!spans.is_empty()).then(|| val("spans", spans)));
                page.put("text", &format!("{id}-words"), &props);
            });
            if has_place {
                let place = match &*note.folder {
                    "" => "Notes".to_owned(),
                    folder => folder.replace('/', " › "),
                };
                page.view(&format!("{id}-place"), row, |page| {
                    let name = "sf:folder fd:folder";
                    let class = "shrink-0 opacity-60";
                    icon(&format!("{id}-folder"), name, "12", class, page);
                    let class = "text-xs text-fg-muted truncate flex-1 min-w-0";
                    page.text(&format!("{id}-in"), &place, class);
                });
            }
        });
    })
}

// -- The note -------------------------------------------------------------------

fn paper(notes: &Notes) -> Vec<Part> {
    let Some(open) = &notes.open else {
        let text = match notes.query.is_empty() {
            true => "No note is open",
            false => "Nothing found",
        };
        return vec![nothing(text)];
    };
    if open.is_strange {
        return vec![nothing("This file isn’t text, or it is too large")];
    }
    let mut all = Vec::new();
    let note = notes.store.note(&open.path);
    if note.is_some_and(Note::is_deleted) {
        all.push(deleted_bar());
    }
    let date = note.map_or(String::new(), |n| words::long(n.modified, &notes.now));
    all.push(Part::new("text", "date", |id, page| {
        let class = "w-full pt-3 shrink-0 text-xs text-fg-muted text-center";
        page.text(id, &date, class);
    }));
    all.push(field(open));
    if notes.is_linking {
        // What is typed doesn't come back.
        all.push(link_card(&notes.format.link));
    }
    all
}

fn nothing(text: &str) -> Part {
    Part::new("view", "nothing", |id, page| {
        let class = "w-full h-full flex-col items-center justify-center gap-3 p-6";
        page.view(id, class, |page| {
            let name = "sf:note.text fd:accessories-text-editor";
            icon("nothing-icon", name, "56", "opacity-50", page);
            page.text("nothing-text", text, "text-sm text-fg-muted text-center");
        });
    })
}

fn deleted_bar() -> Part {
    Part::new("view", "deleted", |id, page| {
        let class = "w-full px-4 py-2 shrink-0 flex-row items-center gap-3 bg-raised \
                     border-b border-line-faint";
        page.view(id, class, |page| {
            let text = "This note goes away 30 days after it was deleted.";
            let class = "text-sm text-fg-muted flex-1 min-w-0";
            page.text("deleted-text", text, class);
            let props = [val("label", "Put back"), val("size", "sm")];
            page.put("button", "do-restore", &props);
        });
    })
}

fn field(open: &Open) -> Part {
    Part::new("text-field", format!("text-{}", open.number), |id, page| {
        let mut props = vec![
            flag("multiline"),
            flag("rich"),
            flag("tabs"),
            val("variant", "plain"),
            val("placeholder", "Write something"),
            val("value", open.first.value()),
            val("spans", open.first.spans()),
            val("paragraphs", open.first.paragraphs()),
            val("events", "input,format"),
            // It shares the page with the date.
            val("class", "flex-1 px-2"),
        ];
        flag_if(&mut props, "disabled", open.is_locked);
        page.put("text-field", id, &props);
    })
}

/// Where the address of a link is written
fn link_card(link: &str) -> Part {
    Part::new("view", "link-card", |id, page| {
        let card = [
            val(
                "class",
                "absolute top-9 right-4 w-[320px] flex-col gap-3 p-3 rounded-xl bg-raised \
                 border border-line shadow-lg",
            ),
            // The text still knows what is selected then.
            flag("focus-over"),
        ];
        page.put_with("view", id, &card, |page| {
            let props = [
                val("value", link),
                val("placeholder", "Address of the link"),
                val("spelling", "off"),
                val("events", "input,change"),
                val("class", "w-full"),
            ];
            page.put("text-field", "link-field", &props);
            page.view("link-row", "w-full flex-row justify-end gap-2", |page| {
                let mut all = vec![
                    ("link-cancel", "Cancel", "default"),
                    ("link-set", "Link", "primary"),
                ];
                if !link.is_empty() {
                    all.insert(0, ("unlink", "Remove link", "ghost"));
                }
                for (name, label, variant) in all {
                    let props = [
                        val("label", label),
                        val("variant", variant),
                        val("size", "sm"),
                    ];
                    page.put("button", &format!("do-{name}"), &props);
                }
            });
        });
    })
}

// -- Menus ----------------------------------------------------------------------

/// Whether something can be done now
fn can(notes: &Notes, name: &str) -> bool {
    let open = notes.open.as_ref();
    let is_deleted = || {
        let note = open.and_then(|o| notes.store.note(&o.path));
        note.is_some_and(Note::is_deleted)
    };
    match name {
        "undo" => !notes.deleted.is_empty(),
        "delete" => open.is_some(),
        "restore" => is_deleted(),
        "export-md" | "export-txt" => open.is_some_and(|o| !o.is_strange),
        "share" => open.is_some_and(|o| !o.is_strange && !o.content.rich.is_empty()),
        "pin" | "duplicate" | "link" => open.is_some_and(|o| !o.is_locked),
        "move" => open.is_some(),
        name if super::FORMATS.iter().any(|(n, ..)| *n == name) => {
            open.is_some_and(|o| !o.is_locked)
        }
        _ => true,
    }
}

/// Whether an item has a mark, if it is one that can have it
fn is_on(notes: &Notes, name: &str) -> Option<(&'static str, bool)> {
    let is_pinned = || {
        let open = notes.open.as_ref();
        open.is_some_and(|o| o.content.front.is_pinned())
    };
    match name {
        "sort-title" => Some(("radio", notes.sorts_by_title)),
        "sort-changed" => Some(("radio", !notes.sorts_by_title)),
        "pin" => Some(("checkbox", is_pinned())),
        _ => mark(&notes.format, name),
    }
}

fn mark(format: &Format, name: &str) -> Option<(&'static str, bool)> {
    let (_, prop, _) = super::FORMATS.iter().find(|(n, ..)| *n == name)?;
    match *prop {
        "style" => Some(("checkbox", format.styles.iter().any(|s| s == name))),
        "paragraph" => Some(("radio", is_paragraph(format, name))),
        _ => None,
    }
}

fn mark_with(props: &mut Vec<Prop>, mark: Option<(&'static str, bool)>) {
    if let Some((kind, is_on)) = mark {
        props.push(val("type", kind));
        flag_if(props, "checked", is_on);
    }
}

/// `start` is in all IDs, as the same can be in several menus.
fn items(notes: &Notes, start: &str, title: &str, items: &[Item], page: &mut Page) {
    for (i, (name, label, keys)) in items.iter().enumerate() {
        if *name == "-" {
            let line = [val("type", "separator")];
            page.put("menu-item", &format!("line-{start}-{title}-{i}"), &line);
            continue;
        }
        let id = format!("{start}-{name}");
        let mut props = vec![val("label", *label)];
        props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
        props.extend(byo_kit::bar::standard(title, name));
        flag_if(&mut props, "disabled", !can(notes, name));
        let is_final = *name == "delete" && can(notes, "restore");
        flag_if(&mut props, "danger", is_final);
        mark_with(&mut props, is_on(notes, name));
        if *name != "move" {
            page.put("menu-item", &id, &props);
            continue;
        }
        let open = notes.open.as_ref();
        let own = open.and_then(|o| notes.store.note(&o.path));
        page.put_with("menu-item", &id, &props, |page| {
            for (i, (folder, label)) in notes.targets().iter().enumerate() {
                let mut props = vec![val("label", &**label)];
                flag_if(
                    &mut props,
                    "disabled",
                    own.is_none_or(|n| n.folder == *folder),
                );
                page.put("menu-item", &format!("{start}-to-{i}"), &props);
            }
        });
    }
}

fn titles(notes: &Notes) -> Vec<Part> {
    let menus = MENUS.iter().map(|(title, all)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with("menu-item", id, &byo_kit::bar::title(title), |page| {
                items(notes, "menu", title, all, page);
            });
        })
    });
    menus.collect()
}

/// Where a menu opens for an event
fn at(event: &[Prop]) -> Vec<Prop> {
    let names = [("x", "client-x"), ("y", "client-y"), ("seat", "seat")];
    let props = names.iter();
    let props = props.filter_map(|(to, from)| Some(val(to, get(event, from)?)));
    props.collect()
}

/// For the note that is open, which the right button has chosen before
pub fn note_menu(notes: &Notes, event: &[Prop], page: &mut Page) {
    let all: &[Item] = match can(notes, "restore") {
        true => &FOR_DELETED,
        false => &FOR_NOTE,
    };
    page.put_with("popup", "popup", &at(event), |page| {
        items(notes, "pop", "note", all, page);
    });
}

pub fn folder_menu(row: &Row, event: &[Prop], page: &mut Page) {
    let all: &[(&str, &str)] = match &row.place {
        Place::Folder(folder) if !folder.is_empty() => {
            &[("folder-rename", "Rename"), ("folder-delete", "Delete")]
        }
        Place::Deleted => &[("empty", "Empty…")],
        _ => &[("folder", "New folder")],
    };
    page.put_with("popup", "popup", &at(event), |page| {
        for (name, label) in all {
            let mut props = vec![val("label", *label)];
            flag_if(&mut props, "disabled", *name == "empty" && row.count == 0);
            page.put("menu-item", &format!("pop-{name}"), &props);
        }
    });
}

/// Below the button for the style of a paragraph
pub fn styles_menu(format: &Format, seat: &str, page: &mut Page) {
    let mut at = vec![val("at", "do-styles")];
    at.extend((!seat.is_empty()).then(|| val("seat", seat)));
    let (_, all) = MENUS[2];
    page.put_with("popup", "popup", &at, |page| {
        for (i, (name, label, keys)) in all.iter().enumerate() {
            if *name == "-" {
                let line = [val("type", "separator")];
                page.put("menu-item", &format!("line-pop-{i}"), &line);
                continue;
            }
            let mut props = vec![val("label", *label)];
            props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
            mark_with(&mut props, mark(format, name));
            page.put("menu-item", &format!("pop-{name}"), &props);
        }
    });
}

// -- What comes and goes --------------------------------------------------------

/// Ask about what can't be undone.
pub fn ask(question: &str, page: &mut Page) {
    let window = [
        val("title", question),
        val("app-id", APP),
        val("parent", "w"),
        val("width", "340"),
        val("height", "140"),
        flag("fixed"),
        flag("modal"),
        flag("sheet"),
    ];
    let class = "w-full h-full flex-col gap-2 p-4 bg-surface rounded-concentric overflow-clip";
    let body = [
        val("class", class),
        val("events", "keydown"),
        flag("focusable"),
    ];
    page.put_with("app-window", "ask", &window, |page| {
        page.put_with("view", "ask-body", &body, |page| {
            let class = "text-base font-semibold text-fg w-full";
            page.text("ask-title", question, class);
            let class = "text-sm text-fg-muted w-full";
            page.text("ask-note", "This can’t be undone.", class);
            page.view("ask-space", "flex-1", |_| ());
            let class = "w-full shrink-0 flex-row justify-end gap-2";
            page.view("ask-row", class, |page| {
                let props = [val("label", "Cancel")];
                page.put("button", "do-unsure", &props);
                let props = [val("label", "Delete"), val("variant", "danger")];
                page.put("button", "do-sure", &props);
            });
        });
    });
    page.focus("ask-body", "");
}

/// What is at the pointer while someone drags a note
pub fn dragged(id: &str, title: &str, seat: &str, page: &mut Page) {
    let mut props = vec![
        val("types", TYPES.join(",")),
        val("actions", "copy,move"),
        val("x", "10"),
        val("y", "10"),
    ];
    props.extend((!seat.is_empty()).then(|| val("seat", seat)));
    page.put_with("drag", id, &props, |page| {
        let class = "flex-row items-center gap-2 px-2 py-1 rounded-lg bg-raised border \
                     border-line shadow-lg";
        page.view(&format!("{id}-box"), class, |page| {
            let name = "sf:note.text fd:text-x-generic";
            icon(&format!("{id}-icon"), name, "18", "", page);
            let class = "text-sm text-fg whitespace-nowrap";
            page.text(&format!("{id}-text"), &shorten(title, 30), class);
        });
    });
}

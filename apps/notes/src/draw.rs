//! What the window looks like.

use byo::Prop;
use byo_kit::activity::{self, Activity};
use byo_kit::alert::Alert;
use byo_kit::empty::Empty;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if};
use byo_kit::share;
use byo_kit::split::{self, Panes};
use byo_kit::titles;
use byo_kit::{tr, tr_later, tr_now, trc_later};

use super::{APP, Format, Notes, Open, Place, Row, Step};
use crate::store::Note;
use crate::{note, words};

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
        trc_later!("menu", "File"),
        &[
            ("new", tr_later!("New Note"), "Ctrl+N"),
            ("folder", tr_later!("New Folder"), "Ctrl+Shift+N"),
            LINE,
            ("import", tr_later!("Import…"), "Ctrl+O"),
            ("export-md", tr_later!("Export as Markdown…"), ""),
            ("export-txt", tr_later!("Export as Text…"), ""),
            ("share", tr_later!("Share…"), ""),
            LINE,
            ("settings", tr_later!("Settings…"), "Ctrl+,"),
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            ("undo", tr_later!("Undo Delete"), "Ctrl+Z"),
            LINE,
            ("find", tr_later!("Find…"), "Ctrl+F"),
        ],
    ),
    (
        trc_later!("menu", "Format"),
        &[
            // Translators: A paragraph style for the largest heading
            ("title", tr_later!("heading", "Title"), "Ctrl+Alt+1"),
            ("heading", tr_later!("Heading"), "Ctrl+Alt+2"),
            ("subheading", tr_later!("Subheading"), "Ctrl+Alt+3"),
            // Translators: The style of ordinary text, as opposed to headings
            ("body", tr_later!("Body"), "Ctrl+Alt+0"),
            ("quote", tr_later!("Quote"), "Ctrl+Shift+9"),
            ("block", tr_later!("Code Block"), ""),
            LINE,
            ("bullets", tr_later!("Bulleted List"), "Ctrl+Shift+8"),
            ("numbers", tr_later!("Numbered List"), "Ctrl+Shift+7"),
            LINE,
            ("bold", tr_later!("Bold"), "Ctrl+B"),
            ("italic", tr_later!("Italic"), "Ctrl+I"),
            ("underline", tr_later!("Underline"), "Ctrl+U"),
            ("strike", tr_later!("Strikethrough"), "Ctrl+Shift+X"),
            ("code", tr_later!("programming", "Code"), "Ctrl+E"),
            LINE,
            ("link", tr_later!("Add Link…"), "Ctrl+K"),
        ],
    ),
    (
        trc_later!("menu", "Note"),
        &[
            // Translators: A menu item with a check mark: whether the note stays at the top
            ("pin", tr_later!("Pinned"), "Ctrl+Alt+P"),
            ("duplicate", tr_later!("Duplicate"), "Ctrl+D"),
            ("move", tr_later!("Move To"), ""),
            LINE,
            ("delete", tr_later!("Delete"), "Ctrl+Backspace"),
            ("restore", tr_later!("Put Back"), ""),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("sort-changed", tr_later!("Sort by Date Edited"), ""),
            ("sort-title", tr_later!("Sort by Title"), ""),
            LINE,
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
            ("full", tr_later!("Full Screen"), "Ctrl+Shift+F"),
        ],
    ),
];

/// What the right button shows for a note
const FOR_NOTE: [Item; 8] = [
    // Translators: A menu item with a check mark: whether the note stays at the top
    ("pin", tr_later!("Pinned"), ""),
    ("duplicate", tr_later!("Duplicate"), ""),
    ("move", tr_later!("Move To"), ""),
    ("export-md", tr_later!("Export as Markdown…"), ""),
    ("export-txt", tr_later!("Export as Text…"), ""),
    ("share", tr_later!("Share…"), ""),
    LINE,
    ("delete", tr_later!("Delete"), ""),
];

const FOR_DELETED: [Item; 3] = [
    ("restore", tr_later!("Put Back"), ""),
    LINE,
    ("delete", tr_later!("Delete Permanently"), ""),
];

/// What the window got last, so that only what is different is sent
#[derive(Default)]
pub struct Drawn {
    /// Which of the two lists there is space for
    panes: Option<Panes>,
    sent: byo_kit::page::Sent,
    bar: Parts,
    head: Parts,
    folders: Parts,
    notes: Parts,
    no_notes: Parts,
    paper: Parts,
    titles: Parts,
    pub doing: Activity,
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr!("Notes")),
        val("app-id", APP),
        val("width", "1040"),
        val("height", "680"),
        val("min-width", "380"),
        val("min-height", "360"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
    ];
    // It can't have the focus itself, or a press on the toolbar would take that from the text.
    let body = [
        val("class", byo_kit::page::WINDOW),
        val("events", "keydown,resize"),
    ];
    let rest = byo_kit::page::below_toolbar();
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let class =
                "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0 border-b border-line-faint";
            let bar = [val("name", APP), val("window", "w"), val("class", class)];
            page.put("toolbar", "bar-top", &bar);
            page.put_with("view", "rest", &rest, |page| {
                page.put_with("navigation-view", "nav", &navigation(None), |page| {
                    page.slot("sidebar", sidebar);
                    page.view("paper", "relative w-full h-full flex-col rounded-ee-concentric skin-document", |_| ());
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

/// The two lists
fn sidebar(page: &mut Page) {
    let folders = |page: &mut Page| {
        let class = val("class", "w-full flex-1 min-h-0 flex-col");
        let props = [class, val("events", "dragover,pointerdown")];
        page.put_with("view", "folders-box", &props, |page| {
            let list = [val("count", "0"), val("class", "w-full flex-1 min-h-0")];
            page.put("source-list", "folders", &list);
        });
    };
    // The other one has the route.
    split::split_below_at(page, APP, 200, split::Route::Private, folders, |page| {
        let notes = [
            val("class", "w-full h-full flex-col"),
            val("events", "pointerdown"),
        ];
        page.put_with("view", "notes-box", &notes, |page| {
            page.view("head", HEAD, |_| ());
            page.view("notes-rest", "relative w-full flex-1 min-h-0", |page| {
                let list = [
                    val("count", "0"),
                    val("item-height", "56"),
                    val("class", "w-full h-full"),
                    swipe(),
                    flag("draggable"),
                ];
                page.put("list-view", "notes", &list);
                page.view("no-notes", "absolute inset-0 pointer-events-none", |_| ());
            });
        });
    });
}

/// What one gets by swiping over a note
fn swipe() -> Prop {
    let delete = tr!("Delete");
    val(
        "swipe",
        format!("delete={delete},sf:trash fd:user-trash,danger"),
    )
}

/// What is above the list if there is space for the folders next to it
const HEAD: &str = "w-full h-11 px-3 shrink-0 flex-row items-center gap-2";

fn head_class(notes: &Notes) -> &'static str {
    match (notes.is_stepping(), notes.is_narrow() || can_empty(notes)) {
        (false, _) => HEAD,
        (true, true) => split::ABOVE_LIST,
        // The toolbar has the title.
        (true, false) => "hidden",
    }
}

/// The folders and the list of notes are pages of their own if they aren't next to each other. The toolbar has the title of
/// the one that is there, and the button to go back to the folders.
fn lists(notes: &Notes) -> [Prop; 5] {
    [
        val("toolbar", "bar-top"),
        val("inside", "sidebar"),
        val("title", title_of_place(notes)),
        val("sidebar-title", tr!("Folders")),
        val("can-go-back", notes.is_stepping().to_string()),
    ]
}

fn navigation(notes: Option<&Notes>) -> [Prop; 7] {
    let shows_note = notes.is_some_and(|n| n.step == Step::Note);
    let is_stepping = notes.is_some_and(Notes::is_stepping);
    [
        val("toolbar", "bar-top"),
        val("class", "w-full h-full"),
        val("showing", if shows_note { "content" } else { "sidebar" }),
        val(
            "name",
            format!("{APP}/{}", if is_stepping { "list" } else { "lists" }),
        ),
        val("sidebar-width", if is_stepping { "280" } else { "480" }),
        val("min-sidebar-width", if is_stepping { "220" } else { "400" }),
        val("route", notes.map_or_else(|| "/".into(), Notes::route)),
    ]
}

impl Drawn {
    pub fn update(&mut self, notes: &Notes, page: &mut Page) {
        let path = notes.open.as_ref().map(|open| open.path.as_path());
        let window = [titles::path(path), val("title", tr!("Notes"))];
        self.sent.patch("app-window", "w", &window, page);
        self.sent
            .patch("navigation-view", "nav", &navigation(Some(notes)), page);
        let panes = match notes.is_stepping() {
            true => Panes::of(notes.step == Step::Folders, notes.step != Step::Folders),
            false => Panes::Both,
        };
        if self.panes != Some(panes) {
            self.panes = Some(panes);
            split::show_below(page, panes);
        }
        self.sent
            .patch("navigation-view", "split", &lists(notes), page);

        let bar = split::with_toggle(toolbar(notes), panes);
        self.bar.update_in("toolbar", "bar-top", bar, page);
        self.folder_list(notes, page);
        self.sent
            .patch("view", "head", &[val("class", head_class(notes))], page);
        self.head.update("head", head(notes), page);
        self.note_list(notes, page);
        self.paper.update("paper", paper(notes), page);
        self.titles.update_in("menu", "bar", titles(notes), page);
        let doing = path.map(|path| {
            let mut doing = activity::document(path);
            // Where the folder with all notes is can be different, but not what is in it.
            if let Some(route) = notes.route_of(path) {
                doing.push(val("type", super::NOTE));
                doing.push(val("state", route));
            }
            doing
        });
        self.doing.show("w", doing.unwrap_or_default(), page);
    }

    fn folder_list(&mut self, notes: &Notes, page: &mut Page) {
        let rows = notes.rows();
        let at = rows.iter().position(|r| r.place == notes.place);
        self.sent
            .patch("source-list", "folders", &list(rows.len(), at), page);
        let range = notes.folder_range;
        let range = range.0.min(rows.len())..range.1.min(rows.len());
        let items = range.map(|i| folder(notes, i, &rows[i])).collect();
        self.folders
            .update_in("source-list", "folders", items, page);
    }

    fn note_list(&mut self, notes: &Notes, page: &mut Page) {
        let mut props = list(notes.shown.len(), notes.at()).to_vec();
        let has_place = shows_places(notes);
        props.push(val("item-height", if has_place { "74" } else { "56" }));
        props.push(swipe());
        self.sent.patch("list-view", "notes", &props, page);
        let count = notes.shown.len();
        let range = notes.note_range.0.min(count)..notes.note_range.1.min(count);
        let item = |i: usize| item(notes, i, &notes.store.notes[notes.shown[i]]);
        let items = range.map(item).collect();
        self.notes.update_in("list-view", "notes", items, page);
        // With more space, the note next to the list says it.
        let none = (count == 0 && notes.is_stepping()).then(|| match notes.query.is_empty() {
            true => nothing_in(tr!("No Notes"), "none"),
            false => nothing_in(tr!("No Results"), "none"),
        });
        self.no_notes
            .update("no-notes", none.into_iter().collect(), page);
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
        "" => tr!("New Note"),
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
    let mut props = tool(name, icon, label, is_possible, false);
    flag_if(&mut props, "opens-menu", name == "styles");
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
        ("bold", "sf:bold fd:format-text-bold", tr!("Bold")),
        ("italic", "sf:italic fd:format-text-italic", tr!("Italic")),
        (
            "underline",
            "sf:underline fd:format-text-underline",
            tr!("Underline"),
        ),
    ];
    let lists = [
        (
            "bullets",
            "sf:list.bullet fd:view-list-bullet",
            tr!("Bulleted List"),
        ),
        (
            "numbers",
            "sf:list.number fd:view-list-ordered",
            tr!("Numbered List"),
        ),
    ];
    let search = Part::new("toolbar-item", "search", |id, page| {
        let props = [
            val("label", tr!("Search")),
            val("name", "search"),
            flag("field"),
            flag("always"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            search_field(notes, "w-36 shrink-0").draw(page);
        });
    });
    let new = button(
        "new",
        "sf:square.and.pencil fd:document-new",
        tr!("New Note"),
        true,
    );
    let folder = button(
        "folder",
        "sf:folder.badge.plus fd:folder-new",
        tr!("New Folder"),
        true,
    );
    let delete = button(
        "delete",
        "sf:trash fd:edit-delete",
        tr!("Delete"),
        can(notes, "delete"),
    );
    let share = share::button("do-share", can(notes, "share"));
    if notes.is_narrow() {
        // Only what is about the page that is there. Text styles are in one menu.
        return match notes.step {
            Step::Folders => vec![space("space-start"), folder],
            Step::List => vec![space("space-start"), new],
            Step::Note => vec![
                space("space-start"),
                button(
                    "styles",
                    "sf:textformat fd:preferences-desktop-font",
                    tr!("Style"),
                    can(notes, "bold"),
                ),
                share,
                delete,
                new,
            ],
        };
    }
    vec![
        new,
        folder,
        delete,
        share,
        match &notes.open {
            Some(open) => {
                let title = match note::title(&open.content.rich) {
                    title if title.is_empty() => tr!("New Note").to_owned(),
                    title => title,
                };
                titles::item("w", Some(&open.path), &title, "")
            }
            None => space("space-start"),
        },
        button(
            "styles",
            "sf:textformat fd:preferences-desktop-font",
            tr!("Style"),
            can(notes, "bold"),
        ),
        group(notes, "letters", tr!("Text Style"), &letters, |name| {
            format.styles.iter().any(|s| s == name)
        }),
        group(notes, "lists", tr!("Lists"), &lists, |name| {
            is_paragraph(format, name)
        }),
        button(
            "link",
            "sf:link fd:insert-link",
            tr!("Add Link"),
            can(notes, "link"),
        ),
        space("space-end"),
        search,
    ]
}

fn search_field(notes: &Notes, class: &str) -> Part {
    Part::new(
        "text-field",
        format!("find-{}", notes.finder),
        |id, page| {
            let props = [
                val("placeholder", tr!("Search")),
                val("purpose", "search"),
                val("spelling", "off"),
                val("events", "input"),
                val("variant", "bubble"),
                val("class", class),
            ];
            page.put("text-field", id, &props);
        },
    )
}

fn is_paragraph(format: &Format, name: &str) -> bool {
    let mut formats = super::FORMATS.iter();
    formats.any(|(n, prop, value)| *n == name && *prop == "paragraph" && *value == format.paragraph)
}

// -- The lists ------------------------------------------------------------------

fn folder(notes: &Notes, i: usize, row: &Row) -> Part {
    let name = match &row.place {
        Place::All => "sf:tray.full fd:folder-documents",
        Place::Folder(_) => "sf:folder fd:folder",
        Place::Deleted => "sf:trash fd:user-trash",
    };
    let is_renamed = match &row.place {
        Place::Folder(folder) => notes.renaming.as_ref() == Some(folder),
        _ => false,
    };
    Part::new("source-item", format!("folder-{i}"), |id, page| {
        let mut props = vec![
            val("index", i.to_string()),
            val("label", &*row.label),
            val("icon", name),
            val("level", row.depth.min(8).to_string()),
        ];
        if !is_renamed {
            props.push(val("count", row.count.to_string()));
        }
        flag_if(&mut props, "editing", is_renamed);
        flag_if(&mut props, "highlighted", notes.over == Some(i));
        page.put_with("source-item", id, &props, |page| {
            if is_renamed {
                page.slot("label", |page| {
                    let props = [
                        val("value", &*row.label),
                        val("variant", "inline"),
                        val("spelling", "off"),
                        val("events", "change"),
                        val("class", "flex-1 min-w-0"),
                    ];
                    page.put("text-field", "folder-name", &props);
                });
                return;
            }
            // What is dropped or pressed there is for this folder. The box around the list hears of it.
            page.view(&format!("{id}-in"), "absolute inset-0", |_| ());
        });
    })
}

/// What the list of notes is called
fn title_of_place(notes: &Notes) -> &str {
    match &notes.place {
        // Translators: The list of deleted notes
        Place::Deleted => tr!("Recently Deleted"),
        _ if !notes.query.is_empty() => tr!("Results"),
        Place::All => tr!("All Notes"),
        Place::Folder(folder) if folder.is_empty() => tr!("Notes"),
        Place::Folder(folder) => folder.rsplit('/').next().unwrap_or(folder),
    }
}

/// Whether everything that is shown can be deleted for good at once
fn can_empty(notes: &Notes) -> bool {
    notes.place == Place::Deleted && notes.store.notes.iter().any(Note::is_deleted)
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
        if notes.is_narrow() {
            all.push(split::search_row_beside(search_field(notes, "w-full")));
        }
        all.extend(can_empty(notes).then(|| small("empty", tr!("Delete All"))));
        return all;
    }
    let name = title_of_place(notes);
    all.push(Part::new("text", "head-name", |id, page| {
        let class = "text-sm font-semibold text-fg truncate flex-1 min-w-0";
        page.text(id, name, class);
    }));
    let count = words::count(notes.shown.len());
    all.push(Part::new("text", "head-count", |id, page| {
        page.text(id, &count, "text-xs text-fg-muted shrink-0");
    }));
    all.extend(can_empty(notes).then(|| small("empty", tr!("Delete All"))));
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
        (true, _) => tr!("Can’t be displayed").to_owned(),
        (_, true) => tr!("No additional text").to_owned(),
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
                    "" => tr!("Notes").to_owned(),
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
            true => tr!("No Note Selected"),
            false => tr!("No Results"),
        };
        return vec![nothing(text)];
    };
    if open.is_strange {
        return vec![nothing(tr!("This file isn’t text or is too large to open"))];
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
    nothing_in(text, "nothing")
}

fn nothing_in(text: &str, id: &str) -> Part {
    let nothing = Empty::new(text).icon("sf:note.text fd:accessories-text-editor");
    nothing.part(id)
}

fn deleted_bar() -> Part {
    Part::new("view", "deleted", |id, page| {
        let class = "w-full px-4 py-2 shrink-0 flex-row items-center gap-3 bg-raised \
                     border-b border-line-faint";
        page.view(id, class, |page| {
            let text =
                tr!("This note will be deleted permanently 30 days after it was moved here.");
            let class = "text-sm text-fg-muted flex-1 min-w-0";
            page.text("deleted-text", text, class);
            let props = [val("label", tr!("Put Back")), val("size", "sm")];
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
            val("placeholder", tr!("Start writing")),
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
                "absolute top-9 end-4 w-[320px] flex-col gap-3 p-3 rounded-xl bg-raised \
                 border border-line shadow-lg",
            ),
            // The text still knows what is selected then.
            flag("focus-over"),
        ];
        page.put_with("view", id, &card, |page| {
            let props = [
                val("value", link),
                val("placeholder", tr!("Link address")),
                val("spelling", "off"),
                val("events", "input,change"),
                val("class", "w-full"),
            ];
            page.put("text-field", "link-field", &props);
            page.view(
                "link-row",
                "w-full flex-row justify-end gap-buttons",
                |page| {
                    let mut all = vec![
                        ("link-cancel", tr!("Cancel"), "default"),
                        ("link-set", tr!("Add"), "primary"),
                    ];
                    if !link.is_empty() {
                        all.insert(0, ("unlink", tr!("Remove Link"), "ghost"));
                    }
                    for (name, label, variant) in all {
                        let props = [
                            val("label", label),
                            val("variant", variant),
                            val("size", "sm"),
                        ];
                        page.put("button", &format!("do-{name}"), &props);
                    }
                },
            );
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
    byo_kit::menus::items(byo_kit::here!(), page, start, title, items, |item| {
        item.disable(!can(notes, item.name));
        let is_final = item.name == "delete" && can(notes, "restore");
        flag_if(&mut item.props, "danger", is_final);
        mark_with(&mut item.props, is_on(notes, item.name));
        if item.name != "move" {
            return;
        }
        let open = notes.open.as_ref();
        let own = open.and_then(|o| notes.store.note(&o.path));
        let targets = notes.targets().into_iter().enumerate();
        let targets = targets.map(|(i, (folder, label))| {
            let mut props = vec![val("label", &*label)];
            let is_there = own.is_none_or(|n| n.folder == folder);
            flag_if(&mut props, "disabled", is_there);
            (format!("{start}-to-{i}"), props)
        });
        item.inside = targets.collect();
    });
}

fn titles(notes: &Notes) -> Vec<Part> {
    let menus = MENUS.iter().map(|(title, all)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with(
                "menu-item",
                id,
                &byo_kit::bar::title(byo_kit::here!(), title),
                |page| {
                    items(notes, "menu", title, all, page);
                },
            );
        })
    });
    menus.collect()
}

/// For the note that is open, which the right button has chosen before
pub fn note_menu(notes: &Notes, event: &[Prop], page: &mut Page) {
    let all: &[Item] = match can(notes, "restore") {
        true => &FOR_DELETED,
        false => &FOR_NOTE,
    };
    byo_kit::context::open_with("popup", event, page, |page| {
        items(notes, "pop", "note", all, page);
    });
}

pub fn folder_menu(row: &Row, event: &[Prop], page: &mut Page) {
    let all: &[(&str, &str)] = match &row.place {
        Place::Folder(folder) if !folder.is_empty() => &[
            ("folder-rename", tr!("Rename")),
            ("folder-delete", tr!("Delete")),
        ],
        Place::Deleted => &[("empty", tr!("Delete All"))],
        _ => &[("folder", tr!("New Folder"))],
    };
    byo_kit::context::open_with("popup", event, page, |page| {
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
            let mut props = vec![val("label", tr_now!(label))];
            props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
            mark_with(&mut props, mark(format, name));
            page.put("menu-item", &format!("pop-{name}"), &props);
        }
    });
}

// -- What comes and goes --------------------------------------------------------

/// Ask about what can't be undone.
pub fn ask(question: &str, page: &mut Page) {
    Alert::new(question)
        .text(tr!("You can’t undo this action."))
        .danger("delete", tr!("Delete"))
        .cancel()
        .with("app-id", APP)
        .parent("w")
        .put("ask", page);
}

/// What is at the pointer while someone drags a note
pub fn dragged(id: &str, title: &str, seat: &str, page: &mut Page) {
    let badge = byo_kit::drags::Badge {
        types: &TYPES.join(","),
        actions: "copy,move",
        icon: "sf:note.text fd:text-x-generic",
        title,
        more: Vec::new(),
    };
    badge.draw(id, seat, page);
}

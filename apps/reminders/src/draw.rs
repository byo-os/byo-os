//! What the window looks like.

use std::collections::HashMap;

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if, shorten};
use byo_kit::props::get;
use byo_kit::{share, split};

use super::{APP, Details, List, Over, Place, Reminders, Row, Side, TEXT, Todo};
use crate::shown::Sort;
use crate::words;

/// A `navigation-view` has only one of its two parts below that.
pub const NARROW: f64 = 672.0;

/// There is space for all about one next to the others from here on. Themes with small text open the window
/// at 875, which still has to be enough.
pub const WIDE: f64 = 860.0;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 6] = [
    (
        "File",
        &[
            ("new", "New Reminder", "Ctrl+N"),
            ("part", "New Subtask", "Ctrl+Shift+N"),
            ("newlist", "New List", "Ctrl+Alt+N"),
            LINE,
            ("import", "Import…", "Ctrl+O"),
            ("share", "Share…", ""),
            LINE,
            ("settings", "Settings…", "Ctrl+,"),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "Edit",
        &[
            ("undo", "Undo", "Ctrl+Z"),
            ("redo", "Redo", "Ctrl+Shift+Z"),
            LINE,
            ("delete", "Delete", "Ctrl+Backspace"),
            LINE,
            ("find", "Find…", "Ctrl+F"),
        ],
    ),
    (
        "Reminder",
        &[
            ("done", "Completed", "Ctrl+D"),
            ("flag", "Flagged", "Ctrl+Shift+F"),
            ("info", "Show Details", "Ctrl+I"),
            LINE,
            ("due", "Due Date", ""),
            ("priority", "Priority", ""),
            ("to", "Move To", ""),
            LINE,
            ("up", "Move Up", "Ctrl+Alt+Up"),
            ("down", "Move Down", "Ctrl+Alt+Down"),
            ("indent", "Indent Reminder", "Ctrl+]"),
            ("outdent", "Outdent Reminder", "Ctrl+["),
        ],
    ),
    (
        "List",
        &[
            ("list-rename", "Rename", "Ctrl+R"),
            ("list-color", "Color", ""),
            ("list-icon", "Icon", ""),
            LINE,
            ("list-up", "Move Up", ""),
            ("list-down", "Move Down", ""),
            LINE,
            ("list-delete", "Delete List", ""),
        ],
    ),
    (
        "View",
        &[
            ("sort-manual", "Sort Manually", ""),
            ("sort-due", "Sort by Due Date", ""),
            ("sort-priority", "Sort by Priority", ""),
            ("sort-title", "Sort by Title", ""),
            LINE,
            ("completed", "Show Completed", "Ctrl+Shift+H"),
            LINE,
            ("toolbar", "Customize Toolbar…", ""),
            ("full", "Full Screen", "Ctrl+Alt+F"),
        ],
    ),
    (
        "Go",
        &[
            ("go-1", "Today", "Ctrl+1"),
            ("go-2", "Scheduled", "Ctrl+2"),
            ("go-3", "All", "Ctrl+3"),
            ("go-4", "Flagged", "Ctrl+4"),
            ("go-5", "Completed", "Ctrl+5"),
        ],
    ),
];

/// What the right button shows for a reminder
const FOR_TODO: [Item; 13] = [
    ("done", "Completed", ""),
    ("flag", "Flagged", ""),
    LINE,
    ("due", "Due Date", ""),
    ("priority", "Priority", ""),
    ("to", "Move To", ""),
    LINE,
    ("part", "New Subtask", ""),
    ("outdent", "Outdent Reminder", ""),
    ("info", "Show Details", ""),
    ("share", "Share…", ""),
    LINE,
    ("delete", "Delete", ""),
];

const DUES: [(&str, &str); 5] = [
    ("today", "Today"),
    ("evening", "This Evening"),
    ("tomorrow", "Tomorrow"),
    ("week", "In a Week"),
    ("never", "No Date"),
];

/// The same as in the calendar
const COLORS: [(&str, &str); 8] = [
    ("3478f6", "Blue"),
    ("12a5b8", "Turquoise"),
    ("34a853", "Green"),
    ("c08a1e", "Gold"),
    ("f2994a", "Orange"),
    ("e5484d", "Red"),
    ("e0569b", "Pink"),
    ("a259d9", "Purple"),
];

/// Names of icons for lists, and what they are called here
pub const ICONS: [(&str, &str); 18] = [
    ("sf:list.bullet fd:view-list-symbolic", "List"),
    ("sf:house fd:user-home", "Home"),
    ("sf:briefcase fd:folder-documents", "Work"),
    ("sf:graduationcap fd:applications-education", "School"),
    ("sf:cart fd:applications-other", "Shopping"),
    ("sf:fork.knife", "Food"),
    ("sf:gift fd:emblem-favorite", "Gifts"),
    ("sf:birthday.cake", "Birthdays"),
    ("sf:airplane", "Travel"),
    ("sf:book fd:accessories-dictionary", "Books"),
    ("sf:music.note fd:audio-x-generic", "Music"),
    ("sf:figure.run", "Sports"),
    ("sf:pills", "Health"),
    ("sf:pawprint", "Pets"),
    ("sf:leaf", "Garden"),
    (
        "sf:wrench.and.screwdriver fd:applications-utilities",
        "Repairs",
    ),
    ("sf:creditcard", "Money"),
    ("sf:star fd:starred", "Star"),
];

/// What the window got last, so that only what is different is sent
#[derive(Default)]
pub struct Drawn {
    props: HashMap<&'static str, Vec<Prop>>,
    bar: Parts,
    sides: Parts,
    head: Parts,
    entry: Parts,
    todos: Parts,
    nothing: Parts,
    info: Parts,
    titles: Parts,
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Reminders"),
        val("app-id", APP),
        val("width", "980"),
        val("height", "660"),
        val("min-width", "360"),
        val("min-height", "360"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
    ];
    let body = [
        val(
            "class",
            "w-full h-full flex-col skin-window-content rounded-concentric overflow-clip",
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
                "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0 border-b border-line-faint";
            let bar = [val("name", APP), val("window", "w"), val("class", class)];
            page.put("toolbar", "bar-top", &bar);
            page.put_with("view", "rest", &rest, |page| {
                page.put_with("navigation-view", "nav", &navigation(None), |page| {
                    page.slot("sidebar", sidebar);
                    // What is about one is at the right, and the third step if there is no space for it there.
                    let pages = [
                        val("side", "right"),
                        val("first", "content"),
                        val("panes", "content"),
                        val("toolbar", "bar-top"),
                        val("sidebar-title", "Details"),
                        val("sidebar-width", "300"),
                        val("resizable", "false"),
                        val("class", "w-full h-full"),
                    ];
                    page.put_with("navigation-view", "pages", &pages, |page| {
                        page.slot("sidebar", |page| page.view("info", INFO, |_| ()));
                        content(page);
                    });
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

fn sidebar(page: &mut Page) {
    let class = "w-full h-full flex-col bg-raised rounded-bl-concentric";
    page.view("side", class, |page| {
        let list = [val("count", "0"), val("class", "w-full flex-1 min-h-0")];
        page.put("source-list", "places", &list);
        let class = "w-full px-sidebar pt-1 pb-safe-or-2 shrink-0 flex-row";
        page.view("side-end", class, |page| {
            // Such a button only has a label. The icon is above it, and lets clicks through.
            page.view("newlist-box", "relative flex-row", |page| {
                let props = [
                    val("label", "New List"),
                    val("variant", "ghost"),
                    val("size", "sm"),
                    val("class", "pl-6 phone:h-control"),
                ];
                page.put("button", "do-newlist", &props);
                let class =
                    "absolute left-2 top-0 h-control-sm phone:h-control flex-row items-center";
                let props = [val("class", class), val("pointer-events", "none")];
                page.put_with("view", "newlist-sign", &props, |page| {
                    let id = "newlist-icon";
                    icon(id, "sf:plus fd:list-add", "12", "shrink-0", page);
                });
            });
        });
    });
}

fn content(page: &mut Page) {
    page.view("sheet", "w-full h-full flex-col", |page| {
        page.view("head", HEAD, |_| ());
        page.view("entry", ENTRY, |_| ());
        page.view("stage", "relative w-full flex-1 min-h-0", |page| {
            let list = [
                val("count", "0"),
                val("item-height", "48"),
                val("class", "w-full h-full"),
                // Anything that can be done by swiping is in the menu of a reminder, too.
                val(
                    "swipe",
                    "delete=Delete,sf:trash fd:user-trash,danger\nflag=Flag,sf:flag fd:emblem-important",
                ),
                val("swipe-start", "done=Done,sf:checkmark fd:emblem-default"),
                val("tap", "open"),
                flag("draggable"),
            ];
            page.put("list-view", "todos", &list);
            // Above the list, which is empty then
            page.view("empty", "absolute inset-0 pointer-events-none", |_| ());
        });
    });
}

const HEAD: &str = "w-full px-5 pt-4 pb-2 shrink-0 flex-row items-center gap-3";

/// The field is above the list
const ENTRY: &str = "w-full px-4 pb-2 shrink-0 flex-col gap-1";
const ENTRY_ALONE: &str = "w-full px-3 pt-2 pb-1 shrink-0 flex-col gap-1";

fn navigation(reminders: Option<&Reminders>) -> [Prop; 9] {
    let is_choosing = reminders.is_none_or(|r| r.is_choosing);
    [
        val("title", reminders.map_or("", title_of_place)),
        val("sidebar-title", "Reminders"),
        val("toolbar", "bar-top"),
        // Those that everyone has are at the bottom of a phone.
        val("compact", "tabs"),
        val("class", "w-full h-full"),
        val("showing", if is_choosing { "sidebar" } else { "content" }),
        val("name", APP),
        val("sidebar-width", "220"),
        flag("collapsible"),
    ]
}

const INFO: &str = "w-full h-full flex-col";

/// Which of the list and what is about one of them there is space for
fn pages(reminders: &Reminders) -> &'static str {
    match (reminders.chosen(), reminders.is_stepping()) {
        (Some(_), false) => "both",
        (Some(_), true) if reminders.is_detailed => "sidebar",
        _ => "content",
    }
}

impl Drawn {
    pub fn update(&mut self, reminders: &Reminders, page: &mut Page) {
        self.patch("navigation-view", "nav", &navigation(Some(reminders)), page);
        // It is above the list otherwise.
        let title = match reminders.is_stepping() {
            true => title_of_place(reminders),
            false => "",
        };
        let pages = [val("panes", pages(reminders)), val("title", title)];
        self.patch("navigation-view", "pages", &pages, page);
        // The title is in the toolbar if there isn't space for everything.
        let (head_class, entry_class) = match reminders.is_stepping() {
            true => ("hidden", ENTRY_ALONE),
            false => (HEAD, ENTRY),
        };
        self.patch("view", "head", &[val("class", head_class)], page);
        self.patch("view", "entry", &[val("class", entry_class)], page);
        let info = match reminders.is_stepping() {
            true => INFO.to_owned(),
            false => format!("{INFO} bg-raised rounded-br-concentric"),
        };
        self.patch("view", "info", &[val("class", info)], page);

        self.bar
            .update_in("toolbar", "bar-top", toolbar(reminders), page);
        self.side_list(reminders, page);
        self.head.update("head", head(reminders), page);
        self.entry.update("entry", entry(reminders), page);
        self.todo_list(reminders, page);
        self.nothing.update("empty", nothing(reminders), page);
        let form = reminders.chosen().map(|todo| form(reminders, todo));
        self.info.update("info", form.into_iter().collect(), page);
        self.titles
            .update_in("menu", "bar", titles(reminders), page);
    }

    fn patch(&mut self, kind: &str, id: &'static str, props: &[Prop], page: &mut Page) {
        if self.props.get(id).is_none_or(|old| old != props) {
            page.patch(kind, id, props);
            self.props.insert(id, props.to_vec());
        }
    }

    fn side_list(&mut self, reminders: &Reminders, page: &mut Page) {
        let sides = reminders.sides();
        let here = Side::Place(reminders.place.clone());
        let at = sides.iter().position(|s| *s == here);
        self.patch("source-list", "places", &list(sides.len(), at), page);
        let range = reminders.side_range;
        let range = range.0.min(sides.len())..range.1.min(sides.len());
        let items = range.map(|i| side(reminders, i, &sides[i])).collect();
        self.sides.update_in("source-list", "places", items, page);
    }

    fn todo_list(&mut self, reminders: &Reminders, page: &mut Page) {
        let count = reminders.rows.len();
        self.patch("list-view", "todos", &list(count, reminders.at()), page);
        let range = reminders.range.0.min(count)..reminders.range.1.min(count);
        let items = range.map(|i| row(reminders, i)).collect();
        self.todos.update_in("list-view", "todos", items, page);
    }
}

fn list(count: usize, selected: Option<usize>) -> [Prop; 2] {
    let selected = selected.map_or(String::new(), |i| i.to_string());
    [val("count", count.to_string()), val("selected", selected)]
}

fn icon(id: &str, name: &str, size: &str, class: &str, page: &mut Page) {
    let props = [val("name", name), val("size", size), val("class", class)];
    page.put("icon", id, &props);
}

fn title_of(todo: &Todo) -> &str {
    match todo.title.trim() {
        "" => "Untitled",
        _ => &todo.title,
    }
}

fn icon_of(list: &List) -> &str {
    match &*list.icon {
        "" => ICONS[0].0,
        icon => icon,
    }
}

// -- The toolbar ----------------------------------------------------------------

fn toolbar(reminders: &Reminders) -> Vec<Part> {
    let button = |name: &'static str, icon: &str, label: &str, is_on: bool| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", !can(reminders, name));
        flag_if(&mut props, "selected", is_on);
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    let find = format!("find-{}", reminders.finder);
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
                val("purpose", "search"),
                val("spelling", "off"),
                val("events", "input"),
                val("variant", "bubble"),
                val("class", "w-36 shrink-0"),
            ];
            page.put("text-field", &find, &props);
        });
    });
    let is_flagged = reminders.chosen().is_some_and(|t| t.is_flagged);
    // In a narrow window, there is only the sidebar or the rest.
    let toggle = (!reminders.is_narrow()).then(|| split::toggle("nav"));
    let new = button("new", "sf:plus fd:list-add", "New Reminder", false);
    let flag_it = button("flag", "sf:flag fd:emblem-important", "Flag", is_flagged);
    let delete = button("delete", "sf:trash fd:edit-delete", "Delete", false);
    let share = share::button("do-share", can(reminders, "share"));
    let space = Part::new("toolbar-space", "space", |id, page| {
        page.put("toolbar-space", id, &[flag("flexible")]);
    });
    if reminders.is_narrow() {
        // Only what is about the page that is there
        return match reminders.is_detailed && reminders.chosen().is_some() {
            true => vec![space, flag_it, share, delete],
            false => vec![space, new, search],
        };
    }
    let rest = [new, flag_it, delete, share, space, search];
    toggle.into_iter().chain(rest).collect()
}

// -- The lists ------------------------------------------------------------------

/// The label and icon of a place
fn about<'a>(reminders: &'a Reminders, place: &'a Place) -> (&'a str, &'a str) {
    match place {
        Place::Today => ("Today", "sf:calendar fd:x-office-calendar"),
        Place::Scheduled => ("Scheduled", "sf:calendar.badge.clock fd:appointment-soon"),
        Place::All => ("All", "sf:tray.full fd:folder-documents"),
        Place::Flagged => ("Flagged", "sf:flag.fill fd:emblem-important"),
        Place::Completed => ("Completed", "sf:checkmark.circle.fill fd:emblem-default"),
        Place::List(id) => match reminders.list(id) {
            Some(list) => (&list.label, icon_of(list)),
            None => ("Reminders", ICONS[0].0),
        },
        Place::Tag(tag) => (tag, "sf:tag fd:tag"),
    }
}

/// What the page with the reminders is called
fn title_of_place(reminders: &Reminders) -> &str {
    match reminders.text.is_empty() {
        true => about(reminders, &reminders.place).0,
        false => "Results",
    }
}

/// The icon of a place, with the color of a list around it
fn badge(reminders: &Reminders, id: &str, place: &Place, is_large: bool, page: &mut Page) {
    let name = about(reminders, place).1;
    let list = match place {
        Place::List(id) => reminders.list(id),
        _ => None,
    };
    let (class, size, own) = match is_large {
        true => ("w-9 h-9", "20", "28"),
        false => ("w-[22px] h-[22px] pointer-events-none", "12", "18"),
    };
    let class = format!("{class} shrink-0 rounded-full flex-row items-center justify-center");
    let Some(list) = list else {
        return page.view(id, &class, |page| {
            icon(&format!("{id}-icon"), name, own, "shrink-0", page);
        });
    };
    let props = [
        val("class", format!("{class} border-2")),
        val("border-color", &*list.color),
    ];
    page.put_with("view", id, &props, |page| {
        icon(&format!("{id}-icon"), name, size, "shrink-0", page);
    });
}

fn side(reminders: &Reminders, i: usize, side: &Side) -> Part {
    let place = match side {
        Side::Place(place) => place,
        Side::Heading(label) => {
            return Part::new("source-item", format!("place-{i}"), |id, page| {
                let props = [
                    val("index", i.to_string()),
                    val("label", *label),
                    flag("heading"),
                    flag("collapsible"),
                ];
                page.put("source-item", id, &props);
            });
        }
    };
    let is_renamed = match place {
        Place::List(list) => reminders.renaming.as_ref() == Some(list),
        _ => false,
    };
    let label = about(reminders, place).0;
    let count = reminders.count(place);
    // How many were done isn't known without asking for all of them.
    let has_count = *place != Place::Completed && count > 0;
    Part::new("source-item", format!("place-{i}"), |id, page| {
        let mut props = vec![
            val("index", i.to_string()),
            val("label", label),
            // For tabs. In the list, there is the badge instead.
            val("icon", about(reminders, place).1),
        ];
        if has_count && !is_renamed {
            props.push(val("count", count.to_string()));
        }
        flag_if(&mut props, "editing", is_renamed);
        let is_over = reminders.over == Some(Over::Side(i));
        flag_if(&mut props, "highlighted", is_over);
        page.put_with("source-item", id, &props, |page| {
            page.slot("start", |page| {
                badge(reminders, &format!("{id}-badge"), place, false, page);
            });
            if is_renamed {
                page.slot("label", |page| {
                    let props = [
                        val("value", label),
                        val("variant", "inline"),
                        val("spelling", "off"),
                        val("events", "change"),
                        val("class", "flex-1 min-w-0"),
                    ];
                    page.put("text-field", "place-name", &props);
                });
                return;
            }
            let over = [
                val("class", "absolute inset-0"),
                val("events", "dragover,pointerdown"),
            ];
            page.put("view", &format!("{id}-in"), &over);
        });
    })
}

// -- The reminders --------------------------------------------------------------

fn head(reminders: &Reminders) -> Vec<Part> {
    let is_finding = !reminders.text.is_empty();
    let label = title_of_place(reminders);
    let is_todo = |r: &&Row| matches!(r, Row::Todo { .. });
    let count = reminders.rows.iter().filter(is_todo).count();
    let mut all = Vec::new();
    if !is_finding {
        all.push(Part::new("view", "head-badge", |id, page| {
            badge(reminders, id, &reminders.place, true, page);
        }));
    }
    all.push(Part::new("text", "head-name", |id, page| {
        let class = "text-xl font-bold text-fg truncate flex-1 min-w-0";
        page.text(id, label, class);
    }));
    all.push(Part::new("text", "head-count", |id, page| {
        page.text(id, &count.to_string(), "text-xl text-fg-muted shrink-0");
    }));
    all
}

/// Where new ones are written, and what is understood of that
fn entry(reminders: &Reminders) -> Vec<Part> {
    let place = &reminders.place;
    let is_locked = match place {
        Place::Completed => return Vec::new(),
        Place::List(id) => reminders.list(id).is_some_and(|l| l.is_read_only),
        _ => false,
    };
    if is_locked || !reminders.text.is_empty() {
        return Vec::new();
    }
    let mut all = vec![Part::new(
        "text-field",
        format!("add-{}", reminders.adder),
        |id, page| {
            let mut props = vec![
                val(
                    "placeholder",
                    "New reminder, such as “Call Ana tomorrow at 5”",
                ),
                val("events", "input,change"),
                val("class", "w-full"),
            ];
            // The field has the rest itself. This is for what is left from before a crash.
            if !reminders.old_entry.is_empty() {
                props.push(val("value", &*reminders.old_entry));
            }
            page.put("text-field", id, &props);
        },
    )];
    let read = crate::quick::read(&reminders.entry, reminders.now);
    if read.is_plain() {
        return all;
    }
    let mut parts = Vec::new();
    if let Some(due) = read.due {
        parts.push(words::due(due, reminders.now.date()));
    }
    if !read.repeat.is_empty() {
        parts.push(words::rule(&read.repeat));
    }
    let priority = words::PRIORITIES.iter().find(|p| p.0 == read.priority);
    parts.extend(priority.map(|p| format!("{} priority", p.1)));
    parts.extend(read.tags.iter().map(|t| format!("#{t}")));
    let is_literal = reminders.is_literal;
    let (text, label) = match is_literal {
        true => ("Kept as text".to_owned(), "Use Dates"),
        false => (parts.join("  ·  "), "Keep as Text"),
    };
    all.push(Part::new("view", "hint", |id, page| {
        page.view(id, "w-full h-6 px-2 flex-row items-center gap-2", |page| {
            let class = "text-xs text-accent truncate flex-1 min-w-0";
            page.text("hint-text", &text, class);
            let props = [
                val("label", label),
                val("variant", "ghost"),
                val("size", "sm"),
            ];
            page.put("button", "do-literal", &props);
        });
    }));
    all
}

fn row(reminders: &Reminders, i: usize) -> Part {
    match &reminders.rows[i] {
        Row::Heading { label, is_late } => {
            Part::new("list-item", format!("row-{i}"), |id, page| {
                let class = "w-full h-full flex-row items-end px-2 pb-1.5";
                let props = [
                    val("index", i.to_string()),
                    val("class", class),
                    val("swipe", ""),
                    val("swipe-start", ""),
                ];
                page.put_with("list-item", id, &props, |page| {
                    let color = if *is_late {
                        "text-danger"
                    } else {
                        "text-fg-muted"
                    };
                    let class = format!("text-sm font-semibold {color}");
                    page.text(&format!("{id}-label"), label, &class);
                });
            })
        }
        Row::Todo { at, depth } => todo(reminders, i, &reminders.todos[*at], *depth),
    }
}

fn todo(reminders: &Reminders, i: usize, todo: &Todo, depth: usize) -> Part {
    let today = reminders.now.date();
    let (look, line) = match reminders.over {
        Some(Over::Onto(at)) if at == i => ("bg-highlight", None),
        Some(Over::Before(at)) if at == i => ("", Some("top-0")),
        Some(Over::After(at)) if at == i => ("", Some("bottom-0")),
        _ => ("", None),
    };
    let is_chosen = reminders.chosen.as_ref() == Some(&todo.id);
    let is_locked = reminders.is_locked(todo);
    let shows_list = !matches!(reminders.place, Place::List(_) | Place::All);
    let list = reminders
        .list(&todo.list)
        .filter(|_| shows_list || !reminders.text.is_empty());
    let due = todo.due.map(|due| words::due(due, today));
    let mut more = Vec::new();
    more.extend((!todo.repeat.is_empty()).then(|| words::rule(&todo.repeat)));
    more.extend(todo.tags.iter().map(|t| format!("#{t}")));
    let notes = todo.notes.trim();
    more.extend((!notes.is_empty()).then(|| notes.to_owned()));
    let more = more.join("  ·  ");
    Part::new("list-item", format!("row-{i}"), |id, page| {
        let mut props = vec![val("index", i.to_string()), val("class", "w-full h-full")];
        if is_locked {
            props.extend([val("swipe", ""), val("swipe-start", "")]);
        }
        page.put_with("list-item", id, &props, |page| {
            let class =
                format!("relative w-full h-full flex-row items-center gap-2.5 px-2 rounded-lg {look}");
            let inside = [val("class", class), val("events", "dragover,pointerdown")];
            page.put_with("view", &format!("{id}-in"), &inside, |page| {
                if depth > 0 {
                    // Its place in the tree
                    let space = [
                        val("class", "shrink-0 h-full"),
                        val("width", (depth * 20).to_string()),
                    ];
                    page.put("view", &format!("{id}-space"), &space);
                }
                let mut check = vec![
                    val("checked", todo.is_done.to_string()),
                    val("class", "shrink-0"),
                ];
                flag_if(&mut check, "disabled", is_locked);
                page.put("checkbox", &format!("check-{i}"), &check);
                page.view(&format!("{id}-text"), "flex-1 min-w-0 flex-col gap-0.5", |page| {
                    let class = "w-full flex-row items-center gap-1";
                    page.view(&format!("{id}-top"), class, |page| {
                        let marks = words::marks(&todo.priority);
                        if !marks.is_empty() {
                            let class = "text-sm font-bold text-accent shrink-0";
                            page.text(&format!("{id}-marks"), marks, class);
                        }
                        let color = if todo.is_done { "text-fg-muted" } else { "text-fg" };
                        let class = format!("text-sm truncate flex-1 min-w-0 {color}");
                        page.text(&format!("{id}-title"), title_of(todo), &class);
                    });
                    if list.is_none() && due.is_none() && more.is_empty() {
                        return;
                    }
                    let class = "w-full flex-row items-center gap-2";
                    page.view(&format!("{id}-more"), class, |page| {
                        if let Some(due) = &due {
                            let color = match todo.is_overdue(reminders.now) {
                                true => "text-danger",
                                false => "text-fg-muted",
                            };
                            let class = format!("text-xs shrink-0 whitespace-nowrap {color}");
                            page.text(&format!("{id}-due"), due, &class);
                        }
                        if let Some(list) = list {
                            let dot = [
                                val("class", "w-2 h-2 rounded-full shrink-0"),
                                val("background-color", &*list.color),
                            ];
                            page.put("view", &format!("{id}-dot"), &dot);
                            let class = "text-xs text-fg-muted shrink-0 whitespace-nowrap";
                            let label = shorten(&list.label, 24);
                            page.text(&format!("{id}-list"), &label, class);
                        }
                        if !more.is_empty() {
                            let class = "text-xs text-fg-muted truncate flex-1 min-w-0";
                            page.text(&format!("{id}-rest"), &more, class);
                        }
                    });
                });
                if todo.is_flagged {
                    let name = "sf:flag.fill fd:emblem-important";
                    icon(&format!("{id}-flag"), name, "14", "shrink-0", page);
                }
                if is_chosen && reminders.is_stepping() {
                    let props = [
                        val("label", "Details"),
                        val("variant", "ghost"),
                        val("size", "sm"),
                        // A tap opens it there.
                        val("class", "shrink-0 phone:hidden"),
                    ];
                    page.put("button", &format!("info-{i}"), &props);
                }
                if let Some(side) = line {
                    let class = format!(
                        "absolute left-2 right-2 h-0.5 rounded-full bg-accent pointer-events-none {side}"
                    );
                    page.view(&format!("{id}-line"), &class, |_| ());
                }
            });
        });
    })
}

fn nothing(reminders: &Reminders) -> Vec<Part> {
    if !reminders.rows.is_empty() {
        return Vec::new();
    }
    let text = match &reminders.place {
        _ if reminders.service.is_none() => "The calendar service isn’t running",
        _ if !reminders.text.is_empty() => "No Results",
        Place::Today => "No Reminders for Today",
        Place::Completed => "No Completed Reminders",
        Place::Flagged => "No Flagged Reminders",
        Place::Scheduled => "No Scheduled Reminders",
        _ => "No Reminders",
    };
    let part = Part::new("view", "nothing", |id, page| {
        let class = "w-full h-full flex-col items-center justify-center gap-3 p-6";
        page.view(id, class, |page| {
            let name = "sf:checkmark.circle fd:emblem-default";
            icon("nothing-icon", name, "56", "opacity-50", page);
            page.text("nothing-text", text, "text-sm text-fg-muted text-center");
        });
    });
    vec![part]
}

// -- All about one --------------------------------------------------------------

fn form(reminders: &Reminders, todo: &Todo) -> Part {
    let start = format!("in{}", reminders.form);
    let is_locked = reminders.is_locked(todo);
    let details = reminders.details.clone();
    // Until all of it is there, nobody can change what isn't shown.
    let is_waiting = details.is_none();
    let details: Details = details.unwrap_or_default();
    let text = |name, value| reminders.kept(&todo.id, name).unwrap_or(value);
    let field = |page: &mut Page, name: &str, value: &str, hint: &str, rest: &[Prop]| {
        let mut props = vec![val("value", value), val("placeholder", hint)];
        props.extend_from_slice(rest);
        let is_late = is_waiting && matches!(name, "notes" | "url");
        flag_if(&mut props, "disabled", is_locked || is_late);
        page.put("text-field", &format!("{start}-{name}"), &props);
    };
    let row = |page: &mut Page, name: &str, label: &str, inside: &dyn Fn(&mut Page)| {
        let class = "w-full flex-row items-center gap-1.5 shrink-0";
        page.view(&format!("line-{name}"), class, |page| {
            let class = "text-xs text-fg-muted w-14 shrink-0";
            page.text(&format!("label-{name}"), label, class);
            inside(page);
        });
    };
    let choice =
        |page: &mut Page, kind: &str, name: &str, options: &[(String, String)], value: &str| {
            // A line or an equals sign would end the label.
            let line = |(name, label): &(String, String)| {
                format!("{name}={}", label.replace(['\n', '='], " "))
            };
            let options: Vec<_> = options.iter().map(line).collect();
            let mut props = vec![
                val("options", options.join("\n")),
                val("value", value),
                val("events", "change"),
                val("class", "flex-1 min-w-0"),
            ];
            flag_if(&mut props, "disabled", is_locked);
            page.put(kind, &format!("{start}-{name}"), &props);
        };
    let owned = |(a, b): (&str, &str)| (a.to_owned(), b.to_owned());
    let short = [
        val("events", "change"),
        val("class", "flex-1 min-w-0"),
        val("spelling", "off"),
    ];
    Part::new("scroll-view", "form-scroll", |_, page| {
        let class = "flex-col px-3 pt-2 pb-safe-or-3 gap-2";
        page.scroll("form", "w-full h-full", class, |page| {
            // The toolbar has a title and a button to go back if this is a page of its own.
            let class = match reminders.is_stepping() {
                true => "hidden",
                false => "w-full shrink-0 flex-row items-center justify-between pl-1.5",
            };
            page.view("form-head", class, |page| {
                let class = "text-xs font-semibold text-fg-muted";
                page.text("form-title", "Reminder", class);
                let props = [
                    val("label", "Done"),
                    val("variant", "ghost"),
                    val("size", "sm"),
                ];
                page.put("button", "do-back", &props);
            });
            let wide = [
                val("events", "input,change"),
                val("class", "w-full shrink-0"),
            ];
            field(page, "title", text("title", &todo.title), "Title", &wide);
            let notes = [
                val("events", "input,change"),
                val("class", "w-full shrink-0"),
                flag("multiline"),
                flag("grow"),
                val("rows", "3"),
            ];
            field(
                page,
                "notes",
                text("notes", &details.notes),
                "Notes",
                &notes,
            );
            row(page, "due", "Due", &|page| {
                let day = todo.due.map(|(due, _)| words::long_day(due.date()));
                field(page, "day", &day.unwrap_or_default(), "Date", &short);
                let time = todo.due.filter(|(_, is_all_day)| !is_all_day);
                let time = time.map(|(due, _)| due.strftime("%H:%M").to_string());
                let narrow = [
                    val("events", "change"),
                    val("class", "w-[72px] shrink-0"),
                    val("spelling", "off"),
                ];
                field(page, "time", &time.unwrap_or_default(), "Time", &narrow);
            });
            if let Some((_, is_all_day)) = todo.due {
                let (every, end) = words::split_rule(&todo.repeat);
                row(page, "repeat", "Repeat", &|page| {
                    let rules = words::RULES.iter();
                    let at = rules.clone().position(|(rule, _)| *rule == every);
                    let names = rules.enumerate();
                    let names = names.map(|(i, (_, label))| (i.to_string(), (*label).to_owned()));
                    let mut options: Vec<_> = names.collect();
                    if at.is_none() {
                        options.push((options.len().to_string(), words::rule(&every)));
                    }
                    let at = at.unwrap_or(words::RULES.len()).to_string();
                    choice(page, "select", "repeat", &options, &at);
                });
                if !every.is_empty() {
                    row(page, "until", "Until", &|page| {
                        field(page, "until", &end, "Date or “5 times”", &short);
                    });
                }
                if !is_waiting {
                    row(page, "remind", "Remind", &|page| {
                        let now = match &*details.remind {
                            "" => "none",
                            now => now,
                        };
                        let all = words::alarms(is_all_day).iter();
                        let all = all.map(|(minutes, label)| match *minutes {
                            "" => ("none", *label),
                            minutes => (minutes, *label),
                        });
                        let mut options: Vec<_> = all.map(owned).collect();
                        if !options.iter().any(|o| o.0 == now) {
                            options.push(owned((now, "Custom")));
                        }
                        choice(page, "select", "remind", &options, now);
                    });
                }
            }
            row(page, "priority", "Priority", &|page| {
                let all = words::PRIORITIES.iter().map(|(name, label, marks)| {
                    let label = if marks.is_empty() { label } else { marks };
                    owned((*name, *label))
                });
                let now = match &*todo.priority {
                    "" => "none",
                    now => now,
                };
                choice(page, "segmented", "priority", &all.collect::<Vec<_>>(), now);
            });
            row(page, "flag", "Flag", &|page| {
                let mut props = vec![
                    val("checked", todo.is_flagged.to_string()),
                    val("events", "change"),
                ];
                flag_if(&mut props, "disabled", is_locked);
                page.put("switch", &format!("{start}-flag"), &props);
            });
            row(page, "tags", "Tags", &|page| {
                field(page, "tags", &todo.tags.join(", "), "home, garden", &short);
            });
            row(page, "list", "List", &|page| {
                let own = reminders.lists.iter();
                let own = own.filter(|l| !l.is_read_only || l.id == todo.list);
                let own: Vec<_> = own.map(|l| (l.id.clone(), l.label.clone())).collect();
                choice(page, "select", "list", &own, &todo.list);
            });
            let link = [&wide[..], &[val("spelling", "off")]].concat();
            field(page, "url", text("url", &details.url), "Link", &link);
            if is_locked {
                return;
            }
            let class = "w-full shrink-0 flex-row gap-2";
            page.view("form-end", class, |page| {
                for (name, label) in [("part", "Add Subtask"), ("delete", "Delete")] {
                    let props = [val("label", label), val("class", "flex-1")];
                    page.put("button", &format!("do-form-{name}"), &props);
                }
            });
        });
    })
}

// -- Menus ----------------------------------------------------------------------

/// The list that is shown, if it is one
fn place_list(reminders: &Reminders) -> Option<&List> {
    match &reminders.place {
        Place::List(id) => reminders.list(id),
        _ => None,
    }
}

/// Whether something can be done now
pub fn can(reminders: &Reminders, name: &str) -> bool {
    let chosen = reminders.chosen();
    let can_change = chosen.is_some_and(|t| !reminders.is_locked(t));
    let is_there = reminders.service.is_some();
    match name.split_once('-').map_or(name, |(first, _)| first) {
        "part" | "done" | "flag" | "delete" | "due" | "priority" | "to" => can_change,
        "info" | "share" => chosen.is_some(),
        "outdent" => can_change && chosen.is_some_and(|t| !t.parent.is_empty()),
        "up" | "down" | "indent" => can_change && reminders.is_arrangeable(),
        "list" => {
            let own = place_list(reminders);
            own.is_some_and(|l| !l.is_read_only)
        }
        "newlist" | "import" | "undo" | "redo" => is_there,
        _ => true,
    }
}

/// Whether an item has a mark, if it is one that can have it
fn mark(reminders: &Reminders, name: &str) -> Option<(&'static str, bool)> {
    let chosen = reminders.chosen();
    let sort = |sort: Sort| Some(("radio", reminders.sort == sort));
    match name {
        "done" => Some(("checkbox", chosen.is_some_and(|t| t.is_done))),
        "flag" => Some(("checkbox", chosen.is_some_and(|t| t.is_flagged))),
        "completed" => Some(("checkbox", reminders.shows_done)),
        _ => sort(Sort::of(name.strip_prefix("sort-")?)),
    }
}

/// `start` is in all IDs, as the same can be in several menus.
fn items(reminders: &Reminders, start: &str, title: &str, items: &[Item], page: &mut Page) {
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
        flag_if(&mut props, "disabled", !can(reminders, name));
        if let Some((kind, is_on)) = mark(reminders, name) {
            props.push(val("type", kind));
            flag_if(&mut props, "checked", is_on);
        }
        let inside = choices(reminders, name);
        if inside.is_empty() {
            page.put("menu-item", &id, &props);
            continue;
        }
        page.put_with("menu-item", &id, &props, |page| {
            for (name, label, is_on) in inside {
                let mut props = vec![val("label", label)];
                if let Some(is_on) = is_on {
                    props.push(val("type", "radio"));
                    flag_if(&mut props, "checked", is_on);
                }
                page.put("menu-item", &format!("{id}-{name}"), &props);
            }
        });
    }
}

/// What is in the menu of an item, with marks
fn choices(reminders: &Reminders, name: &str) -> Vec<(String, String, Option<bool>)> {
    let chosen = reminders.chosen();
    let list = place_list(reminders);
    match name {
        "due" => {
            let all = DUES.iter();
            all.map(|(n, label)| ((*n).into(), (*label).into(), None))
                .collect()
        }
        "priority" => {
            let now = chosen.map_or("", |t| &*t.priority);
            let now = if now.is_empty() { "none" } else { now };
            let all = words::PRIORITIES.iter();
            all.map(|(n, label, _)| ((*n).into(), (*label).into(), Some(*n == now)))
                .collect()
        }
        "to" => {
            let all = reminders.lists.iter().enumerate();
            let all = all.filter(|(_, l)| !l.is_read_only);
            let is_own = |l: &List| chosen.is_some_and(|t| t.list == l.id);
            all.map(|(i, l)| (i.to_string(), l.label.clone(), Some(is_own(l))))
                .collect()
        }
        "list-color" => {
            let now = list.map_or("", |l| l.color.trim_start_matches('#'));
            let all = COLORS.iter();
            all.map(|(color, label)| {
                let is_it = now.eq_ignore_ascii_case(color);
                ((*color).into(), (*label).into(), Some(is_it))
            })
            .collect()
        }
        "list-icon" => {
            let now = list.map_or("", icon_of);
            let all = ICONS.iter().enumerate();
            all.map(|(i, (icon, label))| (i.to_string(), (*label).into(), Some(*icon == now)))
                .collect()
        }
        _ => Vec::new(),
    }
}

fn titles(reminders: &Reminders) -> Vec<Part> {
    let menus = MENUS.iter().map(|(title, all)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with("menu-item", id, &byo_kit::bar::title(title), |page| {
                items(reminders, "menu", title, all, page);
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

pub fn todo_menu(reminders: &Reminders, event: &[Prop], page: &mut Page) {
    page.put_with("popup", "popup", &at(event), |page| {
        items(reminders, "pop", "todo", &FOR_TODO, page);
    });
}

pub fn list_menu(reminders: &Reminders, event: &[Prop], page: &mut Page) {
    let (title, all) = MENUS[3];
    page.put_with("popup", "popup", &at(event), |page| {
        items(reminders, "pop", title, all, page);
    });
}

/// What is at the pointer while someone drags a reminder
pub fn dragged(id: &str, title: &str, seat: &str, page: &mut Page) {
    let mut props = vec![
        val("types", TEXT),
        val("actions", "move,copy"),
        val("x", "10"),
        val("y", "10"),
    ];
    props.extend((!seat.is_empty()).then(|| val("seat", seat)));
    page.put_with("drag", id, &props, |page| {
        let class = "flex-row items-center gap-2 px-2 py-1 rounded-lg bg-raised border \
                     border-line shadow-lg";
        page.view(&format!("{id}-box"), class, |page| {
            let name = "sf:circle fd:emblem-default";
            icon(&format!("{id}-icon"), name, "16", "", page);
            let class = "text-sm text-fg whitespace-nowrap";
            page.text(&format!("{id}-text"), &shorten(title, 30), class);
        });
    });
}

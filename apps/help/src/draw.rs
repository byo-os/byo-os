//! What the window looks like.

use std::collections::HashMap;

use byo::Prop;
use byo_kit::empty::{Empty, MIDDLE};
use byo_kit::markdown::{BOLD, CODE, ITALIC, Rich, STRIKE};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, cut, flag_if};
use byo_kit::split::{self, Panes, Route};
use byo_kit::{tr, tr_later, tr_now, trc, trc_later, trn};

use crate::content::{Found, Kind, Piece};
use crate::manual::PARTS;
use crate::place::Place;
use crate::search::Row;
use crate::{APP, App, Document, Side, Stage, WEB};

/// Narrower windows have either the topics or a page.
pub const NARROW: f64 = 640.0;
const SIDE: f64 = 240.0;

/// How far a column of a terminal moves something to the right, in pixels, and how many of them count
pub const COLUMN: usize = 6;
pub const COLUMNS: usize = 30;

/// Lines of tables that are longer than this are cut. Nobody could read them.
pub const ROWS: usize = 500;

pub const MANUAL: &str = "sf:doc.plaintext fd:text-x-generic";
const NO_ICON: &str = "sf:questionmark.circle fd:help-contents";

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
pub const MENUS: [(&str, &[Item]); 4] = [
    (
        trc_later!("menu", "File"),
        &[("close", tr_later!("Close"), "Ctrl+W")],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            ("copy-page", tr_later!("Copy Page"), "Ctrl+Shift+C"),
            ("-", "", ""),
            ("find", tr_later!("Find…"), "Ctrl+F"),
            ("find-next", tr_later!("Find Next"), "Ctrl+G"),
            ("find-previous", tr_later!("Find Previous"), "Ctrl+Shift+G"),
            ("search", tr_later!("Search All Topics"), "Ctrl+Alt+F"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[("toolbar", tr_later!("Customize Toolbar…"), "")],
    ),
    (
        trc_later!("menu", "Go"),
        &[
            ("previous", tr_later!("Back"), "Alt+Left"),
            ("next", tr_later!("Forward"), "Alt+Right"),
            ("-", "", ""),
            // Translators: Goes to the first page of the help
            ("home", tr_later!("Welcome"), "Alt+Home"),
        ],
    ),
];

/// What the pieces of a page depend on
#[derive(Debug, Clone, PartialEq, Default)]
struct Key {
    number: u64,
    shown: usize,
    found: Vec<Found>,
    at: Option<usize>,
    is_ready: bool,
}

/// What was drawn before, so that only what is different is sent
#[derive(Default)]
pub struct Look {
    patches: HashMap<String, Vec<u8>>,
    bar: Parts,
    top: Parts,
    side: Parts,
    finder: Parts,
    stage: Parts,
    pieces: Parts,
    key: Key,
    rows: Parts,
    /// The list that the rows are in
    list: String,
}

impl Look {
    fn patch(&mut self, kind: &str, id: &str, props: &[Prop], page: &mut Page) {
        let mut new = Page::new(());
        new.patch(kind, id, props);
        if self.patches.get(id) != Some(&new.commands) {
            page.commands.extend(&new.commands);
            self.patches.insert(id.to_owned(), new.commands);
        }
    }
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr!("Help")),
        val("app-id", APP),
        val("width", "940"),
        val("height", "680"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "360"),
        val("min-height", "320"),
    ];
    let body = byo_kit::page::window("row", "keydown,resize");
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let side = |page: &mut Page| {
                split::phone_bar(page, "w", tr!("Help"));
                page.view("side-top", split::ABOVE_LIST, |_| ());
                let list = [val("count", "0"), val("class", "w-full flex-1 min-h-0")];
                page.put("source-list", "topics", &list);
            };
            split::split_at(page, APP, SIDE as u32, Route::At("/"), side, |page| {
                page.view("right", "w-full flex-1 min-h-0 flex-col", |page| {
                    let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0";
                    let bar = [val("name", APP), val("window", "w"), val("class", class)];
                    page.put("toolbar", "bar", &bar);
                    page.view("finder", "w-full flex-col shrink-0", |_| ());
                    page.view("stage", "w-full flex-1 min-h-0 flex-col", |_| ());
                });
            });
        });
    });
    page.put_with("menu", "menus", &[val("window", "w")], |page| {
        for (title, items) in MENUS {
            let props = byo_kit::bar::title(byo_kit::here!(), title);
            page.put_with("menu-item", &format!("title-{title}"), &props, |page| {
                for (i, (name, label, keys)) in items.iter().enumerate() {
                    if *name == "-" {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("line-{title}-{i}"), &line);
                        continue;
                    }
                    let mut props = vec![val("label", *label)];
                    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                    props.extend(byo_kit::bar::standard(title, name));
                    page.put("menu-item", &format!("menu-{name}"), &props);
                }
            });
        }
    });
}

pub fn all(look: &mut Look, app: &App, page: &mut Page) {
    let (has_side, has_stage) = match app.is_narrow() {
        true => (!app.is_in_page, app.is_in_page),
        false => (true, true),
    };
    let panes = Panes::of(has_side, has_stage);
    split::show(page, panes);
    split::go(page, &app.route());
    // While it slides away, it stays as it was.
    if panes != Panes::Sidebar {
        let new = split::with_toggle(bar(app, has_side), panes);
        look.bar.update_in("toolbar", "bar", new, page);
    }
    let has_page = app.document().is_some();
    let can = [
        ("copy-page", has_page),
        ("find", has_page),
        ("find-next", app.finder.is_some()),
        ("find-previous", app.finder.is_some()),
        ("previous", app.history.can_go(-1)),
        ("next", app.history.can_go(1)),
    ];
    for (name, can) in can {
        let props = match can {
            true => Prop::remove("disabled"),
            false => flag("disabled"),
        };
        look.patch("menu-item", &format!("menu-{name}"), &[props], page);
    }
    look.top.update("side-top", top(app), page);
    side(look, app, page);
    look.finder.update("finder", finder(app), page);
    stage(look, app, page);
}

// -- Around the page ------------------------------------------------------------

fn bar(app: &App, has_side: bool) -> Vec<Part> {
    let button = |page: &mut Page, name: &str, icon: &str, label: &str, can: bool| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", !can);
        page.put("button", &format!("do-{name}"), &props);
    };
    let mut all = Vec::new();
    if !has_side {
        all.push(Part::new("button", "do-topics", |_, page| {
            button(
                page,
                "topics",
                "sf:sidebar.left fd:sidebar-show",
                tr!("Topics"),
                true,
            );
        }));
    }
    all.push(Part::new("button-group", "steps", |id, page| {
        let props = [val("label", trc!("menu", "Go")), flag("separators")];
        page.put_with("button-group", id, &props, |page| {
            let (back, next) = (app.history.can_go(-1), app.history.can_go(1));
            button(
                page,
                "previous",
                "sf:chevron.left fd:go-previous",
                tr!("Back"),
                back,
            );
            button(
                page,
                "next",
                "sf:chevron.right fd:go-next",
                tr!("Forward"),
                next,
            );
        });
    }));
    let (title, note) = app.title();
    all.push(Part::new("toolbar-item", "names", |id, page| {
        let props = [
            val("name", "title"),
            val("label", tr!("Title")),
            val("min-width", "90"),
            val("class", "flex-col items-start px-1"),
            flag("flexible"),
            flag("always"),
        ];
        page.put_with("toolbar-item", id, &props, |page| {
            page.text("name", &title, "text-sm font-semibold text-fg truncate");
            if !note.is_empty() {
                page.text("note", &note, "text-xs text-fg-muted truncate");
            }
        });
    }));
    let contents = app.document().map_or(String::new(), contents);
    if !contents.is_empty() {
        all.push(Part::new("toolbar-item", "contents-item", |id, page| {
            let props = [
                val("name", "contents"),
                // Translators: The table of contents
                val("label", tr!("Contents")),
                val("priority", "-1"),
            ];
            page.put_with("toolbar-item", id, &props, |page| {
                let props = [
                    val("options", contents),
                    val("value", ""),
                    // Translators: The table of contents
                    val("placeholder", tr!("Contents")),
                    val("variant", "bubble"),
                    val("class", "w-40"),
                ];
                page.put("select", "contents", &props);
            });
        }));
    }
    let can_find = app.document().is_some();
    all.push(Part::new("button", "do-find", |_, page| {
        let icon = "sf:text.magnifyingglass fd:edit-find";
        button(page, "find", icon, tr!("Find…"), can_find);
    }));
    all
}

/// The headings, as options with their places. A page that is short enough to see all of it has none.
fn contents(document: &Document) -> String {
    let headings = document.pieces.iter().enumerate();
    let headings = headings.filter_map(|(i, piece)| Some((i, piece.heading()?)));
    let headings: Vec<_> = headings.filter(|(_, (level, _))| *level < 4).collect();
    let has_parts = headings.len() <= 40;
    let shown = headings
        .iter()
        .filter(|(_, (level, _))| has_parts || *level < 3);
    let shown: Vec<_> = shown
        .map(|(i, (level, text))| {
            let space = if *level > 2 { "\u{2003}" } else { "" };
            format!("{i}={space}{}", cut(&text.replace('\n', " "), 60))
        })
        .collect();
    match shown.len() > 2 {
        true => shown.join("\n"),
        false => String::new(),
    }
}

fn top(app: &App) -> Vec<Part> {
    let find = Part::new("text-field", "search", |id, page| {
        let props = [
            val("placeholder", tr!("Search")),
            val("purpose", "search"),
            val("value", &*app.text),
            val("spelling", "off"),
            val("events", "input,change"),
            val("variant", "bubble"),
            val("class", "w-full"),
        ];
        page.put("text-field", id, &props);
    });
    vec![split::search_row(find)]
}

fn side(look: &mut Look, app: &App, page: &mut Page) {
    let rows = app.side();
    let here = app.history.here().map(|v| &v.place);
    let place = |row: &Side| match row {
        Side::Heading(_) => None,
        Side::Topic(i) => Some(Place::Topic(app.topics[*i].name.clone())),
        Side::Part(part, _) => Some(Place::Part(*part)),
        Side::NoManual => Some(Place::NoManual),
    };
    // A page of the manual is in one of its parts.
    let part = match here {
        Some(Place::Page(name)) => name.section.chars().next().map(Place::Part),
        _ => None,
    };
    let here = part.as_ref().or(here).filter(|_| !app.is_searching);
    let at = rows
        .iter()
        .position(|row| here.is_some() && place(row).as_ref() == here);
    let items = rows.iter().enumerate().map(|(i, row)| {
        let mut props = vec![val("index", i.to_string())];
        let id = match row {
            Side::Heading(label) => {
                props.extend([val("label", tr_now!(label)), flag("heading")]);
                format!("topic-title-{label}")
            }
            Side::Topic(at) => {
                let topic = &app.topics[*at];
                props.extend([val("label", &*topic.title), val("icon", icon(&topic.icon))]);
                format!("topic-{}", topic.name)
            }
            Side::Part(part, count) => {
                let (_, label, icon) = PARTS.iter().find(|(p, ..)| p == part).unwrap_or(&PARTS[0]);
                props.extend([val("label", *label), val("icon", *icon)]);
                props.push(val("count", count.to_string()));
                format!("topic-part-{part}")
            }
            Side::NoManual => {
                props.extend([val("label", tr!("Manual Pages")), val("icon", MANUAL)]);
                "topic-no-manual".to_owned()
            }
        };
        // The names of files can have anything in them.
        let id: String = id.replace(|c: char| !c.is_ascii_alphanumeric() && c != '-', "_");
        Part::new("source-item", id, |id, page| {
            page.put("source-item", id, &props)
        })
    });
    let items = items.collect();
    let props = [
        val("count", rows.len().to_string()),
        val("selected", at.map_or(String::new(), |i| i.to_string())),
    ];
    look.patch("source-list", "topics", &props, page);
    look.side.update_in("source-list", "topics", items, page);
}

fn icon(name: &str) -> String {
    match name {
        "" => NO_ICON.to_owned(),
        // Names of apps, which not all sets of icons have
        name if !name.contains(':') => format!("fd:{name} {NO_ICON}"),
        name => name.to_owned(),
    }
}

/// The bar to find something in the page with
fn finder(app: &App) -> Vec<Part> {
    let Some(finder) = &app.finder else {
        return Vec::new();
    };
    let count = match (finder.text.trim().is_empty(), finder.total, finder.at) {
        (true, ..) => String::new(),
        (_, 0, _) => tr!("Not found").to_owned(),
        (_, all, Some(at)) => tr!("{number} of {total}", number = at + 1, total = all),
        (_, all, None) => trn!("{count} found", "{count} found", all),
    };
    let can = finder.total > 0;
    let row = Part::new("view", "find-row", |id, page| {
        let class = "w-full flex-row items-center gap-2 px-4 py-1.5 border-b border-line-faint";
        page.view(id, class, |page| {
            let props = [
                val("default-value", ""),
                val("placeholder", tr!("Find on this page")),
                val("spelling", "off"),
                val("events", "input,change"),
                val("class", "flex-1 min-w-0 max-w-xs"),
            ];
            page.put("text-field", "find", &props);
            page.text(
                "found",
                &count,
                "text-xs text-fg-muted flex-1 min-w-0 truncate",
            );
            let button = |page: &mut Page, name: &str, what: Prop, label: &str, can: bool| {
                let mut props = vec![
                    val("label", label),
                    what,
                    val("variant", "bubble"),
                    val("size", "sm"),
                ];
                flag_if(&mut props, "disabled", !can);
                page.put("button", &format!("do-{name}"), &props);
            };
            let up = val("icon", "sf:chevron.up fd:go-up");
            button(page, "find-previous", up, tr!("Previous"), can);
            let down = val("icon", "sf:chevron.down fd:go-down");
            button(page, "find-next", down, tr!("Next"), can);
            button(page, "find-end", val("sign", "close"), tr!("Done"), true);
        });
    });
    vec![row]
}

// -- What is shown --------------------------------------------------------------

fn stage(look: &mut Look, app: &App, page: &mut Page) {
    let stage = app.stage();
    let list = match stage {
        Stage::List(rows) if !rows.is_empty() => app.list(),
        _ => String::new(),
    };
    let part = match stage {
        Stage::Page(_) if app.has_engine => web_view(app),
        Stage::Page(document) => place_for(app.number, document),
        Stage::List(rows) if rows.is_empty() => match app.is_searching {
            true => {
                let title = tr!("No results for “{text}”", text = cut(app.text.trim(), 40));
                Empty::new(title).part("empty")
            }
            false => Empty::new(tr!("No Pages")).part("empty"),
        },
        Stage::List(rows) => Part::new("list-view", &*list, |id, page| {
            let props = [
                val("count", rows.len().to_string()),
                val("item-height", "46"),
                val("tap", "open"),
                val("class", "w-full flex-1 min-h-0"),
            ];
            page.put("list-view", id, &props);
        }),
        Stage::Loading => Empty::line(tr!("Loading…")).part("empty"),
        Stage::Nothing(title, note) => {
            let mut empty = Empty::new(title).note(note);
            if app.can_retry() {
                empty = empty.button("do-again", tr!("Try Again"), "primary");
            }
            empty.part("empty")
        }
        Stage::Install => Part::new("view", "install", |id, page| {
            page.view(id, MIDDLE, |page| app.installer.shown().draw("", page));
        }),
    };
    if look.list != list {
        // The items go with the list that they are in.
        look.rows.clear();
        look.list.clone_from(&list);
    }
    let key = match stage {
        Stage::Page(_) if !app.has_engine => Key {
            number: app.number,
            shown: app.shown,
            found: app.finder.as_ref().map_or(Vec::new(), |f| f.all.clone()),
            at: app.finder.as_ref().and_then(|f| f.at),
            is_ready: app.is_ready,
        },
        _ => Key::default(),
    };
    if look.key.number != key.number {
        look.pieces.clear();
    }
    look.stage.update("stage", vec![part], page);
    match stage {
        Stage::Page(document) if !app.has_engine && look.key != key => {
            let pieces = document.pieces.iter().enumerate().take(key.shown);
            let pieces = pieces.map(|(i, piece)| draw(app, &key, i, piece)).collect();
            look.pieces
                .update(&format!("lines-{}", app.number), pieces, page);
        }
        Stage::List(rows) if !rows.is_empty() => {
            let range = app.range.0.min(rows.len())..app.range.1.min(rows.len());
            let items = range.map(|i| item(i, &rows[i], &list)).collect();
            look.rows.update_in("list-view", &list, items, page);
        }
        _ => {}
    }
    look.key = key;
}

fn item(index: usize, row: &Row, list: &str) -> Part {
    Part::new("list-item", format!("{list}-{index}"), |id, page| {
        let props = [
            val("index", index.to_string()),
            val("class", "w-full h-full"),
        ];
        page.put_with("list-item", id, &props, |page| {
            let props = [
                val("class", "w-full h-full flex-row items-center gap-3 px-3"),
                val("events", "click"),
                val("cursor", "pointer"),
            ];
            page.put_with("view", &format!("open-{index}"), &props, |page| {
                let icon = match row.is_manual {
                    true => MANUAL.to_owned(),
                    false => icon(&row.icon),
                };
                let props = [
                    val("name", icon),
                    val("size", "24"),
                    val("class", "shrink-0"),
                ];
                page.put("icon", &format!("{id}-icon"), &props);
                page.view(&format!("{id}-texts"), "flex-1 min-w-0 flex-col", |page| {
                    let class = "text-sm skin-list-label truncate w-full";
                    page.text(&format!("{id}-title"), &row.title, class);
                    if !row.note.is_empty() {
                        let class = "text-xs skin-list-detail-label truncate w-full";
                        page.text(&format!("{id}-note"), &row.note, class);
                    }
                });
                page.row_sign(&format!("{id}-sign"), false);
            });
        });
    })
}

/// The page in the engine of the browser
fn web_view(app: &App) -> Part {
    Part::new("view", "web-place", |id, page| {
        let place = [
            val("class", "w-full flex-1 min-h-0 flex-col"),
            // The toolbar is above it, not on top, so the scroll bar needs no space for it.
            val("safe-area", "0 inherit inherit"),
        ];
        page.put_with("view", id, &place, |page| {
            let props = [
                val("html", &*app.html),
                val("window", "w"),
                val("app-name", tr!("Help")),
                val("app-id", APP),
                val("own-keys", own_keys()),
                val("events", "state,link,scroll,found,key"),
                val(
                    "class",
                    "w-full flex-1 min-h-0 overflow-clip rounded-ee-concentric skin-document",
                ),
            ];
            page.put("web-view", WEB, &props);
        });
    })
}

/// The keys of the menus, and what else has a meaning here, so that the page doesn't take them
fn own_keys() -> String {
    let items = MENUS.iter().flat_map(|(_, items)| items.iter());
    let keys = items.map(|(_, _, keys)| *keys).filter(|k| !k.is_empty());
    keys.collect::<Vec<_>>().join(" ")
}

/// What a page is in, with its title. Each has a number of its own, so that it starts at its top.
fn place_for(number: u64, document: &Document) -> Part {
    let id = format!("page-{number}");
    Part::new("scroll-view", format!("{id}-scroll"), |scroll, page| {
        let props = [
            val(
                "class",
                "w-full flex-1 min-h-0 flex-col items-center px-8 pt-2 pb-safe-or-10 rounded-ee-concentric skin-document",
            ),
            val("events", "scroll,resize"),
        ];
        page.put_with("scroll-view", scroll, &props, |page| {
            page.view(
                &format!("{id}-width"),
                "w-full max-w-3xl flex-col",
                |page| {
                    let class = "w-full flex-row items-center gap-4 pb-1";
                    page.view(&format!("{id}-top"), class, |page| {
                        if !document.icon.is_empty() {
                            let props = [
                                val("name", icon(&document.icon)),
                                val("size", "48"),
                                val("class", "shrink-0"),
                            ];
                            page.put("icon", &format!("{id}-icon"), &props);
                        }
                        page.view(&format!("{id}-names"), "flex-1 min-w-0 flex-col", |page| {
                            let class = "text-2xl font-semibold text-fg w-full break-words";
                            page.text(&format!("{id}-title"), &document.title, class);
                            if !document.note.is_empty() {
                                let class = "text-sm text-fg-muted w-full";
                                page.text(&format!("{id}-note"), &document.note, class);
                            }
                        });
                    });
                    page.view(&format!("lines-{number}"), "w-full flex-col", |_| ());
                },
            );
        });
    })
}

fn spans(app: &App, rich: &Rich) -> String {
    let look = |(range, style): &(std::ops::Range<usize>, u8)| {
        let names = [
            (BOLD, "font-semibold"),
            (ITALIC, "italic"),
            (CODE, "font-mono"),
            (STRIKE, "line-through"),
        ];
        let names = names.iter().filter(|(s, _)| s & style != 0);
        let names: Vec<&str> = names.map(|(_, name)| *name).collect();
        let names = names.join(" ");
        (!names.is_empty()).then(|| format!("{}-{} {names}", range.start, range.end))
    };
    let mut all: Vec<_> = rich.spans.iter().filter_map(look).collect();
    let links = rich
        .links
        .iter()
        .filter(|(_, address)| app.can_open(address));
    all.extend(links.map(|(range, _)| format!("{}-{} text-accent", range.start, range.end)));
    all.join(", ")
}

struct Drawing<'a> {
    app: &'a App,
    key: &'a Key,
    piece: usize,
    /// How many texts there were in it
    next: usize,
}

impl Drawing<'_> {
    /// A text in a view that can be clicked if there are links in it
    fn rich(&mut self, rich: &Rich, class: &str, page: &mut Page) {
        let n = self.next;
        self.next += 1;
        let place = format!("{}-{}-{n}", self.key.number, self.piece);
        let mut around = vec![val("class", "flex-1 min-w-0 flex-col")];
        if rich
            .links
            .iter()
            .any(|(_, address)| self.app.can_open(address))
        {
            around.push(val("events", "click"));
        }
        let marks = self.key.found.iter().enumerate();
        let marks = marks.filter(|(_, f)| f.piece == self.piece && f.text == n);
        let marks = marks.map(|(i, found)| {
            let color = match self.key.at == Some(i) {
                true => "bg-warning/70",
                false => "bg-warning/25",
            };
            format!("{}-{} {color}", found.range.start, found.range.end)
        });
        let marks = marks.collect::<Vec<_>>().join(", ");
        page.put_with("view", &format!("prose-{place}"), &around, |page| {
            let class = format!("{class} w-full break-words");
            let mut props = vec![val("content", &*rich.text), val("class", class)];
            let spans = spans(self.app, rich);
            props.extend((!spans.is_empty()).then(|| val("spans", spans)));
            props.extend((!marks.is_empty()).then(|| val("marks", marks)));
            page.put("text", &format!("text-{place}"), &props);
        });
    }
}

fn draw(app: &App, key: &Key, index: usize, piece: &Piece) -> Part {
    const BODY: &str = "text-sm text-fg";
    let mut drawing = Drawing {
        app,
        key,
        piece: index,
        next: 0,
    };
    Part::new(
        "view",
        format!("piece-{}-{index}", key.number),
        |id, page| {
            let space = match (&piece.kind, piece.is_tight) {
                (_, true) => "pt-1",
                (Kind::Heading(..), _) => "pt-6",
                _ => "pt-3",
            };
            let left = piece.indent.min(COLUMNS) * COLUMN;
            let class = format!("w-full flex-row shrink-0 {space} ps-[{left}px]");
            page.view(id, &class, |page| match &piece.kind {
            Kind::Text(rich) => drawing.rich(rich, BODY, page),
            Kind::Heading(level, rich) => {
                let class = match level {
                    0..=2 => "text-lg font-semibold text-fg",
                    _ => "text-base font-semibold text-fg",
                };
                drawing.rich(rich, class, page);
            }
            Kind::Quote(rich) => {
                let class = "w-full flex-row ps-3 border-s-2 border-accent";
                page.view(&format!("{id}-in"), class, |page| {
                    drawing.rich(rich, BODY, page);
                });
            }
            Kind::Item(sign, rich) => {
                let class = "w-6 shrink-0 text-sm text-fg-muted";
                page.text(&format!("{id}-sign"), sign, class);
                drawing.rich(rich, BODY, page);
            }
            Kind::Fixed(rich) => {
                let class = "w-full flex-row rounded-card bg-control/50 px-3 py-2";
                page.view(&format!("{id}-in"), class, |page| {
                    drawing.rich(rich, "text-xs font-mono text-fg", page);
                });
            }
            Kind::Table(rows) => {
                let class =
                    "w-full flex-col rounded-card border border-line-faint bg-raised overflow-clip";
                page.view(&format!("{id}-in"), class, |page| {
                    for (i, row) in rows.iter().take(ROWS).enumerate() {
                        let class = match i {
                            0 => "w-full flex-row gap-3 px-3 py-1.5 bg-control/50",
                            _ => "w-full flex-row gap-3 px-3 py-1.5 border-t border-line-faint",
                        };
                        let text = match i {
                            0 => "text-sm font-semibold text-fg",
                            _ => BODY,
                        };
                        page.view(&format!("{id}-row-{i}"), class, |page| {
                            for cell in row {
                                drawing.rich(cell, text, page);
                            }
                        });
                    }
                });
            }
            Kind::Rule => page.view(&format!("{id}-line"), "w-full h-px bg-line", |_| ()),
        });
        },
    )
}

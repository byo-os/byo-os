//! What the main window looks like: feeds at the side, the articles of one, and one article, or the shelf with books.

use std::collections::HashMap;

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if};
use byo_kit::{share, split};

use super::{APP, App, Full, Step, Win};
use crate::feeds::{Choice, Key};
use crate::text::{self, Row};
use crate::{pictures, settings, words};

/// A `navigation-view` has only one of its two parts below that.
const NARROW: f64 = 672.0;
/// All three are next to each other from here on.
const WIDE: f64 = 900.0;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
pub type Entry = (&'static str, &'static str, &'static str);
const LINE: Entry = ("-", "", "");
pub const MENUS: [(&str, &[Entry]); 4] = [
    (
        "File",
        &[
            ("add", "Add Feed…", "Ctrl+N"),
            ("add-book", "Add Books…", "Ctrl+O"),
            LINE,
            ("import", "Import Feeds…", ""),
            ("export", "Export Feeds…", ""),
            LINE,
            ("share", "Share…", ""),
            ("settings", "Settings…", "Ctrl+,"),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    (
        "Edit",
        &[
            ("copy", "Copy", "Ctrl+C"),
            ("select-all", "Select All", "Ctrl+A"),
            LINE,
            ("find", "Find…", "Ctrl+F"),
        ],
    ),
    (
        "Article",
        &[
            ("next", "Next Article", "Ctrl+Alt+Down"),
            ("previous", "Previous Article", "Ctrl+Alt+Up"),
            LINE,
            ("read", "Mark as Read", "Ctrl+Shift+U"),
            ("save", "Save Article", "Ctrl+D"),
            ("mark-all", "Mark All as Read", "Ctrl+Shift+K"),
            LINE,
            ("full", "Show Full Text", "Ctrl+Shift+F"),
            ("browser", "Open in Browser", "Ctrl+Shift+O"),
            ("copy-link", "Copy Link", ""),
            LINE,
            ("speak", "Speak Text", ""),
        ],
    ),
    (
        "View",
        &[
            ("refresh", "Refresh", "Ctrl+R"),
            ("unread", "Show Only Unread", ""),
            LINE,
            ("larger", "Larger Text", "Ctrl+="),
            ("smaller", "Smaller Text", "Ctrl+-"),
            LINE,
            ("toolbar", "Customize Toolbar…", ""),
            ("fullscreen", "Enter Full Screen", "Ctrl+Alt+F"),
        ],
    ),
];

const FEED: &str = "sf:dot.radiowaves.up.forward fd:application-rss+xml";
const BOOK: &str = "sf:books.vertical fd:application-epub+zip";
const FOLDER: &str = "sf:folder fd:folder";
const ADD: &str = "sf:plus fd:list-add";

const ROW: usize = 84;

/// What the window got last, so that only what is different is sent
#[derive(Default)]
pub struct Drawn {
    props: HashMap<&'static str, Vec<Prop>>,
    bar: Parts,
    places: Parts,
    top: Parts,
    articles: Parts,
    middle: Parts,
    shelf: Parts,
    nothing: Parts,
    titles: Parts,
}

/// A row at the side
struct Place {
    choice: Option<Choice>,
    label: String,
    icon: &'static str,
    count: usize,
    level: usize,
}

fn navigation(name: &str, titles: (&str, &str), shows_side: bool, width: &str) -> Vec<Prop> {
    vec![
        val("toolbar", "bar-top"),
        val("title", titles.1),
        val("sidebar-title", titles.0),
        val("class", "w-full h-full"),
        val("showing", if shows_side { "sidebar" } else { "content" }),
        val("name", name),
        val("sidebar-width", width),
        flag("collapsible"),
    ]
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Reader"),
        val("app-id", APP),
        val("width", "1120"),
        val("height", "740"),
        val("min-width", "340"),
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
        flag("focusable"),
    ];
    let rest = [
        val("class", "w-full flex-1 min-h-0 flex-col"),
        // The toolbar is below the buttons of the window already.
        val("safe-area", "0 inherit inherit"),
        val("safe-corners", "0 0 inherit inherit"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0 border-b border-line-faint";
            let bar = [val("name", APP), val("window", "w"), val("class", class)];
            page.put("toolbar", "bar-top", &bar);
            page.put_with("view", "rest", &rest, |page| {
                let nav = navigation(APP, ("Reader", "Unread"), true, "220");
                page.put_with("navigation-view", "nav", &nav, |page| {
                    page.slot("sidebar", |page| {
                        page.view("side", "w-full h-full flex-col bg-raised rounded-bl-concentric", |page| {
                            let list = [val("class", "w-full flex-1 min-h-0")];
                            page.put("source-list", "places", &list);
                        });
                    });
                    page.view("stage", "w-full h-full flex-col", |page| {
                        page.view("feeds", "w-full h-full flex-col", inner);
                        page.put("view", "books", &[val("class", "hidden")]);
                    });
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

fn inner(page: &mut Page) {
    let nav = navigation("org.byo.Reader.Articles", ("Unread", ""), true, "320");
    page.put_with("navigation-view", "inner", &nav, |page| {
        page.slot("sidebar", |page| {
            let around = [
                val("class", "w-full h-full flex-col"),
                val("events", "pointerdown"),
            ];
            page.put_with("view", "list-area", &around, |page| {
                page.view("list-top", split::ABOVE_LIST, |_| ());
                let swipe = "read=Read,sf:envelope.open fd:mail-mark-read\nsave=Save,sf:bookmark fd:bookmark-new";
                let list = [
                    val("count", "0"),
                    val("item-height", ROW.to_string()),
                    val("class", "w-full flex-1 min-h-0"),
                    val("swipe", swipe),
                    flag("refreshes"),
                ];
                page.put("list-view", "articles", &list);
            });
        });
        page.view("middle", "w-full h-full flex-col", |_| ());
    });
}

// -- The sidebar ----------------------------------------------------------------------

fn places(app: &App) -> Vec<Place> {
    let today = words::today(app.now, &app.zone);
    let fixed = |choice: Choice, label: &str, icon| Place {
        count: match choice {
            Choice::Saved | Choice::Books => 0,
            _ => app.store.count(&choice, &today),
        },
        choice: Some(choice),
        label: label.into(),
        icon,
        level: 0,
    };
    let mut all = vec![
        fixed(Choice::Today, "Today", "sf:sun.max fd:view-calendar-day"),
        fixed(Choice::Unread, "Unread", "sf:tray fd:mail-unread"),
        fixed(Choice::Saved, "Saved", "sf:bookmark fd:user-bookmarks"),
        fixed(Choice::Books, "Books", BOOK),
    ];
    if app.store.subs().is_empty() {
        return all;
    }
    all.push(Place {
        choice: None,
        label: "Feeds".into(),
        icon: "",
        count: 0,
        level: 0,
    });
    let feeds = |folder: &str, level: usize| {
        let subs = app.store.in_folder(folder);
        let one = |s: &crate::feeds::Sub| Place {
            choice: Some(Choice::Feed(s.id.clone())),
            label: s.name().to_owned(),
            icon: FEED,
            count: app.store.unread(&s.id),
            level,
        };
        subs.into_iter().map(one).collect::<Vec<_>>()
    };
    for folder in app.store.folders() {
        let inside = feeds(&folder, 1);
        all.push(Place {
            label: folder.clone(),
            icon: FOLDER,
            count: inside.iter().map(|p| p.count).sum(),
            level: 0,
            choice: Some(Choice::Folder(folder.clone())),
        });
        if !app.is_folded(&folder) {
            all.extend(inside);
        }
    }
    all.extend(feeds("", 0));
    all
}

pub fn choice_at(app: &App, at: usize) -> Option<Choice> {
    places(app).into_iter().nth(at)?.choice
}

fn place(app: &mut App, i: usize, place: &Place) -> Part {
    let feed = match &place.choice {
        Some(Choice::Feed(id)) => app.store.sub(id),
        _ => None,
    };
    let has_trouble = feed.is_some_and(|s| !s.trouble.is_empty());
    let picture =
        feed.map(|s| format!("icon:{}", s.id))
            .and_then(|key| match app.pictures.get(&key) {
                pictures::State::Ready { prop, .. } => Some(prop),
                _ => None,
            });
    let folder = match &place.choice {
        Some(Choice::Folder(folder)) => Some(!app.is_folded(folder)),
        _ => None,
    };
    Part::new("source-item", format!("side-{i}"), |id, page| {
        let mut props = vec![val("index", i.to_string()), val("label", &*place.label)];
        if place.choice.is_none() {
            props.push(flag("heading"));
            return page.put("source-item", id, &props);
        }
        props.push(val("icon", place.icon));
        props.extend((place.count > 0).then(|| val("count", place.count.to_string())));
        props.extend((place.level > 0).then(|| val("level", place.level.to_string())));
        page.put_with("source-item", id, &props, |page| {
            if let Some(picture) = picture {
                page.slot("start", |page| {
                    let props = [
                        val("class", "w-4 h-4 shrink-0 rounded-sm pointer-events-none"),
                        picture,
                    ];
                    page.put("view", &format!("{id}-icon"), &props);
                });
            }
            let over = [
                val("class", "absolute inset-0"),
                val("events", "pointerdown"),
            ];
            page.put("view", &format!("{id}-in"), &over);
            if folder.is_some() || has_trouble {
                page.slot("end", |page| {
                    if has_trouble {
                        let sign = "sf:exclamationmark.triangle fd:dialog-warning";
                        icon(&format!("{id}-trouble"), sign, "14", page);
                    }
                    if folder.is_some() {
                        page.row_button(&format!("fold-{i}"), folder);
                    }
                });
            }
        });
    })
}

/// The menu of a feed, a folder or one of the lists at the side
pub fn choice_menu(app: &App, choice: &Choice) -> Vec<Row> {
    let mut rows = vec![Row::new("mark", "Mark All as Read")];
    match choice {
        Choice::Folder(_) => rows.extend([Row::Line, Row::new("rename", "Rename…")]),
        Choice::Feed(id) => {
            let Some(sub) = app.store.sub(id) else {
                return rows;
            };
            rows.extend([
                Row::Line,
                Row::new("rename", "Rename…"),
                Row::new("move", "Move to Folder…"),
                Row::can("take-out", "Remove from Folder", !sub.folder.is_empty()),
                Row::new("copy-address", "Copy Address"),
                Row::Line,
                Row::check("notify", "Notifications", "checkbox", sub.notifies),
                Row::check(
                    "all-images",
                    "Load All Images",
                    "checkbox",
                    sub.has_all_images,
                ),
                Row::Line,
                Row::new("remove", "Remove Feed…"),
            ]);
        }
        _ => {}
    }
    rows
}

pub fn article_menu(app: &App) -> Vec<Row> {
    let row = |name: &str| Row::can(name, &label(app, name), app.can(name));
    vec![
        row("read"),
        row("save"),
        Row::Line,
        row("browser"),
        row("copy-link"),
        row("share"),
        Row::Line,
        row("mark-all"),
    ]
}

/// What an item is called now
fn label(app: &App, name: &str) -> String {
    let article = app.shown.as_ref().and_then(|k| app.store.get(k));
    let label = match name {
        "read" if article.is_some_and(|a| a.is_read) => "Mark as Unread",
        "save" if article.is_some_and(|a| a.is_saved) => "Remove from Saved",
        "full" if app.full == Full::On => "Show Feed Text",
        "unread" if app.only_unread => "Show All Articles",
        "fullscreen" if app.is_full => "Exit Full Screen",
        _ => {
            let mut all = MENUS.iter().flat_map(|(_, entries)| entries.iter());
            all.find(|(n, ..)| *n == name).map_or("", |e| e.1)
        }
    };
    label.to_owned()
}

// -- All of it ----------------------------------------------------------------------------

fn title(app: &App) -> String {
    match &app.choice {
        Choice::Today => "Today".into(),
        Choice::Unread => "Unread".into(),
        Choice::Saved => "Saved".into(),
        Choice::Books => "Books".into(),
        Choice::Folder(name) => name.clone(),
        Choice::Feed(id) => app
            .store
            .sub(id)
            .map_or(String::new(), |s| s.name().to_owned()),
    }
}

impl Drawn {
    pub fn update(&mut self, app: &mut App, page: &mut Page) {
        let title = title(app);
        let is_books = app.choice == Choice::Books;
        let nav = navigation(
            APP,
            ("Reader", title.as_str()),
            app.step == Step::Side,
            "220",
        );
        self.patch("navigation-view", "nav", &nav, page);
        let source = app.shown.as_ref().and_then(|k| app.store.sub(&k.feed));
        let source = source.map_or("", |s| s.name());
        let inner = navigation(
            "org.byo.Reader.Articles",
            (title.as_str(), source),
            app.step < Step::Article,
            "320",
        );
        self.patch("navigation-view", "inner", &inner, page);
        self.bar.update_in("toolbar", "bar-top", toolbar(app), page);

        let places = places(app);
        let selected = places
            .iter()
            .position(|p| p.choice.as_ref() == Some(&app.choice));
        let list = [
            val("count", places.len().to_string()),
            val(
                "selected",
                selected.map_or(String::new(), |i| i.to_string()),
            ),
        ];
        self.patch("source-list", "places", &list, page);
        let rows = places
            .iter()
            .enumerate()
            .map(|(i, p)| place(app, i, p))
            .collect();
        self.places.update_in("source-list", "places", rows, page);

        for (id, is_hidden) in [("feeds", is_books), ("books", !is_books)] {
            // Without a place either, unlike with the flag.
            let class = if is_hidden {
                "hidden"
            } else {
                "w-full h-full flex-col"
            };
            self.patch("view", id, &[val("class", class)], page);
        }
        match is_books {
            true => self.shelf(app, page),
            false => self.feeds(app, page),
        }
        self.titles.update_in("menu", "bar", titles(app), page);
    }

    fn feeds(&mut self, app: &mut App, page: &mut Page) {
        self.top.update("list-top", vec![search(app)], page);
        let mut list = vec![
            val("count", app.list.len().to_string()),
            val(
                "selected",
                app.at().map_or(String::new(), |i| i.to_string()),
            ),
        ];
        list.push(if app.is_refreshing {
            flag("refreshing")
        } else {
            Prop::remove("refreshing")
        });
        self.patch("list-view", "articles", &list, page);
        let count = app.list.len();
        let range = app.range.0.min(count)..app.range.1.min(count);
        let rows = range.filter_map(|i| row(app, i, &app.list[i])).collect();
        self.articles.update_in("list-view", "articles", rows, page);
        let empty = empty(app);
        self.nothing
            .update("list-area", empty.into_iter().collect(), page);

        if app.shown.is_none() {
            if !self.middle.has("choose") {
                // The text goes with the view that it is in.
                app.article.forget();
            }
            let hint = Part::new("view", "choose", |id, page| {
                page.view(
                    id,
                    "w-full h-full flex-col items-center justify-center",
                    |page| {
                        page.text(
                            "choose-text",
                            "No Article Selected",
                            "text-sm text-fg-muted",
                        );
                    },
                );
            });
            return self.middle.update("middle", vec![hint], page);
        }
        let around = Part::new("view", "article", |id, page| {
            page.view(id, "w-full h-full flex-col", |_| ())
        });
        self.middle.update("middle", vec![around], page);
        let has_blocked = app.has_blocked();
        let head = head(app, has_blocked);
        let marks: Vec<_> = app.spoken_mark(Win::Main).into_iter().collect();
        let style = settings::style(&app.settings);
        app.article.draw(
            "article",
            &style,
            &marks,
            &mut app.pictures,
            (Some(head), None),
            page,
        );
    }

    fn shelf(&mut self, app: &mut App, page: &mut Page) {
        if app.shelf.is_empty() {
            let text = if app.is_scanning {
                "Looking for books…"
            } else {
                "No Books"
            };
            let nothing = nothing(
                "no-books",
                text,
                "Add EPUB books, or put them into the folder for books.",
                Some(("now-add-book", "Add Books…")),
            );
            return self.shelf.update("books", vec![nothing], page);
        }
        let count = app.shelf.len();
        let range = app.shelf_range.0.min(count)..app.shelf_range.1.min(count);
        let books: Vec<_> = range.map(|i| book(app, i)).collect();
        let grid = Part::new("grid-view", "shelf", |id, page| {
            let props = [
                val("class", "w-full flex-1 min-h-0 px-4 pt-3"),
                val("tap", "open"),
                val("item-width", "148"),
                val("item-height", "264"),
                val("count", count.to_string()),
            ];
            page.put_with("grid-view", id, &props, |page| {
                books.into_iter().for_each(|b| b.draw(page));
            });
        });
        self.shelf.update("books", vec![grid], page);
    }

    fn patch(&mut self, kind: &str, id: &'static str, props: &[Prop], page: &mut Page) {
        if self.props.get(id).is_none_or(|old| old != props) {
            page.patch(kind, id, props);
            self.props.insert(id, props.to_vec());
        }
    }
}

pub fn icon(id: &str, name: &str, size: &str, page: &mut Page) {
    let props = [
        val("name", name),
        val("size", size),
        val("class", "shrink-0 pointer-events-none"),
    ];
    page.put("icon", id, &props);
}

/// `variant` can be `primary`, `ghost` or nothing.
pub fn button(id: &str, label: &str, variant: &str, page: &mut Page) {
    let mut props = vec![val("label", label), val("class", "shrink-0")];
    props.extend((!variant.is_empty()).then(|| val("variant", variant)));
    page.put("button", id, &props);
}

/// Something in the middle, with a button if there is something to do
pub fn nothing(id: &str, text: &str, more: &str, action: Option<(&str, &str)>) -> Part {
    Part::new("view", id, |id, page| {
        let class = "w-full flex-1 flex-col items-center justify-center gap-3 p-6";
        page.view(id, class, |page| {
            page.text(&format!("{id}-text"), text, "text-sm text-fg text-center");
            if !more.is_empty() {
                page.text(
                    &format!("{id}-more"),
                    more,
                    "text-xs text-fg-muted text-center max-w-xs",
                );
            }
            if let Some((action, label)) = action {
                button(action, label, "", page);
            }
        });
    })
}

fn toolbar(app: &App) -> Vec<Part> {
    let button = |name: &str, icon: &str, is_on: bool| {
        let mut props = vec![
            val("name", name),
            val("label", label(app, name)),
            val("icon", icon),
        ];
        flag_if(&mut props, "disabled", !app.can(name));
        flag_if(&mut props, "selected", is_on);
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props)
        })
    };
    let is_narrow = app.width > 0.0 && app.width < NARROW;
    let has_all = app.width >= WIDE || app.width == 0.0;
    let mut all = Vec::new();
    if !is_narrow {
        all.push(split::toggle("nav"));
    }
    if app.choice == Choice::Books && !(is_narrow && app.step == Step::Side) {
        all.push(button("add-book", ADD, false));
        return all;
    }
    if !is_narrow || app.step == Step::Side {
        all.push(button("add", ADD, false));
    }
    if has_all || app.step < Step::Article {
        all.push(button(
            "refresh",
            "sf:arrow.clockwise fd:view-refresh",
            false,
        ));
        all.push(button(
            "mark-all",
            "sf:checkmark.circle fd:mail-mark-read",
            false,
        ));
    }
    all.push(Part::new("toolbar-space", "space", |id, page| {
        page.put("toolbar-space", id, &[flag("flexible")]);
    }));
    let article = app.shown.as_ref().and_then(|k| app.store.get(k));
    if let Some(article) = article.filter(|_| has_all || app.step == Step::Article) {
        let read = if article.is_read {
            "sf:envelope.open fd:mail-mark-unread"
        } else {
            "sf:envelope.badge fd:mail-mark-read"
        };
        all.push(button("read", read, false));
        all.push(button(
            "save",
            "sf:bookmark fd:bookmark-new",
            article.is_saved,
        ));
        all.push(button(
            "full",
            "sf:doc.plaintext fd:text-x-generic",
            app.full == Full::On,
        ));
        all.push(Part::new("button", "do-look", |id, page| {
            page.put("button", id, &text::look_button())
        }));
        all.push(button(
            "browser",
            "sf:safari fd:internet-web-browser",
            false,
        ));
        all.push(share::button("do-share", app.can("share")));
    }
    all
}

fn search(app: &App) -> Part {
    let field = Part::new("text-field", format!("find-{}", app.field), |id, page| {
        let props = [
            val("placeholder", "Search"),
            val("aria-label", "Search articles"),
            val("purpose", "search"),
            val("events", "input,change"),
            val("class", "w-full"),
        ];
        page.put("text-field", id, &props);
    });
    split::search_row_beside(field)
}

/// What is said if the list is empty
fn empty(app: &App) -> Option<Part> {
    if !app.list.is_empty() {
        return None;
    }
    let trouble = match &app.choice {
        Choice::Feed(id) => app.store.sub(id).map_or("", |s| s.trouble.as_str()),
        _ => "",
    };
    let (text, more, action) = if app.store.subs().is_empty() {
        (
            "No Feeds",
            "Follow websites to have their new articles here.",
            Some(("now-add", "Add Feed…")),
        )
    } else if !app.typed.trim().is_empty() {
        ("No Results", "", None)
    } else if !app.busy.is_empty() {
        ("Loading…", "", None)
    } else {
        match app.choice {
            Choice::Saved => (
                "No Saved Articles",
                "Articles you save are kept here.",
                None,
            ),
            Choice::Unread => ("No Unread Articles", "", None),
            _ => ("No Articles", trouble, None),
        }
    };
    Some(Part::new("view", "no-articles", |id, page| {
        // Above the list, which has nothing in it, and still can be pulled down
        page.view(
            id,
            "absolute inset-0 pt-16 flex-col pointer-events-none",
            |page| {
                let inner = nothing("no-articles-in", text, more, None);
                inner.draw(page);
                if let Some((id, label)) = action {
                    page.view(
                        "no-articles-do",
                        "w-full flex-1 flex-row justify-center pointer-events-auto",
                        |page| {
                            button(id, label, "", page);
                        },
                    );
                }
            },
        );
    }))
}

fn row(app: &App, i: usize, key: &Key) -> Option<Part> {
    let article = app.store.get(key)?;
    let is_selected = app.shown.as_ref() == Some(key);
    let source = app.store.sub(&key.feed).map_or("", |s| s.name());
    let title = if article.title.is_empty() {
        &article.excerpt
    } else {
        &article.title
    };
    let time = words::when(article.time, app.now, &app.zone);
    let [main, detail] =
        ["skin-list-label", "skin-list-detail-label"].map(|class| match is_selected {
            true => format!("{class} {class}-selected"),
            false => class.to_owned(),
        });
    Some(Part::new(
        "list-item",
        format!("article-{i}"),
        |id, page| {
            let props = [
                val("index", i.to_string()),
                val("class", "w-full h-full flex-row gap-2 px-2 py-2"),
            ];
            let name = |what: &str| format!("{id}-{what}");
            page.put_with("list-item", id, &props, |page| {
                page.view(
                    &name("sign"),
                    "w-2 h-5 shrink-0 flex-row items-center",
                    |page| {
                        if !article.is_read {
                            page.view(&name("dot"), "w-2 h-2 rounded-full bg-accent", |_| ());
                        }
                    },
                );
                page.view(&name("all"), "flex-1 min-w-0 flex-col gap-0.5", |page| {
                    page.view(&name("top"), "w-full flex-row items-center gap-2", |page| {
                        page.text(
                            &name("from"),
                            source,
                            &format!("text-xs flex-1 min-w-0 truncate {detail}"),
                        );
                        if article.is_saved {
                            icon(
                                &name("saved"),
                                "sf:bookmark.fill fd:user-bookmarks",
                                "12",
                                page,
                            );
                        }
                        page.text(
                            &name("time"),
                            &time,
                            &format!("text-xs shrink-0 whitespace-nowrap {detail}"),
                        );
                    });
                    page.view(
                        &name("title"),
                        "w-full max-h-[40px] overflow-clip",
                        |page| {
                            let weight = if article.is_read { "" } else { "font-semibold" };
                            page.text(
                                &name("name"),
                                title,
                                &format!(
                                    "w-full text-sm leading-[1.42] break-words {weight} {main}"
                                ),
                            );
                        },
                    );
                    if !article.title.is_empty() {
                        let class = format!("text-xs w-full truncate {detail}");
                        page.text(&name("about"), &article.excerpt, &class);
                    }
                });
            });
        },
    ))
}

/// What is above the text of an article
fn head(app: &App, has_blocked: bool) -> Part {
    let article = app
        .shown
        .as_ref()
        .and_then(|k| Some((app.store.sub(&k.feed)?, app.store.get(k)?)));
    let colors = settings::style(&app.settings).colors;
    let is_empty = app.article.paper.blocks.is_empty();
    Part::new("view", "a-title", |id, page| {
        page.view(id, "w-full flex-col gap-2 pb-6", |page| {
            let Some((sub, article)) = article else {
                return;
            };
            if !article.title.is_empty() {
                let class = format!(
                    "w-full text-[28px] leading-[1.25] font-bold break-words {}",
                    colors.text
                );
                page.text("a-title-name", &article.title, &class);
            }
            let time = words::moment(article.time, &app.zone);
            let line = [article.author.as_str(), sub.name(), time.as_str()];
            let line: Vec<_> = line.into_iter().filter(|p| !p.is_empty()).collect();
            page.text(
                "a-title-from",
                &line.join(" · "),
                &format!("w-full text-sm break-words {}", colors.faint),
            );
            let small = format!("text-sm flex-1 min-w-0 {}", colors.faint);
            let row = "w-full flex-row items-center gap-3";
            match app.full {
                Full::Loading => page.text("a-title-full", "Loading full text…", &small),
                Full::Failed(problem) => page.text("a-title-full", problem, &small),
                Full::Off if is_empty && !article.url.is_empty() => {
                    page.view("a-title-none", row, |page| {
                        page.text(
                            "a-title-full",
                            "The feed has no text for this article.",
                            &small,
                        );
                        button("now-full", "Show Full Text", "", page);
                    })
                }
                _ => {}
            }
            if has_blocked {
                page.view("a-title-images", row, |page| {
                    page.text(
                        "a-title-why",
                        "Images from other servers weren’t loaded.",
                        &small,
                    );
                    button("now-images", "Load Images", "", page);
                });
            }
        });
    })
}

// -- Books ------------------------------------------------------------------------------------

fn book(app: &mut App, i: usize) -> Part {
    let entry = app.shelf[i].clone();
    let cover = entry
        .has_cover
        .then(|| app.pictures.get(&format!("cover:{}", entry.key)));
    let cover = match cover {
        Some(pictures::State::Ready { prop, size }) => Some((prop, size)),
        _ => None,
    };
    let state = app.states.get(&entry.key);
    let note = match state {
        _ if entry.is_protected => "Protected".to_owned(),
        _ if entry.is_broken => "Can’t Be Read".to_owned(),
        Some(state) if state.is_finished => "Finished".to_owned(),
        Some(state) if state.opened > 0 => words::share(state.share),
        _ => String::new(),
    };
    Part::new("list-item", format!("book-{i}"), |id, page| {
        let props = [
            val("index", i.to_string()),
            val(
                "class",
                "w-full h-full flex-col items-center gap-1 px-2 pt-2",
            ),
        ];
        let name = |what: &str| format!("{id}-{what}");
        page.put_with("list-item", id, &props, |page| {
            page.view(&name("place"), "w-full h-[180px] shrink-0 flex-col items-center justify-end", |page| {
                if let Some((prop, (width, height))) = cover {
                    let (width, height) = (f64::from(width), f64::from(height));
                    let share = (126.0 / width).min(176.0 / height);
                    let props = [
                        val("class", "shrink-0 rounded shadow-md"),
                        val("width", format!("{:.0}", width * share)),
                        val("height", format!("{:.0}", height * share)),
                        prop,
                    ];
                    return page.put("view", &name("cover"), &props);
                }
                let class = "w-[118px] h-[176px] shrink-0 rounded shadow-md bg-control flex-col items-center justify-center p-2 overflow-clip";
                page.view(&name("cover"), class, |page| {
                    page.text(&name("cover-title"), &entry.title, "w-full text-sm font-semibold text-fg text-center break-words");
                });
            });
            page.text(&name("title"), &entry.title, "w-full text-sm text-center truncate skin-list-label");
            let detail = "w-full text-xs text-center truncate skin-list-detail-label";
            page.text(&name("author"), &entry.author, detail);
            if !note.is_empty() {
                page.text(&name("note"), &note, detail);
            }
        });
    })
}

// -- Menus ------------------------------------------------------------------------------------

/// The items of one title. `start` is in all IDs.
pub fn entries(
    start: &str,
    title: &str,
    entries: &[Entry],
    look: &dyn Fn(&str) -> (String, bool),
    page: &mut Page,
) {
    for (i, (name, _, keys)) in entries.iter().enumerate() {
        if *name == "-" {
            let line = [val("type", "separator")];
            page.put("menu-item", &format!("{start}-line-{title}-{i}"), &line);
            continue;
        }
        let (label, can) = look(name);
        let mut props = vec![val("label", label)];
        props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
        props.extend(byo_kit::bar::standard(title, name));
        flag_if(&mut props, "disabled", !can);
        page.put("menu-item", &format!("{start}-{name}"), &props);
    }
}

fn titles(app: &App) -> Vec<Part> {
    let menus = MENUS.iter().map(|(title, all)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with("menu-item", id, &byo_kit::bar::title(title), |page| {
                entries(
                    "menu",
                    title,
                    all,
                    &|name| (label(app, name), app.can(name)),
                    page,
                );
            });
        })
    });
    menus.collect()
}

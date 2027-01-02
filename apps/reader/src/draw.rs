//! What the main window looks like: feeds at the side, the articles of one, and one article, or the shelf with books.

use byo::Prop;
use byo_kit::activity::Activity;
use byo_kit::empty::Empty;
use byo_kit::lists;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if};
use byo_kit::{share, split};
use byo_kit::{tr, tr_later, tr_now, trc, trc_later};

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
        trc_later!("menu", "File"),
        &[
            ("add", tr_later!("Add Feed…"), "Ctrl+N"),
            ("add-book", tr_later!("Add Books…"), "Ctrl+O"),
            LINE,
            ("import", tr_later!("Import Feeds…"), ""),
            ("export", tr_later!("Export Feeds…"), ""),
            LINE,
            ("share", tr_later!("Share…"), ""),
            ("settings", tr_later!("Settings…"), "Ctrl+,"),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            ("copy", tr_later!("Copy"), "Ctrl+C"),
            ("select-all", tr_later!("Select All"), "Ctrl+A"),
            LINE,
            ("find", tr_later!("Find…"), "Ctrl+F"),
        ],
    ),
    (
        trc_later!("menu", "Article"),
        &[
            ("next", tr_later!("Next Article"), "Ctrl+Alt+Down"),
            ("previous", tr_later!("Previous Article"), "Ctrl+Alt+Up"),
            LINE,
            ("read", tr_later!("Mark as Read"), "Ctrl+Shift+U"),
            ("save", tr_later!("Save Article"), "Ctrl+D"),
            ("mark-all", tr_later!("Mark All as Read"), "Ctrl+Shift+K"),
            LINE,
            ("full", tr_later!("Show Full Text"), "Ctrl+Shift+F"),
            ("browser", tr_later!("Open in Browser"), "Ctrl+Shift+O"),
            ("copy-link", tr_later!("Copy Link"), ""),
            LINE,
            ("speak", tr_later!("Speak Text"), ""),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("refresh", tr_later!("Refresh"), "Ctrl+R"),
            ("unread", tr_later!("Show Only Unread"), ""),
            LINE,
            ("larger", tr_later!("Larger Text"), "Ctrl+="),
            ("smaller", tr_later!("Smaller Text"), "Ctrl+-"),
            LINE,
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
            ("fullscreen", tr_later!("Enter Full Screen"), "Ctrl+Alt+F"),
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
    pub doing: Activity,
    sent: byo_kit::page::Sent,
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
    /// Of a heading: what it is called among the folders that are closed, and a button at its end
    section: &'static str,
    button: Option<(&'static str, &'static str)>,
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
        val("title", tr!("Reader")),
        val("app-id", APP),
        val("width", "1120"),
        val("height", "740"),
        val("min-width", "340"),
        val("min-height", "360"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
    ];
    let body = [
        val("class", byo_kit::page::WINDOW),
        val("events", "keydown,resize"),
        flag("focusable"),
    ];
    let rest = byo_kit::page::below_toolbar();
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0 border-b border-line-faint";
            let bar = [val("name", APP), val("window", "w"), val("class", class)];
            page.put("toolbar", "bar-top", &bar);
            page.put_with("view", "rest", &rest, |page| {
                let mut nav = navigation(APP, (tr!("Reader"), tr!("Unread")), true, "220");
                nav.push(val("route", "/"));
                page.put_with("navigation-view", "nav", &nav, |page| {
                    page.slot("sidebar", |page| {
                        page.view("side", "w-full h-full flex-col skin-sidebar-back rounded-es-concentric", |page| {
                            let list = [val("class", "w-full flex-1 min-h-0")];
                            page.put("source-list", "places", &list);
                        });
                    });
                    // Directly in it, or its title would also be there while one sees the sidebar.
                    inner(page);
                    page.put("view", "books", &[val("class", "hidden")]);
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

fn inner(page: &mut Page) {
    let mut nav = navigation("org.byo.Reader.Articles", (tr!("Unread"), ""), true, "320");
    // The one around it has the route.
    nav.push(flag("private"));
    page.put_with("navigation-view", "inner", &nav, |page| {
        page.slot("sidebar", |page| {
            let around = [
                val("class", split::LIST_AREA),
                val("events", "pointerdown"),
            ];
            page.put_with("view", "list-area", &around, |page| {
                page.view("list-top", split::ABOVE_LIST, |_| ());
                let swipe = format!(
                    "read={},sf:envelope.open fd:mail-mark-read\nsave={},sf:bookmark fd:bookmark-new",
                    trc!("state", "Read"),
                    tr!("Save")
                );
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

/// Sections are closed like folders. No folder has such a name, as these can't contain a `/`.
const ARTICLES: &str = "/articles";
const BOOKS: &str = "/books";
const FEEDS: &str = "/feeds";

fn places(app: &App) -> Vec<Place> {
    let today = words::today(app.now, &app.zone);
    let heading = |section, label: &str, button| Place {
        choice: None,
        section,
        button,
        label: label.into(),
        icon: "",
        count: 0,
        level: 0,
    };
    let fixed = |choice: Choice, label: &str, icon| Place {
        count: match choice {
            Choice::Today | Choice::Unread => app.store.count(&choice, &today),
            _ => 0,
        },
        choice: Some(choice),
        section: "",
        button: None,
        label: label.into(),
        icon,
        level: 0,
    };
    let mut all = vec![
        heading(ARTICLES, tr!("Articles"), None),
        fixed(
            Choice::Today,
            tr!("Today"),
            "sf:sun.max fd:view-calendar-day",
        ),
        // Translators: The list of articles that weren’t read yet
        fixed(Choice::Unread, tr!("Unread"), "sf:tray fd:mail-unread"),
        // Translators: The articles that someone has saved for later
        fixed(
            Choice::Saved,
            trc!("articles", "Saved"),
            "sf:bookmark fd:user-bookmarks",
        ),
        heading(BOOKS, tr!("Books"), Some(("add-book", tr!("Add Books…")))),
        // Translators: The list of all books that someone has
        fixed(Choice::Books, tr!("All Books"), BOOK),
        // Translators: The books that someone has begun to read
        fixed(
            Choice::Reading,
            tr!("Reading Now"),
            "sf:book fd:accessories-dictionary",
        ),
        // Translators: The books that someone has read
        fixed(
            Choice::Finished,
            tr!("Finished"),
            "sf:checkmark.circle fd:emblem-default",
        ),
        fixed(
            Choice::Free,
            tr!("Free Books"),
            "sf:globe fd:applications-internet",
        ),
        heading(FEEDS, tr!("Feeds"), Some(("add", tr!("Add Feed…")))),
    ];
    let feeds = |folder: &str, level: usize| {
        let subs = app.store.in_folder(folder);
        let one = |s: &crate::feeds::Sub| Place {
            choice: Some(Choice::Feed(s.id.clone())),
            section: "",
            button: None,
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
            section: "",
            button: None,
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
    // What is closed isn't there.
    let mut is_closed = false;
    all.retain(|place| {
        if place.choice.is_none() {
            is_closed = app.is_folded(place.section);
            return true;
        }
        !is_closed
    });
    all
}

/// The section that a heading is of
pub fn section_at(app: &App, at: usize) -> Option<&'static str> {
    let place = places(app).into_iter().nth(at)?;
    (!place.section.is_empty()).then_some(place.section)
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
    let is_closed = app.is_folded(place.section);
    Part::new("source-item", format!("side-{i}"), |id, page| {
        let mut props = vec![val("index", i.to_string()), val("label", &*place.label)];
        if place.choice.is_none() {
            props.extend([flag("heading"), flag("collapsible")]);
            flag_if(&mut props, "collapsed", is_closed);
            return page.put_with("source-item", id, &props, |page| {
                if let Some((name, label)) = place.button {
                    page.slot("end", |page| {
                        let props = [
                            val("icon", ADD),
                            val("aria-label", label),
                            val("variant", "ghost"),
                            val("size", "sm"),
                            val("class", "shrink-0 ml-auto"),
                        ];
                        page.put("button", &format!("head-{name}"), &props);
                    });
                }
            });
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
    let mut rows = vec![Row::new("mark", tr!("Mark All as Read"))];
    match choice {
        Choice::Folder(_) => rows.extend([Row::Line, Row::new("rename", tr!("Rename…"))]),
        Choice::Feed(id) => {
            let Some(sub) = app.store.sub(id) else {
                return rows;
            };
            rows.extend([
                Row::Line,
                Row::new("rename", tr!("Rename…")),
                Row::new("move", tr!("Move to Folder…")),
                Row::can(
                    "take-out",
                    tr!("Remove from Folder"),
                    !sub.folder.is_empty(),
                ),
                Row::new("copy-address", tr!("Copy Address")),
                Row::Line,
                Row::check("notify", tr!("Notifications"), "checkbox", sub.notifies),
                Row::check(
                    "all-images",
                    tr!("Load All Images"),
                    "checkbox",
                    sub.has_all_images,
                ),
                Row::Line,
                Row::new("remove", tr!("Remove Feed…")),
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
        "read" if article.is_some_and(|a| a.is_read) => tr!("Mark as Unread"),
        "save" if article.is_some_and(|a| a.is_saved) => tr!("Remove from Saved"),
        "full" if app.full == Full::On => tr!("Show Feed Text"),
        "unread" if app.only_unread => tr!("Show All Articles"),
        "fullscreen" if app.is_full => tr!("Exit Full Screen"),
        _ => {
            let mut all = MENUS.iter().flat_map(|(_, entries)| entries.iter());
            all.find(|(n, ..)| *n == name).map_or("", |e| tr_now!(e.1))
        }
    };
    label.to_owned()
}

// -- All of it ----------------------------------------------------------------------------

fn title(app: &App) -> String {
    match &app.choice {
        Choice::Today => tr!("Today").into(),
        Choice::Unread => tr!("Unread").into(),
        Choice::Saved => trc!("articles", "Saved").into(),
        Choice::Books => tr!("All Books").into(),
        Choice::Reading => tr!("Reading Now").into(),
        Choice::Finished => tr!("Finished").into(),
        Choice::Free => tr!("Free Books").into(),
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
        let is_books = app.choice.is_about_books();
        let mut nav = navigation(
            APP,
            (tr!("Reader"), title.as_str()),
            app.step == Step::Side,
            "220",
        );
        nav.push(val("route", app.route()));
        self.sent.patch("navigation-view", "nav", &nav, page);
        let source = app.shown.as_ref().and_then(|k| app.store.sub(&k.feed));
        let source = source.map_or("", |s| s.name());
        let mut inner = navigation(
            "org.byo.Reader.Articles",
            (title.as_str(), source),
            app.step < Step::Article,
            "320",
        );
        if is_books {
            inner.retain(|p| !matches!(p.key(), "toolbar" | "class"));
            inner.extend([val("class", "hidden"), Prop::remove("toolbar")]);
        }
        self.sent.patch("navigation-view", "inner", &inner, page);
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
        self.sent.patch("source-list", "places", &list, page);
        let rows = places
            .iter()
            .enumerate()
            .map(|(i, p)| place(app, i, p))
            .collect();
        self.places.update_in("source-list", "places", rows, page);

        let class = match is_books {
            true => "w-full h-full flex-col",
            // Without a place either, unlike with the flag
            false => "hidden",
        };
        self.sent
            .patch("view", "books", &[val("class", class)], page);
        match is_books {
            true => self.shelf(app, page),
            false => self.feeds(app, page),
        }
        self.titles.update_in("menu", "bar", titles(app), page);
        let article = app.shown.as_ref().and_then(|k| app.store.get(k));
        let article = article.filter(|a| !is_books && !a.url.is_empty());
        let doing = article.map(|a| {
            vec![
                val("type", super::ARTICLE),
                val("url", &*a.url),
                val("title", &*a.title),
            ]
        });
        self.doing.show("w", doing.unwrap_or_default(), page);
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
        self.sent.patch("list-view", "articles", &list, page);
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
            let hint = Empty::new(tr!("No Article Selected")).part("choose");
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
        if app.choice == Choice::Free {
            return self.shelf.update("books", vec![app.free.draw()], page);
        }
        let all = app.on_shelf();
        if all.is_empty() && !app.shelf.is_empty() {
            let nothing = Empty::new(tr!("No Books"));
            return self
                .shelf
                .update("books", vec![nothing.part("no-such-books")], page);
        }
        if app.shelf.is_empty() {
            let nothing = if app.is_scanning {
                Empty::line(tr!("Looking for books…"))
            } else {
                let note = tr!("Add EPUB books, or put them into the folder for books.");
                Empty::new(tr!("No Books")).note(note)
            };
            let nothing = nothing
                .button("now-add-book", tr!("Add Books…"), "primary")
                .button("now-free", tr!("Free Books"), "");
            return self
                .shelf
                .update("books", vec![nothing.part("no-books")], page);
        }
        let count = all.len();
        let range = app.shelf_range.0.min(count)..app.shelf_range.1.min(count);
        let books: Vec<_> = range.map(|i| book(app, i, all[i])).collect();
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
    if app.choice.is_about_books() && !(is_narrow && app.step == Step::Side) {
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
            val("placeholder", tr!("Search")),
            val("aria-label", tr!("Search articles")),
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
    let nothing = if app.store.subs().is_empty() {
        Empty::new(tr!("No Feeds"))
            .note(tr!("Follow websites to have their new articles here."))
            .button("now-add", tr!("Add Feed…"), "primary")
    } else if !app.typed.trim().is_empty() {
        Empty::new(tr!("No Results"))
    } else if !app.busy.is_empty() {
        Empty::line(tr!("Loading…"))
    } else {
        match app.choice {
            Choice::Saved => {
                Empty::new(tr!("No Saved Articles")).note(tr!("Articles you save are kept here."))
            }
            Choice::Unread => Empty::new(tr!("No Unread Articles")),
            _ => Empty::new(tr!("No Articles")).note(trouble),
        }
    };
    Some(Part::new("view", "no-articles", |id, page| {
        // Above the list, which has nothing in it, and still can be pulled down
        page.view(
            id,
            "absolute inset-0 pt-16 flex-col pointer-events-none",
            |page| {
                nothing.draw("no-articles-in", page);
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
    let [main, detail] = [lists::label(is_selected), lists::detail(is_selected)];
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
                Full::Loading => page.text("a-title-full", tr!("Loading full text…"), &small),
                Full::Failed(problem) => page.text("a-title-full", problem, &small),
                Full::Off if is_empty && !article.url.is_empty() => {
                    page.view("a-title-none", row, |page| {
                        page.text(
                            "a-title-full",
                            tr!("The feed has no text for this article."),
                            &small,
                        );
                        button("now-full", tr!("Show Full Text"), "", page);
                    })
                }
                _ => {}
            }
            if has_blocked {
                page.view("a-title-images", row, |page| {
                    page.text(
                        "a-title-why",
                        tr!("Images from other servers weren’t loaded."),
                        &small,
                    );
                    button("now-images", tr!("Load Images"), "", page);
                });
            }
        });
    })
}

// -- Books ------------------------------------------------------------------------------------

/// The book at a place of the grid, which is `at` in all of them
fn book(app: &mut App, i: usize, at: usize) -> Part {
    let entry = app.shelf[at].clone();
    let cover = entry
        .has_cover
        .then(|| app.pictures.get(&format!("cover:{}", entry.key)));
    let cover = match cover {
        Some(pictures::State::Ready { prop, size }) => Some((prop, size)),
        _ => None,
    };
    let state = app.states.get(&entry.key);
    let note = match state {
        // Translators: A book that can’t be read because of copy protection
        _ if entry.is_protected => tr!("Protected").to_owned(),
        _ if entry.is_broken => tr!("Can’t Be Read").to_owned(),
        // Translators: Someone has read the whole book
        Some(state) if state.is_finished => tr!("Finished").to_owned(),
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
            page.put_with(
                "menu-item",
                id,
                &byo_kit::bar::title(byo_kit::here!(), title),
                |page| {
                    entries(
                        "menu",
                        title,
                        all,
                        &|name| (label(app, name), app.can(name)),
                        page,
                    );
                },
            );
        })
    });
    menus.collect()
}

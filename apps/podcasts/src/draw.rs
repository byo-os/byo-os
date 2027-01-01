//! What the window looks like: the places at the side, what plays at the bottom, and room for two pages. What is on
//! those is in `pages.rs`.

use std::path::PathBuf;

use byo::Prop;
use byo_kit::dialog::{Actions, Dialog};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if};
use byo_kit::{device, share, split};
use byo_kit::{tr, tr_later, tr_now, trc};

use crate::menus::icon_button;
use crate::play::{Now, Sleep, State, What};
use crate::{APP, App, Row, View, menus, pages, words};

/// A `navigation-view` has only one of its two parts below that.
pub const NARROW: f64 = 672.0;

/// The window for what plays, if there is little space
pub const SHEET: &str = "now";

const PODCASTS: &str = "sf:mic fd:audio-input-microphone";
pub const BOOKS: &str = "sf:book fd:accessories-dictionary";

/// Something above the bar at the bottom doesn't have to care for what covers the end of the screen.
const ABOVE_BAR: &str = "inherit inherit 0";

/// A page that there is now
pub struct Pane {
    /// In all IDs on it, as `p7-`
    pub serial: u64,
    pub view: View,
    rows: Parts,
    /// What the list on it had when it was drawn
    pub list: Vec<Row>,
    range: (usize, usize),
    pub selected: Option<Row>,
}

/// Numbers for the IDs of episodes that people put into another order
#[derive(Default)]
pub struct Numbers(Vec<String>);

impl Numbers {
    pub fn of(&mut self, id: &str) -> usize {
        if let Some(at) = self.0.iter().position(|i| i == id) {
            return at;
        }
        self.0.push(id.to_owned());
        self.0.len() - 1
    }
}

/// What the window got last, so that only what is different is sent
#[derive(Default)]
pub struct Drawn {
    sent: byo_kit::page::Sent,
    bar: Parts,
    sides: Parts,
    foot: Parts,
    pub sheet: Parts,
    titles: Parts,
    /// The pages in both parts of `steps`, whose number is that of the first
    root: Option<Pane>,
    inner: Option<Pane>,
    holders: [Parts; 2],
    steps: Vec<Prop>,
    serial: u64,
    numbers: Numbers,
}

/// The page and the rest of an ID such as `p7-list`
pub fn in_page(id: &str) -> Option<(u64, &str)> {
    let (serial, name) = id.strip_prefix('p')?.split_once('-')?;
    Some((serial.parse().ok()?, name))
}

// -- The window -------------------------------------------------------------------

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr!("Podcasts")),
        val("app-id", APP),
        val("width", "980"),
        val("height", "700"),
        val("min-width", "340"),
        val("min-height", "400"),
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
            let class =
                "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0 border-b border-line-faint";
            let bar = [val("name", APP), val("window", "w"), val("class", class)];
            page.put("toolbar", "bar-top", &bar);
            page.put_with("view", "rest", &rest, |page| {
                page.put_with("navigation-view", "nav", &navigation(None), |page| {
                    page.slot("sidebar", sidebar);
                    page.view("column", "w-full h-full flex-col", |page| {
                        page.view("stage", "w-full flex-1 min-h-0", |_| ());
                        page.view("foot", "w-full shrink-0 flex-col", |_| ());
                    });
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

fn sidebar(page: &mut Page) {
    let class = "w-full h-full flex-col skin-sidebar-back rounded-es-concentric";
    page.view("side", class, |page| {
        let list = [val("count", "0"), val("class", "w-full flex-1 min-h-0")];
        page.put("source-list", "places", &list);
    });
}

fn navigation(app: Option<&App>) -> [Prop; 10] {
    let is_choosing = app.is_some_and(|a| a.is_choosing);
    [
        val("route", app.map_or_else(|| "/".into(), App::route)),
        val("toolbar", "bar-top"),
        val(
            "title",
            app.map_or(tr!("Podcasts").into(), |a| pages::title(a, &a.root)),
        ),
        val("sidebar-title", tr!("Podcasts")),
        val("class", "w-full h-full"),
        val("showing", if is_choosing { "sidebar" } else { "content" }),
        val("name", APP),
        val("sidebar-width", "220"),
        val("compact", "tabs"),
        flag("collapsible"),
    ]
}

/// The first places at the side. What someone follows comes below them.
const PLACES: [(View, &str, &str); 5] = [
    (
        View::Latest,
        // Translators: The newest episodes
        tr_later!("Latest"),
        "sf:clock fd:document-open-recent",
    ),
    (
        View::Queue,
        tr_later!("Up Next"),
        "sf:list.bullet fd:view-list",
    ),
    (View::Shows, tr_later!("Podcasts"), PODCASTS),
    (View::Books, tr_later!("Audiobooks"), BOOKS),
    (
        View::Downloads,
        tr_later!("Downloads"),
        "sf:arrow.down.circle fd:folder-download",
    ),
];

/// What is at this place of the list at the side
pub fn place(app: &App, at: usize) -> Option<View> {
    if let Some((view, ..)) = PLACES.get(at) {
        return Some(view.clone());
    }
    // There is a heading between them.
    let show = app.library.shows().get(at.checked_sub(PLACES.len() + 1)?)?;
    Some(View::Show(show.number))
}

fn sides(app: &App) -> Vec<Part> {
    let mut all = Vec::new();
    for (i, (view, label, icon)) in PLACES.iter().enumerate() {
        let mut props = vec![
            val("index", i.to_string()),
            val("label", tr_now!(label)),
            val("icon", *icon),
        ];
        let count = match view {
            View::Queue => app.library.queue().len(),
            _ => 0,
        };
        props.extend((count > 0).then(|| val("count", count.to_string())));
        all.push(Part::new(
            "source-item",
            format!("place-{i}"),
            |id, page| {
                page.put("source-item", id, &props);
            },
        ));
    }
    // On a phone, the places are tabs, and these are on the page Podcasts.
    if device::is_phone("w") || app.library.shows().is_empty() {
        return all;
    }
    let heading = [
        val("index", PLACES.len().to_string()),
        // Translators: Heading of the list of podcasts that someone follows
        val("label", tr!("Following")),
        flag("heading"),
        flag("collapsible"),
    ];
    all.push(Part::new("source-item", "following", |id, page| {
        page.put("source-item", id, &heading);
    }));
    for (i, show) in app.library.shows().iter().enumerate() {
        let index = PLACES.len() + 1 + i;
        let mut props = vec![
            val("index", index.to_string()),
            val("label", pages::name(show)),
        ];
        let count = app.library.count_new(show);
        props.extend((count > 0).then(|| val("count", count.to_string())));
        let path = app.show_cover(show);
        all.push(Part::new(
            "source-item",
            format!("show-{}", show.number),
            |id, page| {
                page.put_with("source-item", id, &props, |page| {
                    page.slot("start", |page| {
                        pages::cover(
                            &format!("{id}-cover"),
                            (path, &*show.cover),
                            18,
                            PODCASTS,
                            page,
                        );
                    });
                });
            },
        ));
    }
    all
}

impl Pane {
    fn new(serial: u64, view: View) -> Self {
        Self {
            serial,
            view,
            rows: Parts::default(),
            list: Vec::new(),
            range: (0, 30),
            selected: None,
        }
    }

    fn draw(
        &mut self,
        app: &App,
        holder: &str,
        numbers: &mut Numbers,
        parts: &mut Parts,
        page: &mut Page,
    ) {
        self.list = pages::list(app, &self.view);
        let part = pages::draw(app, self, numbers);
        parts.update(holder, vec![part], page);
        let Some(kind) = pages::kind(&self.view).filter(|_| !self.list.is_empty()) else {
            // The list is gone, with all that was in it.
            return self.rows.clear();
        };
        let count = self.list.len();
        let range = self.range.0.min(count)..self.range.1.min(count);
        let rows = range.map(|i| pages::row(app, self, i)).collect();
        let list = format!("p{}-list", self.serial);
        self.rows.update_in(kind, &list, rows, page);
    }
}

impl Drawn {
    pub fn pane(&self, serial: u64) -> Option<&Pane> {
        let mut all = self.root.iter().chain(&self.inner);
        all.find(|p| p.serial == serial)
    }

    fn pane_mut(&mut self, serial: u64) -> Option<&mut Pane> {
        let mut all = self.root.iter_mut().chain(&mut self.inner);
        all.find(|p| p.serial == serial)
    }

    pub fn set_range(&mut self, serial: u64, range: (usize, usize)) {
        if let Some(pane) = self.pane_mut(serial) {
            pane.range = range;
        }
    }

    pub fn set_selected(&mut self, serial: u64, row: Option<Row>) {
        if let Some(pane) = self.pane_mut(serial) {
            pane.selected = row;
        }
    }

    /// The page that was made last, which is the one with a field if there is one
    pub fn top(&self) -> Option<u64> {
        let all = self.root.iter().chain(&self.inner);
        all.map(|p| p.serial).max()
    }

    pub fn id_of(&self, number: u64) -> Option<String> {
        self.numbers.0.get(usize::try_from(number).ok()?).cloned()
    }

    pub fn update(&mut self, app: &App, page: &mut Page) {
        self.sent
            .patch("navigation-view", "nav", &navigation(Some(app)), page);
        self.bar.update_in("toolbar", "bar-top", toolbar(app), page);
        let sides = sides(app);
        let place_of = |view: &View| match view {
            View::Show(number) => {
                let index = app.library.shows().iter().position(|s| s.number == *number);
                index.map(|i| PLACES.len() + 1 + i)
            }
            _ => PLACES.iter().position(|(of, ..)| of == view),
        };
        // A podcast that came from another page is in the list as well.
        let is_there = |at: &usize| *at < sides.len();
        let at = place_of(app.view()).filter(is_there).or_else(|| {
            // Its tab on a phone is that of all podcasts.
            place_of(&app.root).map(|at| if is_there(&at) { at } else { 2 })
        });
        let list = [
            val("count", sides.len().to_string()),
            val("selected", at.map_or(String::new(), |i| i.to_string())),
        ];
        self.sent.patch("source-list", "places", &list, page);
        self.sides.update_in("source-list", "places", sides, page);
        self.pages(app, page);
        let area = match app.now {
            Some(_) => val("safe-area", ABOVE_BAR),
            None => Prop::remove("safe-area"),
        };
        self.sent.patch("view", "stage", &[area], page);
        let foot = app.now.iter().map(|now| foot(app, now)).collect();
        self.foot.update("foot", foot, page);
        if app.has_sheet {
            let content = app
                .now
                .iter()
                .map(|now| content_of_sheet(app, now))
                .collect();
            self.sheet.update("now-body", content, page);
        }
        self.titles
            .update_in("menu", "bar", menus::titles(app), page);
    }

    fn pages(&mut self, app: &App, page: &mut Page) {
        // Another place gets its own pages, so that nothing slides between them.
        if self.root.as_ref().is_none_or(|r| r.view != app.root) {
            if let Some(old) = &self.root {
                page.remove("navigation-view", &format!("steps{}", old.serial));
            }
            self.serial += 1;
            self.root = Some(Pane::new(self.serial, app.root.clone()));
            self.inner = None;
            self.holders = Default::default();
            let n = self.serial;
            self.steps = steps(app);
            page.patch_with("view", "stage", |page| {
                page.put_with(
                    "navigation-view",
                    &format!("steps{n}"),
                    &self.steps,
                    |page| {
                        let class = "w-full h-full";
                        page.slot("sidebar", |page| {
                            page.view(&format!("first{n}"), class, |_| ())
                        });
                        page.view(&format!("second{n}"), class, |_| ());
                    },
                );
            });
        }
        if let Some(view) = app.stack.last()
            && self.inner.as_ref().is_none_or(|i| i.view != *view)
        {
            self.serial += 1;
            self.inner = Some(Pane::new(self.serial, view.clone()));
        }
        let Some(root) = &mut self.root else { return };
        let n = root.serial;
        let [first, second] = &mut self.holders;
        root.draw(app, &format!("first{n}"), &mut self.numbers, first, page);
        // While the page slides away, what was on it is still there.
        if let Some(inner) = &mut self.inner {
            inner.draw(app, &format!("second{n}"), &mut self.numbers, second, page);
        }
        let steps = steps(app);
        if self.steps != steps {
            page.patch("navigation-view", &format!("steps{n}"), &steps);
            self.steps = steps;
        }
    }
}

/// The page of a place, and those that came from it
fn steps(app: &App) -> Vec<Prop> {
    let title = app.stack.last().map(|view| pages::title(app, view));
    let is_inside = title.is_some();
    vec![
        // The one around it has the route.
        flag("private"),
        val("toolbar", "bar-top"),
        val("sidebar-title", pages::title(app, &app.root)),
        val("title", title.unwrap_or_default()),
        val("panes", if is_inside { "content" } else { "sidebar" }),
        val("class", "w-full h-full"),
    ]
}

fn toolbar(app: &App) -> Vec<Part> {
    let button = |name: &'static str, icon: &str, label: &str| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "disabled", !menus::can(app, name));
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    // In a narrow window, there is only the sidebar or the rest.
    let toggle = (!app.is_compact()).then(|| split::toggle("nav"));
    let is_about_books = matches!(app.view(), View::Books | View::Book(_) | View::FreeBooks);
    let add = "sf:plus fd:list-add";
    let rest = [
        Part::new("toolbar-space", "space", |id, page| {
            page.put("toolbar-space", id, &[flag("flexible")]);
        }),
        match is_about_books {
            true => button("open", add, tr!("Open Audiobook…")),
            false => button("follow", add, tr!("Follow a Podcast")),
        },
        button(
            "refresh",
            "sf:arrow.clockwise fd:view-refresh",
            tr!("Refresh"),
        ),
        share::button("do-share", menus::can(app, "share")),
    ];
    toggle.into_iter().chain(rest).collect()
}

// -- What plays ---------------------------------------------------------------------

/// Its picture, what that is made of, and what is there without one
fn picture(app: &App, now: &Now) -> ((Option<PathBuf>, String), &'static str) {
    match &now.what {
        What::Episode(id) => {
            let show = app.library.find(id).map(|(show, _)| show);
            let path = show.and_then(|s| app.show_cover(s));
            (
                (path, show.map_or(String::new(), |s| s.cover.clone())),
                PODCASTS,
            )
        }
        What::Book(path) => {
            let book = app.books.find(path);
            ((book.and_then(|b| b.cover.clone()), String::new()), BOOKS)
        }
    }
}

/// The chapter, or else who it is by
fn detail(now: &Now) -> &str {
    let part = now.part().and_then(|i| now.parts.get(i));
    match part.map(|p| &*p.title).filter(|t| !t.is_empty()) {
        Some(title) => title,
        None => &now.by,
    }
}

fn play_button(id: &str, now: &Now, size: u32, page: &mut Page) {
    let (icon, label) = match now.is_playing() {
        true => ("sf:pause.fill fd:media-playback-pause", tr!("Pause")),
        false => ("sf:play.fill fd:media-playback-start", tr!("Play")),
    };
    icon_button(id, icon, label, size, true, page);
}

fn skip_button(id: &str, is_forward: bool, size: u32, page: &mut Page) {
    let (icon, label) = match is_forward {
        true => (
            "sf:goforward.30 fd:media-seek-forward",
            tr!("Skip Forward 30 Seconds"),
        ),
        false => (
            "sf:gobackward.15 fd:media-seek-backward",
            tr!("Skip Back 15 Seconds"),
        ),
    };
    icon_button(id, icon, label, size, true, page);
}

/// The buttons for the speed and for sleeping, which open a menu
fn choices(app: &App, start: &str, page: &mut Page) {
    let sleep = match app.sleep {
        // Translators: A button for the timer that stops playing after some time
        None => trc!("timer", "Sleep").to_owned(),
        Some(Sleep::At(_, minutes)) => tr!("Sleep: {minutes} min", minutes),
        Some(Sleep::End | Sleep::Part(_)) => tr!("Sleep: at End").to_owned(),
    };
    for (name, label) in [("speed", words::speed(app.speed())), ("sleep", sleep)] {
        let props = [
            val("label", label),
            val("variant", "ghost"),
            val("class", "shrink-0"),
            flag("opens-menu"),
        ];
        page.put("button", &format!("{start}-{name}"), &props);
    }
}

fn slider(start: &str, now: &Now, page: &mut Page) {
    let props = [
        val("min", "0"),
        val("max", format!("{:.1}", now.duration.max(0.1))),
        val("step", "0.1"),
        val("value", format!("{:.1}", now.position.min(now.duration))),
        val("events", "input,change"),
        val("aria-label", trc!("time", "Position")),
        flag("plain"),
    ];
    page.view(
        &format!("{start}-seek-box"),
        "dir-ltr w-full flex flex-col",
        |page| {
            page.put("slider", &format!("{start}-seek"), &props);
        },
    );
}

const TIME: &str = "text-xs text-fg-muted tabular-nums whitespace-nowrap shrink-0";

/// How long it still takes
fn rest(now: &Now, at: f64) -> String {
    match now.duration > 0.0 {
        true => format!("−{}", words::clock(now.duration - at)),
        false => String::new(),
    }
}

/// Only where it is, as that changes twice a second
pub fn position(app: &App, now: &Now, at: f64, page: &mut Page) {
    let at = if now.duration > 0.0 {
        at.min(now.duration)
    } else {
        at
    };
    let one = |start: &str, page: &mut Page| {
        let value = [val("value", format!("{at:.1}"))];
        page.patch("slider", &format!("{start}-seek"), &value);
        let texts = [("at", words::clock(at)), ("left", rest(now, at))];
        for (name, text) in texts {
            page.patch("text", &format!("{start}-{name}"), &[val("content", text)]);
        }
    };
    if app.has_sheet && app.drawn.sheet.has("now-all") {
        one("now", page);
    }
    // There is a sentence instead if it doesn't work.
    if !app.drawn.foot.has("bar") || matches!(now.state, State::Failed(_)) {
        return;
    }
    if app.is_compact() {
        page.patch("view", "bar-line", &[val("width", percent(now, at))]);
    } else {
        one("bar", page);
    }
}

fn percent(now: &Now, at: f64) -> String {
    let share = if now.duration > 0.0 {
        at / now.duration
    } else {
        0.0
    };
    format!("{:.2}%", 100.0 * share.clamp(0.0, 1.0))
}

fn foot(app: &App, now: &Now) -> Part {
    Part::new("view", "bar", |id, page| {
        // Tabs at the bottom of a phone are below it.
        let class =
            "relative w-full shrink-0 flex-col border-t border-line-faint bg-raised pb-safe";
        page.view(id, class, |page| match app.is_compact() {
            true => small(app, now, page),
            false => large(app, now, page),
        });
    })
}

/// What it is, which leads to its page
fn heading(app: &App, now: &Now, class: &str, page: &mut Page) {
    let ((path, version), icon) = picture(app, now);
    let props = [
        val("class", format!("{class} flex-row items-center gap-3")),
        val("events", "click"),
        val("cursor", "pointer"),
        val("focusable", "controls"),
        val("aria-label", tr!("Show {title}", title = now.title)),
    ];
    page.put_with("view", "bar-title", &props, |page| {
        pages::cover("bar-cover", (path, &*version), 40, icon, page);
        page.view(
            "bar-names",
            "flex-1 min-w-0 flex-col pointer-events-none",
            |page| {
                let class = "text-sm font-medium text-fg truncate w-full";
                page.text("bar-name", &now.title, class);
                page.text(
                    "bar-by",
                    detail(now),
                    "text-xs text-fg-muted truncate w-full",
                );
            },
        );
    });
}

fn failed(now: &Now, page: &mut Page) -> bool {
    if let State::Failed(trouble) = &now.state {
        page.text(
            "bar-trouble",
            trouble,
            "flex-1 min-w-0 text-xs text-danger truncate",
        );
        return true;
    }
    false
}

fn large(app: &App, now: &Now, page: &mut Page) {
    page.view(
        "bar-row",
        "w-full h-16 flex-row items-center gap-3 px-4",
        |page| {
            heading(app, now, "w-56 shrink-0", page);
            page.view(
                "bar-buttons",
                "dir-ltr shrink-0 flex-row items-center gap-1",
                |page| {
                    skip_button("bar-back", false, 18, page);
                    play_button("bar-play", now, 22, page);
                    skip_button("bar-forward", true, 18, page);
                },
            );
            if !failed(now, page) {
                page.text("bar-at", &words::clock(now.position), TIME);
                page.view("bar-middle", "flex-1 min-w-0 flex-col", |page| {
                    slider("bar", now, page)
                });
                page.text("bar-left", &rest(now, now.position), TIME);
            }
            choices(app, "bar", page);
        },
    );
}

fn small(app: &App, now: &Now, page: &mut Page) {
    let props = [
        val(
            "class",
            "absolute top-0 start-0 h-0.5 bg-accent pointer-events-none",
        ),
        val("width", percent(now, now.position)),
    ];
    page.put("view", "bar-line", &props);
    page.view(
        "bar-row",
        "w-full h-14 flex-row items-center gap-2 px-3",
        |page| {
            heading(app, now, "flex-1 min-w-0", page);
            failed(now, page);
            play_button("bar-play", now, 22, page);
            skip_button("bar-forward", true, 18, page);
        },
    );
}

/// The window for it. What is in it comes with the next drawing.
pub fn sheet(page: &mut Page) {
    let window = [
        val("title", tr!("Now Playing")),
        val("app-id", APP),
        val("parent", "w"),
        val("width", "380"),
        flag("fixed"),
        flag("fit-height"),
        flag("sheet"),
    ];
    let body = [
        val("class", byo_kit::page::SHEET),
        val("events", "keydown"),
        flag("focusable"),
        flag("autofocus"),
    ];
    page.put_with("app-window", SHEET, &window, |page| {
        page.put("view", "now-body", &body);
    });
}

fn content_of_sheet(app: &App, now: &Now) -> Part {
    let ((path, version), icon) = picture(app, now);
    let actions = Actions::new()
        .extra("now-now", tr!("Show Details"))
        .confirm("now-hide", tr!("Done"))
        .variant("default");
    let dialog = Dialog::new("now-dialog", tr!("Now Playing"), actions);
    let dialog = dialog.fills().title_in_bar();
    Part::new("view", "now-all", |id, page| {
        let inside = |page: &mut Page| {
            let outside = "flex-1 min-h-0 -mx-dialog -my-1";
            let inside = "flex-col items-center gap-4 px-dialog py-1";
            page.scroll_fit("now-main", outside, inside, |page| {
                pages::cover("now-cover", (path, &*version), 256, icon, page);
                page.view("now-names", "w-full flex-col items-center gap-1", |page| {
                    let class = "text-lg font-semibold text-fg text-center truncate max-w-full";
                    page.text("now-title", &now.title, class);
                    let class = "text-sm text-fg-muted text-center truncate max-w-full";
                    page.text("now-by", detail(now), class);
                    if let State::Failed(trouble) = &now.state {
                        page.text("now-trouble", trouble, "text-xs text-danger text-center");
                    }
                });
                page.view("now-line", "w-full flex-col gap-1", |page| {
                    slider("now", now, page);
                    page.view(
                        "now-times",
                        "dir-ltr w-full flex-row justify-between",
                        |page| {
                            page.text("now-at", &words::clock(now.position), TIME);
                            page.text("now-left", &rest(now, now.position), TIME);
                        },
                    );
                });
                let class = "dir-ltr w-full flex-row items-center justify-center gap-3";
                page.view("now-buttons", class, |page| {
                    let previous = "sf:backward.end.fill fd:media-skip-backward";
                    icon_button("now-previous", previous, tr!("Previous"), 20, true, page);
                    skip_button("now-back", false, 24, page);
                    play_button("now-play", now, 36, page);
                    skip_button("now-forward", true, 24, page);
                    let next = "sf:forward.end.fill fd:media-skip-forward";
                    icon_button("now-next", next, tr!("Next"), 20, app.has_next(), page);
                });
                page.view("now-choices", "flex-row items-center gap-buttons", |page| {
                    choices(app, "now", page);
                });
            });
        };
        let class = "w-full flex-1 min-h-0 flex-col gap-4";
        page.view(id, class, |page| dialog.draw(page, inside));
    })
}

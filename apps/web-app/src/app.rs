//! An app that is a website: its windows, and what happens in them.

use std::time::{Duration, Instant};

use byo::{Command, Prop};
use byo_kit::alert::Answer;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::share;
use byo_kit::tr;
use byo_webview::address;
use byo_webview::url::Url;

use crate::draw::{self, MENUS};
use crate::fetch::Found;
use crate::manifest::Display;
use crate::open::{self, Contents, Launch};
use crate::store::{App, Store, Wish, now};

/// The window that the app begins with
pub const MAIN: u64 = 0;
const SIZE: (f64, f64) = (1000.0, 720.0);
/// How long a page may think about whether it can be closed, until closing the window once more ends it
const PATIENCE: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct Window {
    /// The first page
    pub start: String,
    /// One that was opened by another page, instead
    pub page: Option<u64>,
    pub url: String,
    pub title: String,
    pub can_back: bool,
    pub can_forward: bool,
    pub is_muted: bool,
    pub is_full: bool,
    pub is_small: bool,
    /// What is there isn't a part of the app.
    pub is_elsewhere: bool,
    /// What to find in the page
    pub finding: Option<String>,
    pub matches: Option<(u64, u64)>,
    /// A link that isn't a part of the app, and whether it was opened in the browser
    pub outside: Option<(String, bool)>,
    /// There is someone who shows it, and answers.
    is_there: bool,
    /// What the buttons of the window cover, once that is known
    pub covered: Option<Covered>,
    closing: Option<Instant>,
    shown: draw::Shown,
}

/// The part of a window at the top that its buttons are in, and how wide the corners with them are
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Covered {
    /// 0 if there is a title bar, or if the window fills the screen
    pub top: f64,
    pub left: f64,
    pub right: f64,
}

impl Covered {
    fn read(props: &[Prop]) -> Option<Self> {
        let first = |name, at| {
            let side = get(props, name)?.split_whitespace().nth(at)?;
            let side = side.parse::<f64>().ok();
            side.filter(|side| (0.0..=1000.0).contains(side))
        };
        Some(Self {
            top: first("safe-area", 0)?,
            left: first("safe-corners", 0)?,
            right: first("safe-corners", 1)?,
        })
    }
}

/// Someone wants to remove the app.
#[derive(Clone, Copy, PartialEq)]
enum Removal {
    Asking,
    /// What it has stored is being deleted.
    Waiting,
}

/// What an answer is for
enum Asked {
    Opened,
    Forgotten,
    /// A page gets something. Until then, the memory with it has to stay.
    Launched(Contents),
}

/// What takes a while, and is done somewhere else
#[derive(Debug, Clone, PartialEq)]
pub enum Work {
    /// Read what is opened. The number comes back with it.
    Read(u64, Launch),
    /// Ask the website what it says about itself now. This is the first page, and the name.
    Check(String, String),
}

/// What came out of that
pub enum Done {
    Read(u64, Launch, Result<Contents, String>),
    Checked(Result<Found, String>),
}

/// What the app was started for
#[derive(Debug, Default)]
pub struct Start {
    /// One of its shortcuts, such as `go-0`
    pub shortcut: Option<String>,
    /// Paths and addresses to open
    pub items: Vec<String>,
}

impl Start {
    /// From what comes after the ID on the command line
    pub fn of(mut arguments: impl Iterator<Item = String>) -> Self {
        match arguments.next() {
            Some(word) if word == "--open" => Self {
                items: arguments.collect(),
                shortcut: None,
            },
            shortcut => Self {
                shortcut,
                items: Vec::new(),
            },
        }
    }
}

pub struct WebApp {
    out: SharedOut,
    store: Store,
    pub app: App,
    pub windows: Vec<(u64, Window)>,
    /// Someone wants to see other websites here, such as to log in with one.
    pub follows: bool,
    /// Everything should be dark now, which it is until someone says something else.
    pub is_dark: bool,
    /// What someone has chosen for the top of the window, see [`crate::store::Memory`]
    navigation: Option<bool>,
    hides_title: Option<bool>,
    /// Only until it is back at its own pages
    is_visiting: bool,
    removal: Option<Removal>,
    opener: Option<String>,
    asked: Vec<(u64, Asked)>,
    next: u64,
    work: Box<dyn Fn(Work)>,
    /// What was opened last, by its number. One before it that is still being read doesn't count any more.
    reading: u64,
    /// Files that someone has to agree to first
    opening: Option<Launch>,
    /// Another name or icon that someone has to agree to
    wish: Option<Wish>,
    is_new: bool,
    is_over: bool,
}

/// Whether the title of a page is only where it is, or where it was asked for
fn is_address(title: &str, url: &str) -> bool {
    let is_whole = title.contains("://") && !title.contains(char::is_whitespace);
    is_whole || address::is_blank(title) || title == url || title == address::show(url)
}

/// `do-back-0` is `do-back` for the window 0.
fn split(id: &str) -> Option<(&str, u64)> {
    let (name, number) = id.rsplit_once('-')?;
    Some((name, number.parse().ok()?))
}

impl WebApp {
    /// What takes long is given to `work`, and comes back to [`Self::done`].
    pub fn new(
        out: SharedOut,
        store: Store,
        app: App,
        start: Start,
        work: Box<dyn Fn(Work)>,
    ) -> Self {
        byo_kit::formats::observe(&out);
        out.batch(|em| {
            em.observe("opener")?;
            em.observe("appearance")?;
            em.upsert("app", "main", &[val("app-id", app.app_id())])
        });
        let memory = store.memory(&app.id);
        let mut new = Self {
            out,
            store,
            app,
            windows: Vec::new(),
            follows: false,
            is_dark: true,
            navigation: memory.navigation,
            hides_title: memory.hides_title,
            is_visiting: false,
            removal: None,
            opener: None,
            asked: Vec::new(),
            next: 0,
            work,
            reading: 0,
            opening: None,
            wish: None,
            is_new: true,
            is_over: false,
        };
        let (paths, address) = open::sort(&start.items);
        let launch = open::files(&new.app, paths);
        // Files go to the page that it begins with then.
        let page = launch.as_ref().map(|l| l.url.clone());
        let page = page.or_else(|| new.page_of(&address?));
        let start = page.or_else(|| new.shortcut(&start.shortcut?));
        let start = start.unwrap_or_else(|| new.app.start.to_string());
        let window = Window {
            url: start.clone(),
            start,
            ..Window::default()
        };
        new.open(MAIN, SIZE, window);
        if let Some(launch) = launch {
            new.launch(launch);
        }
        if new.store.wants_check(&new.app.id, now()) {
            let start = new.app.start.to_string();
            (new.work)(Work::Check(start, new.app.said_name.clone()));
        }
        new
    }

    /// The page of the app for an address: its own, or one that it says it opens
    fn page_of(&self, address: &str) -> Option<String> {
        match self.app.has(address) {
            true => Some(address.to_owned()),
            false => open::address(&self.app, address),
        }
    }

    pub fn is_over(&self) -> bool {
        self.is_over
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn shortcut(&self, name: &str) -> Option<String> {
        let at: usize = name.strip_prefix("go-")?.parse().ok()?;
        Some(self.app.shortcuts.get(at)?.url.to_string())
    }

    fn window(&mut self, n: u64) -> Option<&mut Window> {
        let mut all = self.windows.iter_mut();
        all.find(|(id, _)| *id == n).map(|(_, w)| w)
    }

    fn open(&mut self, n: u64, size: (f64, f64), window: Window) {
        self.page(|page| draw::window(n, self, &window, size, page));
        self.windows.push((n, window));
        self.draw(n);
    }

    fn draw(&mut self, n: u64) {
        let Some(at) = self.windows.iter().position(|(id, _)| *id == n) else {
            return;
        };
        let mut shown = std::mem::take(&mut self.windows[at].1.shown);
        self.page(|page| draw::all(self, n, &self.windows[at].1, &mut shown, page));
        self.windows[at].1.shown = shown;
    }

    // What is at the top of the window

    /// Whether the page should fill the window
    pub fn wants_no_title(&self) -> bool {
        let is_made_for_it = self.app.is_overlay && self.navigation != Some(true);
        self.hides_title.unwrap_or(is_made_for_it)
    }

    /// Whether there should be buttons to go back and so on
    pub fn wants_navigation(&self) -> bool {
        let is_usual = self.app.display == Display::MinimalUi;
        !self.wants_no_title() && self.navigation.unwrap_or(is_usual)
    }

    /// Whether the page fills the window now. Only those of the app itself may, as nobody could see whose another one is. If
    /// there is something above the page, or the window has a title bar, there is nothing to gain.
    pub fn has_no_title(&self, n: u64, window: &Window) -> bool {
        let is_alone = window.finding.is_none() && window.outside.is_none();
        let is_own = n == MAIN && !window.is_elsewhere;
        let has_space = !window.is_full && window.covered.is_none_or(|c| c.top > 0.0);
        self.wants_no_title() && is_own && is_alone && has_space
    }

    fn choose_top(&mut self, navigation: Option<bool>, hides_title: Option<bool>) {
        (self.navigation, self.hides_title) = (navigation, hides_title);
        let mut memory = self.store.memory(&self.app.id);
        (memory.navigation, memory.hides_title) = (navigation, hides_title);
        self.store.remember(&self.app.id, &memory);
        self.draw_all();
    }

    /// Something for the page in a window
    fn tell(&self, n: u64, kind: &str, props: &[Prop]) {
        self.page(|page| page.message(kind, &format!("page-{n}"), props));
    }

    fn focus(&self, n: u64, seat: &str) {
        self.page(|page| page.focus(&format!("page-{n}"), seat));
    }

    fn request(&mut self, kind: &str, target: &str, props: &[Prop], asked: Asked) {
        self.next += 1;
        self.asked.push((self.next, asked));
        self.out
            .batch(|em| em.request(kind, self.next, target, props));
    }

    fn open_outside(&mut self, url: &str) {
        if let Some(opener) = self.opener.clone() {
            self.request("open", &opener, &[val("url", url)], Asked::Opened);
        }
    }

    fn is_own(&self, url: &str) -> bool {
        match Url::parse(url) {
            Some(url) => url.is_within(&self.app.scope),
            // `about:blank` and so on belong to whoever has opened them.
            None => !["mailto:", "tel:"].iter().any(|s| url.starts_with(s)),
        }
    }

    // What someone opens with the app, or shares with it

    /// Returns whether it can be opened.
    fn open_items(&mut self, props: &[Prop]) -> bool {
        let paths = get(props, "paths").unwrap_or_default().lines();
        let paths = paths.map(Into::into).collect();
        if let Some(launch) = open::files(&self.app, paths) {
            self.launch(launch);
        } else if let Some(url) = get(props, "url").and_then(|url| self.page_of(url)) {
            self.tell(MAIN, "load", &[val("url", url)]);
        } else {
            return false;
        }
        self.show();
        true
    }

    fn take_share(&mut self, props: &[Prop]) -> bool {
        let target = self.app.handlers.share.as_ref();
        let Some(launch) = target.and_then(|t| open::shared(&self.app, t, props)) else {
            return false;
        };
        self.show();
        match launch.is_plain() {
            true => self.tell(MAIN, "load", &[val("url", launch.url)]),
            // It was chosen for this, so nobody has to be asked.
            false => self.read(launch),
        }
        true
    }

    fn show(&self) {
        self.page(|page| page.message("activate", &format!("w-{MAIN}"), &[]));
    }

    /// What is in files goes to a website, so someone has to know that.
    fn launch(&mut self, launch: Launch) {
        if self.store.memory(&self.app.id).may_open {
            return self.read(launch);
        }
        self.page(|page| draw::opening(self, &launch, page));
        self.opening = Some(launch);
    }

    fn read(&mut self, launch: Launch) {
        self.reading += 1;
        (self.work)(Work::Read(self.reading, launch));
    }

    fn may_open(&mut self, may: bool, always: bool) {
        self.page(|page| page.remove("alert", "opening"));
        let Some(launch) = self.opening.take().filter(|_| may) else {
            return;
        };
        if always {
            let mut memory = self.store.memory(&self.app.id);
            memory.may_open = true;
            self.store.remember(&self.app.id, &memory);
        }
        self.read(launch);
    }

    fn fail(&self, what: &str, why: &str) {
        self.page(|page| draw::failure(what, why, page));
    }

    /// Something that takes a while is done.
    pub fn done(&mut self, done: Done) {
        match done {
            Done::Read(number, ..) if number != self.reading => {}
            Done::Read(_, launch, Ok(contents)) => {
                let props = launch.props(&contents);
                let page = format!("page-{MAIN}");
                self.request("launch", &page, &props, Asked::Launched(contents));
            }
            Done::Read(_, launch, Err(why)) => {
                self.fail(&launch.failure(), &why);
            }
            Done::Checked(Ok(found)) => self.update(&found),
            // It is asked again tomorrow.
            Done::Checked(Err(error)) => tracing::info!("no news about the app: {error}"),
        }
    }

    // What the website says about itself

    fn update(&mut self, found: &Found) {
        match self.store.update(&self.app, found) {
            Ok((app, wish)) => {
                self.replace(app);
                if let Some(wish) = wish {
                    self.page(|page| draw::update(self, &wish, page));
                    self.wish = Some(wish);
                }
            }
            Err(error) => tracing::warn!("can't update the app: {error}"),
        }
    }

    fn replace(&mut self, app: App) {
        if self.app == app {
            return;
        }
        self.app = app;
        self.draw_all();
    }

    fn draw_all(&mut self) {
        let all: Vec<u64> = self.windows.iter().map(|(n, _)| *n).collect();
        all.into_iter().for_each(|n| self.draw(n));
    }

    fn answer_wish(&mut self, may: bool) {
        self.page(|page| page.remove("alert", "update"));
        let Some(wish) = self.wish.take() else {
            return;
        };
        if !may {
            return self.store.refuse(&self.app.id, &wish);
        }
        match self.store.accept(&self.app, &wish) {
            Ok(app) => self.replace(app),
            Err(error) => self.fail(tr!("Can’t update the app"), &error.to_string()),
        }
    }

    /// The number at the icon, which only the pages of the app itself have. It stays until they say something else, also while
    /// the app is closed.
    fn badge(&self, props: &[Prop]) {
        let badge = match get(props, "count") {
            Some(count) => val("badge", count),
            None if has(props, "dot") => flag("badge"),
            None => Prop::remove("badge"),
        };
        self.page(|page| page.patch("app", "main", &[badge, flag("badge-stays")]));
    }

    // Closing

    fn close(&mut self, n: u64) {
        let Some(window) = self.window(n) else {
            return;
        };
        let is_stuck = window.closing.is_some_and(|c| c.elapsed() > PATIENCE);
        if is_stuck || !window.is_there {
            return self.drop_window(n);
        }
        window.closing.get_or_insert_with(Instant::now);
        // It is asked first, as someone may have typed something there.
        self.tell(n, "close", &[]);
    }

    fn drop_window(&mut self, n: u64) {
        self.windows.retain(|(id, _)| *id != n);
        byo_kit::device::forget(&format!("w-{n}"));
        self.page(|page| {
            page.remove("menu", &format!("menu-{n}"));
            page.remove("app-window", &format!("w-{n}"));
        });
        if n == MAIN {
            self.is_over = true;
        }
    }

    fn end_removal(&mut self) {
        if self.removal.take().is_some() {
            self.page(|page| page.remove("alert", "removal"));
        }
    }

    /// First what it has stored, as nobody could delete that later.
    fn remove(&mut self, with_data: bool) {
        if self.removal != Some(Removal::Asking) {
            return;
        }
        if with_data {
            self.removal = Some(Removal::Waiting);
            let target = format!("page-{MAIN}");
            return self.request("forget", &target, &[], Asked::Forgotten);
        }
        self.finish_removal();
    }

    fn finish_removal(&mut self) {
        match self.store.remove(&self.app.id) {
            Ok(()) => self.is_over = true,
            Err(error) => self.complain(error.to_string()),
        }
    }

    fn complain(&mut self, error: String) {
        self.removal = Some(Removal::Asking);
        self.page(|page| draw::removal(self, Some(&error), page));
    }

    // What someone does

    /// Something from a menu, a button or a key. Returns whether there is such a thing.
    fn act(&mut self, n: u64, name: &str, seat: &str) -> bool {
        let Some(window) = self.window(n) else {
            return false;
        };
        let by = |by: &str| vec![val("by", by)];
        let (message, props) = match name {
            "close" => {
                self.close(n);
                return true;
            }
            "share" => {
                let mut what = vec![val("url", &*window.url)];
                let title = window.title.trim();
                what.extend((!title.is_empty()).then(|| val("title", title)));
                let (id, parent) = (format!("share-{n}"), format!("w-{n}"));
                self.page(|page| share::ask(&id, &parent, what, seat, page));
                return true;
            }
            "browser" => {
                let url = window.url.clone();
                self.open_outside(&url);
                return true;
            }
            "remove" if n == MAIN => {
                self.removal = Some(Removal::Asking);
                self.page(|page| draw::removal(self, None, page));
                return true;
            }
            "start" if n == MAIN => {
                let url = self.app.start.to_string();
                ("load", vec![val("url", url)])
            }
            "follow" if n == MAIN => {
                self.follows = !self.follows;
                self.is_visiting = false;
                self.draw(n);
                return true;
            }
            "navigation" => {
                let shows = !self.wants_navigation();
                // There is no space for them on top of a page.
                let hides_title = if shows { Some(false) } else { self.hides_title };
                self.choose_top(Some(shows), hides_title);
                return true;
            }
            "hide-title" => {
                self.choose_top(self.navigation, Some(!self.wants_no_title()));
                return true;
            }
            "here" => {
                let Some((url, _)) = window.outside.take() else {
                    return true;
                };
                (self.follows, self.is_visiting) = (true, true);
                self.draw(n);
                ("load", vec![val("url", url)])
            }
            "fine" => {
                window.outside = None;
                self.draw(n);
                self.focus(n, seat);
                return true;
            }
            "find" => {
                window.finding.get_or_insert_default();
                self.draw(n);
                self.page(|page| {
                    page.focus(&format!("find-{n}"), seat);
                    page.message("select", &format!("find-{n}"), &[val("by", "all")]);
                });
                return true;
            }
            "find-end" => {
                (window.finding, window.matches) = (None, None);
                self.draw(n);
                self.tell(n, "find-end", &[]);
                self.focus(n, seat);
                return true;
            }
            "full" => {
                let is_full = window.is_full;
                self.page(|page| page.toggle_full(&format!("w-{n}"), is_full));
                return true;
            }
            "find-next" => ("next", Vec::new()),
            "find-previous" => ("previous", Vec::new()),
            "zoom-in" => ("zoom", by("in")),
            "zoom-out" => ("zoom", by("out")),
            "zoom-none" => ("zoom", by("none")),
            "back" | "forward" | "reload" | "mute" => (name, Vec::new()),
            _ => return false,
        };
        self.tell(n, message, &props);
        true
    }

    fn key(&mut self, n: u64, props: &[Prop], seat: &str) -> bool {
        let found = byo_kit::menus::pressed(&MENUS, props);
        let is_finding = self.window(n).is_some_and(|w| w.finding.is_some());
        match found {
            Some(name) => self.act(n, name, seat),
            None if get(props, "key") == Some("Escape") && is_finding => {
                self.act(n, "find-end", seat)
            }
            None => false,
        }
    }

    // What the pages say

    fn state(&mut self, n: u64, props: &[Prop]) {
        let url = get(props, "url").unwrap_or_default().to_owned();
        let is_own = self.is_own(&url);
        let Some(window) = self.window(n) else {
            return;
        };
        window.is_there = true;
        // Until a page has said what it is called, the engine has its address there.
        let title = get(props, "title").unwrap_or_default().trim();
        let is_title = !is_address(title, &url);
        window.title = if is_title { title } else { "" }.to_owned();
        window.can_back = has(props, "back");
        window.can_forward = has(props, "forward");
        window.is_muted = has(props, "muted");
        window.is_elsewhere = !is_own;
        let is_new = window.url != url;
        window.url = url;
        if n == MAIN && is_own && is_new && self.is_visiting {
            // The visit is over, such as after a login.
            (self.follows, self.is_visiting) = (false, false);
        }
        self.draw(n);
    }

    fn link(&mut self, n: u64, props: &[Prop]) {
        let Some(url) = get(props, "url").map(str::to_owned) else {
            return;
        };
        // One that would be opened in a new tab, but belongs here
        if self.is_own(&url) && get(props, "reason") != Some("menu") {
            return self.tell(n, "load", &[val("url", url)]);
        }
        let is_scope = get(props, "reason") == Some("scope");
        let is_first = self
            .window(n)
            .is_some_and(|w| w.title.is_empty() && !w.can_back);
        // If it has sent us on before there was anything to see, that is most likely to log in, which nobody has asked for.
        let is_opened = !(is_scope && is_first);
        if is_opened {
            self.open_outside(&url);
        }
        if is_scope {
            if let Some(window) = self.window(n) {
                window.outside = Some((url, is_opened));
            }
            self.draw(n);
        }
    }

    /// A page wants another window.
    fn window_from(&mut self, n: u64, props: &[Prop]) {
        let Some(page) = get(props, "page").and_then(|p| p.parse().ok()) else {
            return;
        };
        let url = get(props, "url").unwrap_or_default().to_owned();
        // Small windows are for logins and so on, and only work if they belong to the page.
        if !has(props, "popup") && !self.is_own(&url) {
            return self.open_outside(&url);
        }
        let side = |name: &str, usual: f64| {
            let side = number(props, name).filter(|s| *s > 0.0);
            side.map_or(usual, |s| s.clamp(320.0, 1600.0))
        };
        let size = match has(props, "popup") {
            true => (side("width", 520.0), side("height", 640.0)),
            false => SIZE,
        };
        let last = self.windows.iter().map(|(id, _)| *id).max();
        let window = Window {
            page: Some(page),
            is_elsewhere: !self.is_own(&url),
            url,
            ..Window::default()
        };
        self.open(last.unwrap_or(n) + 1, size, window);
    }

    fn page_event(&mut self, n: u64, kind: &str, props: &[Prop], seat: &str) -> bool {
        match kind {
            "state" => self.state(n, props),
            "link" => self.link(n, props),
            "window" => self.window_from(n, props),
            "found" => {
                let count = |name| number(props, name).map(|c| c as u64);
                if let Some(window) = self.window(n) {
                    window.matches = count("at").zip(count("total"));
                }
                self.draw(n);
            }
            "fullscreen" => {
                let message = if has(props, "on") {
                    "fullscreen"
                } else {
                    "unfullscreen"
                };
                self.page(|page| page.message(message, &format!("w-{n}"), &[]));
            }
            // It isn't stuck, and whoever stays there is asked the next time, too.
            "asks" => {
                if let Some(window) = self.window(n) {
                    window.closing = None;
                }
            }
            "raise" => self.page(|page| page.message("activate", &format!("w-{n}"), &[])),
            "close" => self.drop_window(n),
            "badge" => self.badge(props),
            "key" => return self.key(n, props, seat),
            _ => return false,
        }
        true
    }

    // What the desktop says

    fn window_event(&mut self, n: u64, kind: &str, props: &[Prop], seat: &str) -> bool {
        match kind {
            "close" => self.close(n),
            "activate" => self.focus(n, seat),
            "configure" => {
                byo_kit::device::configured(&format!("w-{n}"), props);
                let size = number(props, "width").zip(number(props, "height"));
                let is_full = get(props, "mode") == Some("fullscreen");
                let is_small = has(props, "minimized");
                let Some(window) = self.window(n) else {
                    return false;
                };
                (window.is_full, window.is_small) = (is_full, is_small);
                window.covered = Covered::read(props).or(window.covered);
                if let Some((width, height)) = size {
                    let size = [
                        val("width", width.to_string()),
                        val("height", height.to_string()),
                    ];
                    self.page(|page| page.patch("app-window", &format!("w-{n}"), &size));
                }
                self.draw(n);
                let wants_all = self.app.display == Display::Fullscreen;
                if std::mem::take(&mut self.is_new) && wants_all && !is_full {
                    self.page(|page| page.message("fullscreen", &format!("w-{MAIN}"), &[]));
                }
            }
            _ => return false,
        }
        true
    }

    fn app_event(&mut self, kind: &str, props: &[Prop]) -> bool {
        match kind {
            "action" => {
                let url = get(props, "name").and_then(|name| self.shortcut(name));
                let Some(url) = url else {
                    return false;
                };
                self.tell(MAIN, "load", &[val("url", url)]);
                self.show();
                true
            }
            "open" => self.open_items(props),
            "share" => self.take_share(props),
            "quit" => {
                self.close(MAIN);
                true
            }
            // Whoever asked shows the window then.
            _ => false,
        }
    }

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default().to_owned();
        let seat = seat.as_str();
        match (id, kind) {
            ("main", _) => return self.app_event(kind, props),
            ("removal", "press") => {
                let answer = Answer::of(props);
                match answer.button {
                    "remove" => self.remove(answer.is_checked),
                    _ => self.end_removal(),
                }
                return true;
            }
            ("opening", "press") => {
                let answer = Answer::of(props);
                self.may_open(answer.button == "open", answer.is_checked);
                return true;
            }
            ("update", "press") => {
                self.answer_wish(Answer::of(props).button == "update");
                return true;
            }
            ("failure", "press") => {
                self.page(|page| page.remove("alert", "failure"));
                return true;
            }
            _ => {}
        }
        let Some((name, n)) = split(id) else {
            return false;
        };
        match (name, kind) {
            ("page", _) => self.page_event(n, kind, props, seat),
            ("w", _) => self.window_event(n, kind, props, seat),
            ("body", "keydown") => self.key(n, props, seat),
            ("share", "done" | "close") => {
                self.page(|page| page.remove("share", id));
                true
            }
            ("find", "input") => {
                let text = get(props, "value").unwrap_or_default();
                if let Some(window) = self.window(n) {
                    window.finding = Some(text.to_owned());
                    window.matches = None;
                }
                self.tell(n, "find", &[val("text", text)]);
                true
            }
            ("find", "change") if has(props, "entered") => self.act(n, "find-next", seat),
            _ => match name.split_once('-') {
                Some(("do", name)) if kind == "press" => self.act(n, name, seat),
                Some(("menu", name)) if kind == "activate" => self.act(n, name, seat),
                _ => false,
            },
        }
    }

    pub fn command(&mut self, command: Command) {
        match command {
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let id = id.rsplit(':').next().unwrap_or(&id).to_owned();
                let is_known = self.event(kind.as_str(), &id, &props);
                let answer = [val("handled", is_known.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            Command::Response { seq, props, .. } => {
                let at = self.asked.iter().position(|(n, _)| *n == seq);
                let asked = at.map(|at| self.asked.swap_remove(at).1);
                match (asked, get(&props, "error")) {
                    (Some(Asked::Forgotten), None) => self.finish_removal(),
                    (Some(Asked::Forgotten), Some(error)) => {
                        self.complain(tr!("The app’s data can’t be deleted: {error}", error));
                    }
                    (Some(Asked::Launched(_)), Some(error)) => {
                        tracing::warn!("the page can't get files: {error}");
                        self.fail(
                            tr!("Can’t open this in the app"),
                            tr!("There is too much text in it."),
                        );
                    }
                    // The page has it, so the memory can go.
                    (Some(Asked::Launched(contents)), None) => drop(contents),
                    _ => {}
                }
            }
            Command::Upsert { kind, id, .. } if &*kind == "opener" => {
                self.opener = Some(id.to_string());
            }
            Command::Destroy { kind, .. } if &*kind == "opener" => self.opener = None,
            Command::Upsert { kind, props, .. } | Command::Patch { kind, props, .. }
                if &*kind == "appearance" =>
            {
                let scheme = get(&props, "color-scheme");
                let is_dark = scheme.map_or(self.is_dark, |s| s != "light");
                if is_dark != self.is_dark {
                    self.is_dark = is_dark;
                    self.draw_all();
                }
            }
            Command::Upsert { kind, .. } | Command::Patch { kind, .. }
                if &*kind == byo_kit::formats::OBSERVED =>
            {
                self.draw_all();
            }
            _ => {}
        }
    }
}

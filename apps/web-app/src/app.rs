//! An app that is a website: its windows, and what happens in them.

use std::time::{Duration, Instant};

use byo::{Command, Prop};
use byo_kit::keys::is_shortcut;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_webview::url::Url;

use crate::draw::{self, MENUS};
use crate::manifest::Display;
use crate::store::{App, Store};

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
    closing: Option<Instant>,
    shown: draw::Shown,
}

/// Someone wants to remove the app.
#[derive(Default)]
pub struct Removal {
    pub with_data: bool,
    pub is_waiting: bool,
    pub error: Option<String>,
}

/// What an answer is for
#[derive(PartialEq)]
enum Asked {
    Opened,
    Forgotten,
}

pub struct WebApp {
    out: SharedOut,
    store: Store,
    pub app: App,
    pub windows: Vec<(u64, Window)>,
    /// Someone wants to see other websites here, such as to log in with one.
    pub follows: bool,
    /// Only until it is back at its own pages
    is_visiting: bool,
    removal: Option<Removal>,
    opener: Option<String>,
    asked: Vec<(u64, Asked)>,
    next: u64,
    is_new: bool,
    is_over: bool,
}

/// `do-back-0` is `do-back` for the window 0.
fn split(id: &str) -> Option<(&str, u64)> {
    let (name, number) = id.rsplit_once('-')?;
    Some((name, number.parse().ok()?))
}

impl WebApp {
    /// `shortcut` is one of those that it has, such as `go-0`.
    pub fn new(out: SharedOut, store: Store, app: App, shortcut: Option<&str>) -> Self {
        out.batch(|em| {
            em.observe("opener")?;
            em.upsert("app", "main", &[val("app-id", app.app_id())])
        });
        let mut new = Self {
            out,
            store,
            app,
            windows: Vec::new(),
            follows: false,
            is_visiting: false,
            removal: None,
            opener: None,
            asked: Vec::new(),
            next: 0,
            is_new: true,
            is_over: false,
        };
        let start = shortcut.and_then(|name| new.shortcut(name));
        let start = start.unwrap_or_else(|| new.app.start.to_string());
        let window = Window {
            url: start.clone(),
            start,
            ..Window::default()
        };
        new.open(MAIN, SIZE, window);
        new
    }

    pub fn is_over(&self) -> bool {
        self.is_over
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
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
        self.page(|page| draw::window(n, self, size, page));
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
        // `about:blank` and so on belong to whoever has opened them.
        Url::parse(url).is_none_or(|url| url.is_within(&self.app.scope))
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
        self.page(|page| {
            page.remove("menu", &format!("menu-{n}"));
            page.remove("app-window", &format!("w-{n}"));
        });
        if n == MAIN {
            self.is_over = true;
        }
    }

    fn draw_removal(&self) {
        if let Some(removal) = &self.removal {
            self.page(|page| draw::removal(self, removal, page));
        }
    }

    fn end_removal(&mut self) {
        if self.removal.take().is_some() {
            self.page(|page| page.remove("app-window", "removal"));
        }
    }

    /// First what it has stored, as nobody could delete that later.
    fn remove(&mut self) {
        let Some(removal) = self.removal.as_mut().filter(|r| !r.is_waiting) else {
            return;
        };
        (removal.error, removal.is_waiting) = (None, true);
        if removal.with_data {
            self.draw_removal();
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
        if let Some(removal) = &mut self.removal {
            (removal.error, removal.is_waiting) = (Some(error), false);
        }
        self.draw_removal();
    }

    // What someone does

    /// Something from a menu, a button or a key. Returns whether there is such a thing.
    fn act(&mut self, n: u64, name: &str, seat: &str) -> bool {
        let Some(window) = self.window(n) else {
            return false;
        };
        let by = |by: &str| vec![val("by", by)];
        let to = |to: &str| vec![flag(to)];
        let (message, props) = match name {
            "close" => {
                self.close(n);
                return true;
            }
            "browser" => {
                let url = window.url.clone();
                self.open_outside(&url);
                return true;
            }
            "remove" if n == MAIN => {
                self.removal = Some(Removal::default());
                self.draw_removal();
                self.page(|page| page.focus("removal-body", seat));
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
                let message = if window.is_full {
                    "unfullscreen"
                } else {
                    "fullscreen"
                };
                self.page(|page| page.message(message, &format!("w-{n}"), &[]));
                return true;
            }
            "find-next" => ("next", Vec::new()),
            "find-previous" => ("previous", Vec::new()),
            "zoom-in" => ("zoom", by("in")),
            "zoom-out" => ("zoom", by("out")),
            "zoom-none" => ("zoom", by("none")),
            "paste-plain" => ("paste", to("plain")),
            "select-all" => ("select", by("all")),
            "back" | "forward" | "reload" | "undo" | "redo" | "cut" | "copy" | "paste" | "mute" => {
                (name, Vec::new())
            }
            _ => return false,
        };
        self.tell(n, message, &props);
        true
    }

    fn key(&mut self, n: u64, props: &[Prop], seat: &str) -> bool {
        let items = MENUS.iter().flat_map(|(_, items)| items.iter());
        let mut items = items.filter(|(_, _, keys)| !keys.is_empty());
        let found = items.find(|(_, _, keys)| is_shortcut(keys, props));
        let is_finding = self.window(n).is_some_and(|w| w.finding.is_some());
        match found {
            Some((name, ..)) => self.act(n, name, seat),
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
        window.title = get(props, "title").unwrap_or_default().to_owned();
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
            "raise" => self.page(|page| page.message("activate", &format!("w-{n}"), &[])),
            "close" => self.drop_window(n),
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
                let size = number(props, "width").zip(number(props, "height"));
                let is_full = get(props, "mode") == Some("fullscreen");
                let is_small = has(props, "minimized");
                let Some(window) = self.window(n) else {
                    return false;
                };
                (window.is_full, window.is_small) = (is_full, is_small);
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
                self.page(|page| page.message("activate", &format!("w-{MAIN}"), &[]));
                true
            }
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
            ("removal", "close") | ("keep", "press") => {
                self.end_removal();
                return true;
            }
            ("removal", "activate") => {
                self.page(|page| page.focus("removal-body", seat));
                return true;
            }
            ("removal", "configure") => return true,
            ("removal-body", "keydown") => {
                match get(props, "key") {
                    Some("Escape") => self.end_removal(),
                    _ => return false,
                }
                return true;
            }
            ("with-data", "change") => {
                if let Some(removal) = &mut self.removal {
                    removal.with_data = get(props, "checked") == Some("true");
                }
                self.draw_removal();
                return true;
            }
            ("remove", "press") => {
                self.remove();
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
                if asked == Some(Asked::Forgotten) {
                    match get(&props, "error") {
                        None => self.finish_removal(),
                        Some(error) => {
                            self.complain(format!("What it has stored can’t be deleted: {error}"))
                        }
                    }
                }
            }
            Command::Upsert { kind, id, .. } if &*kind == "opener" => {
                self.opener = Some(id.to_string());
            }
            Command::Destroy { kind, .. } if &*kind == "opener" => self.opener = None,
            _ => {}
        }
    }
}
